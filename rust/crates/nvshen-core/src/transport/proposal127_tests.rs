//! Child of edges127, itself a child of the unchanged original111 native tests.
use super::super::*;
use crate::recruit_domain::RecruitError;
use std::{cell::RefCell, sync::{Arc, Mutex}};

#[derive(Default)]
struct Observed {
    before_calls: u32,
    after_calls: u32,
    foreign_denials: u32,
    duplicate_denials: u32,
    actual_attempt: Option<String>,
}

struct Installed {
    observed: Arc<Mutex<Observed>>,
    foreign: Option<(RecruitPlanner, RecruitProposal)>,
}

thread_local! {
    static CASE: RefCell<Option<Installed>> = const { RefCell::new(None) };
}

struct Reset;
impl Drop for Reset {
    fn drop(&mut self) { CASE.with(|case| { case.borrow_mut().take(); }); }
}

fn position(planner: &RecruitPlanner) -> (u8, u8) {
    (planner.position().configured_cursor(), planner.position().settled_draws())
}

fn actual_equivalent_planner(owner: &ActionOwner) -> (RecruitPlanner, RecruitProposal) {
    let before = &owner.0.before;
    let admission = &owner.0.admission;
    let boundary = before.pools().boundary();
    let resources = before.resources();
    let policy = owner.policy();
    let pure_resources = RecruitResources {
        wallet: Some(RecruitWallet::from_actor_wallet(
            boundary,
            resources.friendship().expect("original native friendship"),
            resources.wallet()["gold"].as_u64().and_then(|value| u32::try_from(value).ok())
                .expect("original native gold"),
            resources.wallet()["red_gold"].as_u64().and_then(|value| u32::try_from(value).ok())
                .expect("original native red gold"),
        )),
        high_unlock: Some((boundary, resources.high_unlocked())),
        daily_current: before.daily().cloned(),
        diamond_policy: policy.map(|policy| RecruitDiamondPolicy {
            role_allows_diamonds: policy.policy().categories["other"] >= 220,
            remaining_budget: u32::try_from(
                policy.policy().categories["other"].min(policy.policy().day_limit),
            ).ok(),
        }),
        ..RecruitResources::default()
    };
    let budget = if admission.daily() {
        RecruitBudget::daily(admission.options(), before.daily().expect("actual daily origin"))
    } else {
        RecruitBudget::manual(admission.options())
    };
    let mut planner = RecruitPlanner::new(
        RecruitRules::bundled().unwrap(), admission.options().clone(), budget,
    ).unwrap();
    let roster = BoundedSingleRoster::observed(
        boundary,
        before.protection().capacity,
        u32::try_from(before.protection().owned.len()).unwrap(),
        before.protection().buy_count,
    ).unwrap().with_positive_items(
        resources.observed_item_quantity(10401).map(u64::from),
        resources.observed_item_quantity(10403).map(u64::from),
        resources.observed_item_quantity(10409).map(u64::from),
    ).unwrap().allow_explicit_diamond_mode_with_unproven_ticket_absence();
    let RecruitNext::Proposal(proposal) = planner.propose_bounded_single(
        0, Some(before.pools()), &pure_resources, Some(boundary), &roster,
    ).unwrap() else { panic!("the equivalent actual retained inputs must propose the same draw"); };
    (planner, *proposal)
}

