use super::*;

use super::fixture;
use fixture::{input, Fault};

#[path = "dispatch_actor_costs_tests.rs"]
mod costs;
#[path = "dispatch_actor_terminal_tests.rs"]
mod terminal;
#[path = "dispatch_actor_loop_tests.rs"]
mod consuming_loop;
#[path = "dispatch_composition_tests.rs"]
mod composition;
#[path = "dispatch_monitor_tests.rs"]
mod monitor;
#[path = "dispatch_actor_finance_tests.rs"]
mod finance;
#[path = "dispatch_actor_finish_tests.rs"]
mod finish;
#[path = "dispatch_post_sql_tests.rs"]
mod post_sql;
#[path = "dispatch_actor_resources_tests.rs"]
mod resources;
#[path = "dispatch_actor_unsent_tests.rs"]
mod unsent;

fn clock(sequence: u64) -> Packet {
    crate::dispatch_execute::tests::packet(
        Codec::bundled().unwrap(),
        1199,
        json!({"time":crate::dispatch_execute::tests::NOW}),
        sequence,
    )
}

#[test]
fn native_read_currentness_is_invalidated_by_every_original_send_and_receive() {
    let nonce = crate::assets::SessionNonce::generate();
    let mut state = DispatchReadState::new(nonce);
    let initial = state.current().unwrap();
    state.remember(&clock(1), std::time::Instant::now(), 0);
    assert!(initial.check().is_err());
    let observed = state.current().unwrap();
    state.sent(1199, &[], 1);
    assert!(observed.check().is_err());
    assert!(state.current().is_ok());
}

#[test]
fn copied_reencoded_receive_body_cannot_replace_original_packet_arc_custody() {
    let mut state = DispatchReadState::new(crate::assets::SessionNonce::generate());
    let original = clock(1);
    state.remember(&original, std::time::Instant::now(), 0);
    state.require_original(&original.clone()).unwrap();
    let mut copied = original.clone();
    copied.body = original.body.to_vec().into();
    assert_eq!(copied.body, original.body);
    assert!(state.require_original(&copied).is_err());
}

#[test]
fn receive_gaps_regressions_and_inventory_epoch_errors_remain_sticky() {
    for fault in ["gap", "regression", "epoch"] {
        let mut state = DispatchReadState::new(crate::assets::SessionNonce::generate());
        let at = std::time::Instant::now();
        state.remember(&clock(1), at, 0);
        match fault {
            "gap" => state.remember(&clock(3), at, 0),
            "regression" => state.remember(&clock(1), at, 0),
            _ => state.remember(&clock(2), at, 1),
        }
        assert!(state.check().is_err(), "{fault}");
        state.remember(&clock(2), at, 0);
        assert!(state.current().is_err(), "{fault}");
    }
}

#[test]
fn foreign_current_cursor_outgoing_send_does_not_manufacture_a_successful_native_request() {
    let mut state = DispatchReadState::new(crate::assets::SessionNonce::generate());
    state.remember(&clock(1), std::time::Instant::now(), 0);
    state.sent(23800, &[], 0);
    assert!(state.check().is_err());
    assert!(state.sends.is_empty());
}

#[test]
fn original_actor_close_invalidates_already_returned_read_capabilities() {
    let mut state = DispatchReadState::new(crate::assets::SessionNonce::generate());
    let capability = state.current().unwrap();
    state.close();
    assert!(capability.check().is_err());
    assert!(state.current().is_err());
}

#[test]
fn outgoing_history_has_bounded_bytes_and_retains_real_serial_order() {
    let mut state = DispatchReadState::new(crate::assets::SessionNonce::generate());
    for _ in 0..HISTORY_LIMIT + 1 {
        state.sent(1199, &[], 0);
    }
    assert_eq!(state.sends.len(), HISTORY_LIMIT);
    assert_eq!(state.sends.front().unwrap().serial, 2);
    assert_eq!(state.sends.back().unwrap().serial, HISTORY_LIMIT as u64 + 1);
}

