use super::*;
use crate::dispatch_execute::{bag::BagError, ActionKind};
use fixture::{input_scenario, Input, ResourceFault};

async fn after(input: &Input) -> AfterRead {
    let before = input.before().await.unwrap();
    let (draft, binding, ack) = input.assignment(&before).await;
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
        .unwrap()
}

fn assert_resource_queries(input: &Input, from: usize) {
    assert_eq!(
        &input.commands.lock().unwrap()[from..],
        &[1199, 10500, 1199, 10300]
    );
}

#[tokio::test]
async fn dispatch_resources_four_native_actions_keep_independent_list_bag_and_full_asset_custody() {
    for action in [
        ActionKind::Assignment,
        ActionKind::FreeRefresh,
        ActionKind::TicketRefresh,
        ActionKind::DiamondRefresh30,
    ] {
        let input = input_scenario(Entry::Manual, Fault::None, action, ResourceFault::None).await;
        let after = after(&input).await;
        let before_count = input.commands.lock().unwrap().len();
        let resources = input
            .session
            .capture_dispatch_resources(&after, &input.authority.cancel)
            .await
            .unwrap();
        resources.check_current(&input.session).unwrap();
        let proof = resources.evidence();
        assert_eq!(
            &input.commands.lock().unwrap()[before_count..],
            &[1199, 10500, 1199, 10300]
        );
        assert_eq!(
            proof["independentRequestCommands"],
            json!([1199, 10500, 1199, 10300])
        );
        assert!(proof["bagRequestCursor"].as_u64() >= proof["listCursor"].as_u64());
        assert!(proof["fullAssetsCursor"].as_u64() > proof["bagEndCursor"].as_u64());
        assert_eq!(
            proof["inventory"]["ticketsUsed"],
            u32::from(action == ActionKind::TicketRefresh)
        );
        assert_eq!(
            proof["diamonds"]["observedDiamonds"],
            if action == ActionKind::DiamondRefresh30 {
                30
            } else {
                0
            }
        );
        assert_eq!(
            proof["energy"]["amount"],
            if action == ActionKind::Assignment {
                after.draft.intelligence_cost()
            } else {
                0
            }
        );
        assert_eq!(proof["originalActorCustody"], true);
        assert_eq!(proof["protocolCompleteBag"], false);
        assert_eq!(proof["durableReceiptConfirmed"], false);
        assert!(matches!(
            resources.require_confirmation(&input.session),
            Err(BagError::Prerequisite(_))
        ));
        input.no_business_files();
        input.close().await;
    }
}

#[tokio::test]
async fn dispatch_resources_wrong_or_offset_energy_never_becomes_exact_intelligence_settlement() {
    for fault in [ResourceFault::WrongEnergy, ResourceFault::EnergyOffset] {
        let input = input_scenario(Entry::Manual, Fault::None, ActionKind::Assignment, fault).await;
        let after = after(&input).await;
        let from = input.commands.lock().unwrap().len();
        assert!(input
            .session
            .capture_dispatch_resources(&after, &input.authority.cancel)
            .await
            .is_err());
        assert_resource_queries(&input, from);
        assert_eq!(after.transition.assignment_count(), 1);
        input.no_business_files();
        input.close().await;
    }
}

#[tokio::test]
async fn dispatch_resources_twenty_nine_and_gross_offset_diamonds_are_not_a_thirty_debit() {
    for fault in [ResourceFault::WrongDiamonds, ResourceFault::DiamondOffset] {
        let input = input_scenario(
            Entry::Manual,
            Fault::None,
            ActionKind::DiamondRefresh30,
            fault,
        )
        .await;
        let after = after(&input).await;
        let from = input.commands.lock().unwrap().len();
        assert!(input
            .session
            .capture_dispatch_resources(&after, &input.authority.cancel)
            .await
            .is_err());
        assert_resource_queries(&input, from);
        input.no_business_files();
        input.close().await;
    }
}

#[tokio::test]
async fn dispatch_resources_ticket_count_without_native_delta_and_unrelated_items_are_refused() {
    for fault in [ResourceFault::MissingTicketDelta, ResourceFault::ExtraItem] {
        let input =
            input_scenario(Entry::Manual, Fault::None, ActionKind::TicketRefresh, fault).await;
        let after = after(&input).await;
        let from = input.commands.lock().unwrap().len();
        assert!(input
            .session
            .capture_dispatch_resources(&after, &input.authority.cancel)
            .await
            .is_err());
        assert_resource_queries(&input, from);
        input.no_business_files();
        input.close().await;
    }
}