/// Returns only a genuine original proposal clone; never a settled witness.
pub(in crate::transport::recruit_native_read::action) fn before_settle(
    original: &mut RecruitPlanner,
    owner: &ActionOwner,
    native: &NativeSettlement,
) -> Option<RecruitProposal> {
    CASE.with(|case| {
        let mut case = case.borrow_mut();
        let installed = case.as_mut()?;
        let mut observed = installed.observed.lock().unwrap();
        observed.before_calls += 1;
        assert_eq!(observed.before_calls, 1);
        native.check().expect("actual original native settlement owner");
        assert!(native.original_owner().same(owner));
        assert_eq!(position(original), (0, 0));

        // The callback occurs after actual durable finish, never from a
        // synthetic receipt or JSON deserialization factory.
        let rows = draw_rows(owner.journal_path());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, owner.attempt_id().simple().to_string());
        assert_eq!(rows[0].state, "complete");
        assert!(rows[0].handoff.is_some() && rows[0].wire.is_some()
            && rows[0].ack.is_some() && rows[0].known.is_some() && rows[0].terminal.is_some());
        observed.actual_attempt = Some(rows[0].id.clone());

        let (mut foreign, foreign_proposal) = actual_equivalent_planner(owner);
        assert_eq!(foreign_proposal.evidence(), owner.proposal().evidence());
        assert!(!foreign_proposal.same_original(owner.proposal()));
        assert!(!native.matches_proposal(&foreign_proposal));
        foreign.record_handoff(
            &foreign_proposal, native.send_floor(), owner.proposal().boundary(),
        ).unwrap();
        assert_eq!(position(&foreign), (0, 0));
        let result = foreign.settle_from_native(&foreign_proposal, native);
        assert_eq!(result, Err(RecruitError::Progress));
        assert_eq!(position(&foreign), (0, 0));
        assert_eq!(position(original), (0, 0));
        observed.foreign_denials += 1;

        let original_clone = owner.proposal().clone();
        assert!(original_clone.same_original(owner.proposal()));
        assert!(native.matches_proposal(&original_clone));
        assert_eq!(original_clone.evidence(), foreign_proposal.evidence());
        installed.foreign = Some((foreign, foreign_proposal));
        Some(original_clone)
    })
}

pub(in crate::transport::recruit_native_read::action) fn after_settle(
    original: &mut RecruitPlanner,
    owner: &ActionOwner,
    native: &NativeSettlement,
) {
    CASE.with(|case| {
        let mut case = case.borrow_mut();
        let Some(installed) = case.as_mut() else { return; };
        let mut observed = installed.observed.lock().unwrap();
        observed.after_calls += 1;
        assert_eq!((observed.before_calls, observed.after_calls), (1, 1));
        assert_eq!(position(original), (1, 1));
        let original_clone = owner.proposal().clone();
        assert_eq!(original.settle_from_native(&original_clone, native), Err(RecruitError::Progress));
        assert_eq!(position(original), (1, 1));
        observed.duplicate_denials += 1;

        let (foreign, foreign_proposal) = installed.foreign.as_mut().unwrap();
        assert_eq!(foreign.settle_from_native(foreign_proposal, native), Err(RecruitError::Progress));
        assert_eq!(foreign.settle_from_native(&original_clone, native), Err(RecruitError::Progress));
        assert_eq!(original.settle_from_native(foreign_proposal, native), Err(RecruitError::Progress));
        assert_eq!(position(foreign), (0, 0));
        assert_eq!(position(original), (1, 1));
        observed.foreign_denials += 3;

        let rows = draw_rows(owner.journal_path());
        assert_eq!(rows.len(), 1);
        assert_eq!(Some(&rows[0].id), observed.actual_attempt.as_ref());
        assert_eq!(rows[0].state, "complete");
        assert_eq!(rows[0].version, 5);
    });
}

async fn actual_case(route: Route, purpose: Purpose) {
    let observed = Arc::new(Mutex::new(Observed::default()));
    CASE.with(|case| {
        assert!(case.borrow().is_none());
        *case.borrow_mut() = Some(Installed { observed: observed.clone(), foreign: None });
    });
    let _reset = Reset;
    let mut fixture = Fixture::new(route, purpose).await;
    let run = fixture.run(route, Fault::None, None).await;
    assert_complete(&run, route, 0);
    assert_eq!(run.trace.draws().len(), 1);
    let observed = observed.lock().unwrap();
    assert_eq!((observed.before_calls, observed.after_calls), (1, 1));
    assert_eq!(observed.foreign_denials, 4);
    assert_eq!(observed.duplicate_denials, 1);
    assert_eq!(observed.actual_attempt.as_deref(), run.settled().attempt.as_deref());
    if route == Route::Paid {
        assert_eq!(run.entries.len(), 1);
        assert_eq!((run.entries[0].spent, run.entries[0].income), (Some(220), 0));
    } else {
        assert!(run.entries.is_empty());
    }
}

#[tokio::test]
async fn recruit127_actual_native_same_display_foreign_planner_is_refused_original_clone_counts_once() {
    actual_case(Route::HighTicket, Purpose::Manual).await;
}

#[tokio::test]
async fn recruit127_actual_paid_native_cannot_be_credited_to_same_display_second_planner() {
    actual_case(Route::Paid, Purpose::Manual).await;
}

#[tokio::test]
async fn recruit127_actual_daily_native_same_display_foreign_planner_cannot_gain_90003_credit() {
    actual_case(Route::HighTicket, Purpose::Daily).await;
}