#[tokio::test]
async fn original_actor_before_read_collects_ordinary_bag_before_every_context_anchor() {
    let input = input(Entry::Manual, Fault::None).await;
    let before = input.before().await.unwrap();
    before.check_current(&input.session).unwrap();
    assert!(before
        .context
        .read_anchors()
        .iter()
        .all(|packet| packet.sequence > before.bag.end_cursor()));
    assert_eq!(
        before
            .queries
            .iter()
            .map(|stamp| stamp.read)
            .collect::<Vec<_>>(),
        vec![
            Read::Clock,
            Read::Bag,
            Read::Clock,
            Read::Initial,
            Read::Roster,
            Read::Activity,
            Read::List
        ]
    );
    assert!(before.bag.observed_quiet() >= QUIET);
    assert!(before.bag.page().require_complete().is_err());
    assert!(input
        .commands
        .lock()
        .unwrap()
        .iter()
        .all(|command| [1199, 10500, 10300, 11000, 23805, 23800].contains(command)));
    input.no_business_files();
    input.close().await;
}

#[tokio::test]
async fn original_actor_daily_plan_comes_from_its_independent_same_role10400() {
    let input = input(Entry::Daily, Fault::None).await;
    let before = input.before().await.unwrap();
    assert_eq!(before.saved.plan().options().maximum, 3);
    assert_eq!(before.saved.plan().remaining().assignments(), 1);
    let daily = before.daily.as_ref().unwrap();
    daily.check_admission(&before.admission).unwrap();
    assert_eq!(
        daily.planner_row(),
        &json!({"finish":0,"progress":[{"value":2,"target":3}]})
    );
    assert_eq!(daily.stamp.sent.command, 10400);
    assert!(daily.stamp.sent.cursor >= before.bag.end_cursor());
    input.no_business_files();
    input.close().await;
}

#[tokio::test]
async fn original_actor_fresh_role_missing_does_not_adopt_cached_equal_role_data() {
    let input = input(Entry::Manual, Fault::NoFreshRole).await;
    let error = match input.before().await {
        Ok(_) => panic!("A cached role was adopted"),
        Err(error) => error,
    };
    assert_eq!(error.outcome, Outcome::UnconfirmedRead);
    let commands = input.commands.lock().unwrap().clone();
    assert!(commands.contains(&10300));
    assert!(!commands.contains(&11000));
    input.close().await;
}

#[tokio::test]
async fn original_bag_quiet_branch_refuses_partial_tcp_bytes_without_publishing_a_page() {
    let input = input(Entry::Manual, Fault::PartialBag).await;
    assert!(input.before().await.is_err());
    let commands = input.commands.lock().unwrap().clone();
    assert!(commands.contains(&10500));
    assert!(!commands.contains(&10300));
    input.close().await;
}

#[tokio::test]
async fn original_saved_bytes_changed_during_bag_io_are_rechecked_before_later_reads() {
    let input = input(Entry::Manual, Fault::SourceAtBag).await;
    assert!(input.before().await.is_err());
    let commands = input.commands.lock().unwrap().clone();
    assert!(commands.contains(&10500));
    assert!(!commands.contains(&10300));
    assert!(std::fs::read(input.source.path().join("task_params.json"))
        .unwrap()
        .ends_with(b" "));
    input.no_business_files();
    input.close().await;
}

#[tokio::test]
async fn released_original_role_lease_blocks_the_read_before_its_first_query() {
    let mut input = input(Entry::Manual, Fault::None).await;
    input.authority.role_lease.take();
    let before = input.commands.lock().unwrap().len();
    assert!(input.before().await.is_err());
    assert_eq!(input.commands.lock().unwrap().len(), before);
    input.close().await;
}

#[tokio::test]
async fn released_original_account_lease_blocks_the_read_before_its_first_query() {
    let mut input = input(Entry::Manual, Fault::None).await;
    input.authority.account_lease.take();
    let before = input.commands.lock().unwrap().len();
    assert!(input.before().await.is_err());
    assert_eq!(input.commands.lock().unwrap().len(), before);
    input.close().await;
}