#[tokio::test]
async fn dispatch_resources_partial_bag_source_drift_and_late_assets_do_not_publish() {
    for fault in [
        ResourceFault::PartialBag,
        ResourceFault::SourceAtBag,
        ResourceFault::LateAssets,
    ] {
        let input = input_scenario(Entry::Manual, Fault::None, ActionKind::Assignment, fault).await;
        let after = after(&input).await;
        let from = input.commands.lock().unwrap().len();
        assert!(input
            .session
            .capture_dispatch_resources(&after, &input.authority.cancel)
            .await
            .is_err());
        let commands = input.commands.lock().unwrap().clone();
        assert_eq!(&commands[from..from + 2], &[1199, 10500]);
        if fault == ResourceFault::LateAssets {
            assert_resource_queries(&input, from);
        } else {
            assert_eq!(&commands[from..], &[1199, 10500]);
        }
        assert_eq!(after.transition.assignment_count(), 1);
        input.no_business_files();
        input.close().await;
    }
}

#[tokio::test]
async fn dispatch_resources_copied_packet_foreign_query_and_wrong_list_cannot_create_request_ownership(
) {
    for fault in ["body", "query", "list"] {
        let input = input(Entry::Manual, Fault::None).await;
        let mut after = after(&input).await;
        match fault {
            "body" => after.query.responses[0].body = after.query.responses[0].body.to_vec().into(),
            "query" => {
                let old = &after.query.sent;
                after.query.sent = Arc::new(OriginalSend {
                    serial: old.serial,
                    cursor: old.cursor,
                    command: old.command,
                    body: old.body.clone(),
                });
            }
            _ => after.query.responses[0] = after.before.context.read_anchors()[4].clone(),
        }
        let commands = input.commands.lock().unwrap().clone();
        assert!(input
            .session
            .capture_dispatch_resources(&after, &input.authority.cancel)
            .await
            .is_err());
        assert_eq!(*input.commands.lock().unwrap(), commands);
        input.no_business_files();
        input.close().await;
    }
}

#[tokio::test]
async fn dispatch_resources_new_extra_ack_or_changed_native_list_is_not_hidden_by_later_reads() {
    for fault in ["ack", "list"] {
        let input = input(Entry::Manual, Fault::None).await;
        let after = after(&input).await;
        let codec = Codec::bundled().unwrap();
        let bytes = if fault == "ack" {
            fixture::frame(codec, 23802, &json!({"flag":1,"msg":""}))
        } else {
            let mut value = after.query.responses[0].data.clone().unwrap();
            value["coin_times"] = json!(999);
            fixture::frame(codec, 23800, &value)
        };
        let (written, ready) = std::sync::mpsc::channel();
        input.pushed.send((bytes, written)).unwrap();
        tokio::task::spawn_blocking(move || ready.recv_timeout(Duration::from_secs(2)).unwrap())
            .await
            .unwrap();
        input
            .session
            .request_raw(
                RequestSpec {
                    command: 1199,
                    expected: 1199,
                    effect: Effect::ReadOnly,
                    timeout: Duration::from_secs(2),
                },
                Vec::new(),
                &input.authority.cancel,
            )
            .await
            .unwrap();
        let commands = input.commands.lock().unwrap().clone();
        assert!(input
            .session
            .capture_dispatch_resources(&after, &input.authority.cancel)
            .await
            .is_err());
        assert_eq!(*input.commands.lock().unwrap(), commands);
        input.no_business_files();
        input.close().await;
    }
}

#[tokio::test]
async fn dispatch_resources_later_native_send_invalidates_already_returned_resource_capture() {
    let input = input(Entry::Manual, Fault::None).await;
    let after = after(&input).await;
    let resources = input
        .session
        .capture_dispatch_resources(&after, &input.authority.cancel)
        .await
        .unwrap();
    input
        .session
        .request_raw(
            RequestSpec {
                command: 1199,
                expected: 1199,
                effect: Effect::ReadOnly,
                timeout: Duration::from_secs(2),
            },
            Vec::new(),
            &input.authority.cancel,
        )
        .await
        .unwrap();
    assert!(resources.check_current(&input.session).is_err());
    assert!(resources.require_confirmation(&input.session).is_err());
    input.no_business_files();
    input.close().await;
}

#[tokio::test]
async fn dispatch_resources_cancel_before_queue_preserves_known_list_without_any_resource_read() {
    let input = input(Entry::Manual, Fault::None).await;
    let after = after(&input).await;
    let commands = input.commands.lock().unwrap().clone();
    input.authority.cancel.cancel();
    assert!(input
        .session
        .capture_dispatch_resources(&after, &input.authority.cancel)
        .await
        .is_err());
    assert_eq!(*input.commands.lock().unwrap(), commands);
    assert_eq!(after.transition.assignment_count(), 1);
    input.no_business_files();
    input.close().await;
}