#[tokio::test]
async fn changed_generation_finished_operation_and_cancelled_owner_block_read_admission() {
    for fault in ["generation", "finished", "cancel"] {
        let input = input(Entry::Manual, Fault::None).await;
        match fault {
            "generation" => {
                input.authority.generation.fetch_add(1, Ordering::SeqCst);
            }
            "finished" => input.authority.active.store(false, Ordering::SeqCst),
            _ => input.authority.cancel.cancel(),
        }
        let before = input.commands.lock().unwrap().len();
        assert!(input.before().await.is_err(), "{fault}");
        assert_eq!(input.commands.lock().unwrap().len(), before, "{fault}");
        input.close().await;
    }
}

#[tokio::test]
async fn original_actor_before_then_retained_actual_test_send_then_independent_after_succeeds() {
    let input = input(Entry::Manual, Fault::None).await;
    let before = input.before().await.unwrap();
    let (draft, binding, ack) = input.assignment(&before).await;
    let original_count = input
        .commands
        .lock()
        .unwrap()
        .iter()
        .filter(|command| **command == 23800)
        .count();
    let after = input
        .session
        .capture_dispatch_after(
            &before,
            &draft,
            &binding,
            &ack,
            input.rules.clone(),
            &input.authority.cancel,
        )
        .await
        .unwrap();
    assert_eq!(after.transition().assignment_count(), 1);
    assert!(after.query.sent.cursor >= ack.sequence);
    assert!(after.query.responses[0].sequence > ack.sequence);
    assert!(after.same_action(&draft, &binding, after.transition()));
    assert_eq!(
        input
            .commands
            .lock()
            .unwrap()
            .iter()
            .filter(|command| **command == 23800)
            .count(),
        original_count + 1
    );
    after.check_current(&input.session).unwrap();
    input.no_business_files();
    input.close().await;
}

#[tokio::test]
async fn equal_reencoded_ack_cannot_mint_independent_post_ack_query_custody() {
    let input = input(Entry::Manual, Fault::None).await;
    let before = input.before().await.unwrap();
    let (draft, binding, mut ack) = input.assignment(&before).await;
    ack.body = ack.body.to_vec().into();
    let count = input
        .commands
        .lock()
        .unwrap()
        .iter()
        .filter(|command| **command == 23800)
        .count();
    assert!(input
        .session
        .capture_dispatch_after(
            &before,
            &draft,
            &binding,
            &ack,
            input.rules.clone(),
            &input.authority.cancel,
        )
        .await
        .is_err());
    assert_eq!(
        input
            .commands
            .lock()
            .unwrap()
            .iter()
            .filter(|command| **command == 23800)
            .count(),
        count
    );
    input.close().await;
}

#[tokio::test]
async fn moved_reordered_or_forged_original_query_chain_is_refused_without_an_after_request() {
    for fault in [
        "reordered",
        "moved-clock",
        "duplicate-owner",
        "body-copy",
        "foreign-send",
    ] {
        let input = input(Entry::Manual, Fault::None).await;
        let mut before = input.before().await.unwrap();
        let (draft, binding, ack) = input.assignment(&before).await;
        match fault {
            "reordered" => before.queries.swap(0, 2),
            "moved-clock" => before.queries[0].end_cursor = before.bag.end_cursor(),
            "duplicate-owner" => {
                before.queries[0].query_owner = before.queries[2].query_owner.clone()
            }
            "body-copy" => {
                before.queries[0].responses[0].body =
                    before.queries[0].responses[0].body.to_vec().into();
            }
            _ => {
                let sent = &before.queries[0].sent;
                before.queries[0].sent = Arc::new(OriginalSend {
                    serial: sent.serial,
                    cursor: sent.cursor,
                    command: sent.command,
                    body: sent.body.clone(),
                });
            }
        }
        let count = input
            .commands
            .lock()
            .unwrap()
            .iter()
            .filter(|command| **command == 23800)
            .count();
        assert!(
            input
                .session
                .capture_dispatch_after(
                    &before,
                    &draft,
                    &binding,
                    &ack,
                    input.rules.clone(),
                    &input.authority.cancel,
                )
                .await
                .is_err(),
            "{fault}"
        );
        assert_eq!(
            input
                .commands
                .lock()
                .unwrap()
                .iter()
                .filter(|command| **command == 23800)
                .count(),
            count,
            "{fault}"
        );
        input.close().await;
    }
}
