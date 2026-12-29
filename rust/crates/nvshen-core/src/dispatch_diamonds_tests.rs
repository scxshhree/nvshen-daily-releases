use super::*;
use crate::{
    assets::{diamond_history::DiamondTracker, SessionNonce},
    dispatch_execute::tests::{assets, packet, Fixture},
};
use std::time::{Duration, Instant};

fn snapshots(
    fixture: &Fixture,
    tail: &[(u16, Value)],
) -> (DiamondSnapshot, DiamondSnapshot) {
    let mut tracker = DiamondTracker::new(fixture.nonce);
    let start = Instant::now();
    for packet in fixture.cache.iter().filter(|packet|packet.sequence <= 6) {
        tracker.remember(&fixture.codec,packet,start+Duration::from_millis(packet.sequence));
    }
    let before = tracker.snapshot();
    for packet in fixture.cache.iter().filter(|packet|packet.sequence > 6) {
        tracker.remember(&fixture.codec,packet,start+Duration::from_millis(packet.sequence));
    }
    let mut sequence = fixture.cache.back().unwrap().sequence;
    for (command,value) in tail {
        sequence += 1;
        tracker.remember(&fixture.codec,&packet(&fixture.codec,*command,value.clone(),sequence),
            start+Duration::from_millis(sequence));
    }
    (before,tracker.snapshot())
}

#[test]
fn ticket_nonfree_counter_increment_and_zero_diamonds_are_independent_facts() {
    let mut fixture = Fixture::refresh(2);
    let draft = fixture.draft(531);
    let fact = fixture.append_result(&draft);
    let (before,after) = snapshots(&fixture,&[(10302,assets(&fixture.codec,5000,0,10_000))]);
    let proof = DispatchDiamonds::observe(&fact,&before,&after).unwrap();
    assert_eq!(proof.amount(),0);
    assert_eq!(proof.evidence()["financialDebitConfirmed"],false);
    assert!(proof.belongs_to(&fact));
}
#[test]
fn paid_refresh_observes_exact_thirty_using_the_original_history_checker() {
    let mut fixture = Fixture::refresh(2);
    let draft = fixture.draft(0);
    let fact = fixture.append_result(&draft);
    let (before,after) = snapshots(&fixture,&[(10302,assets(&fixture.codec,4970,0,10_000))]);
    let proof = DispatchDiamonds::observe(&fact,&before,&after).unwrap();
    assert_eq!(proof.amount(),30);
    assert_eq!(proof.evidence()["grantsReplay"],false);
}
#[test]
fn paid_red_gold_movement_wrong_amount_and_offsetting_changes_refuse() {
    for tail in [
        vec![(10302,assets(&crate::codec::Codec::new(crate::PROTOCOL).unwrap(),4971,0,10_000))],
        vec![(10302,assets(&crate::codec::Codec::new(crate::PROTOCOL).unwrap(),5000,30,10_000))],
        vec![(10302,assets(&crate::codec::Codec::new(crate::PROTOCOL).unwrap(),4960,0,10_000)),
            (10302,assets(&crate::codec::Codec::new(crate::PROTOCOL).unwrap(),4970,0,10_000))],
    ] {
        let mut fixture = Fixture::refresh(2);
        let draft = fixture.draft(0);
        let fact = fixture.append_result(&draft);
        let (before,after) = snapshots(&fixture,&tail);
        assert!(DispatchDiamonds::observe(&fact,&before,&after).is_err());
    }
}
#[test]
fn free_ticket_and_assignment_cannot_explain_a_thirty_diamond_charge() {
    for mode in [0,1,2] {
        let mut fixture = if mode == 2 { Fixture::assignment(0) } else { Fixture::refresh(if mode == 0 {0} else {2}) };
        let draft = fixture.draft(531);
        let fact = fixture.append_result(&draft);
        let energy = if mode == 2 {8000} else {10_000};
        let (before,after) = snapshots(&fixture,&[(10302,assets(&fixture.codec,4970,0,energy))]);
        assert!(DispatchDiamonds::observe(&fact,&before,&after).is_err());
    }
}
#[test]
fn matching_endpoint_without_a_fresh_full_frame_is_not_currency_proof() {
    let mut fixture = Fixture::refresh(2);
    let draft = fixture.draft(0);
    let fact = fixture.append_result(&draft);
    let (before,after) = snapshots(&fixture,&[(10305,json!({"assets":[{"label":3,"val":4970}]}))]);
    assert!(DispatchDiamonds::observe(&fact,&before,&after).is_err());
}
#[test]
fn foreign_tracker_origin_or_actor_and_a_regressed_packet_chain_refuse() {
    let mut fixture = Fixture::refresh(2);
    let draft = fixture.draft(0);
    let fact = fixture.append_result(&draft);
    let (before,_) = snapshots(&fixture,&[]);
    let (_,after) = snapshots(&fixture,&[(10302,assets(&fixture.codec,4970,0,10_000))]);
    assert!(DispatchDiamonds::observe(&fact,&before,&after).is_err());
    let mut foreign = DiamondTracker::new(SessionNonce::generate());
    for packet in &fixture.cache { foreign.remember(&fixture.codec,packet,Instant::now()); }
    assert!(DispatchDiamonds::observe(&fact,&foreign.snapshot(),&after).is_err());
    let mut tracker = DiamondTracker::new(fixture.nonce);
    for packet in fixture.cache.iter().filter(|packet|packet.sequence <= 6) {
        tracker.remember(&fixture.codec,packet,Instant::now());
    }
    let before = tracker.snapshot();
    for packet in fixture.cache.iter().filter(|packet|packet.sequence > 6) {
        tracker.remember(&fixture.codec,packet,Instant::now());
    }
    tracker.remember(&fixture.codec,&packet(&fixture.codec,10302,
        assets(&fixture.codec,4970,0,10_000),8),Instant::now());
    assert!(DispatchDiamonds::observe(&fact,&before,&tracker.snapshot()).is_err());
}
#[test]
fn invalidation_then_healed_full_balance_does_not_erase_the_unknown_chain() {
    let mut fixture = Fixture::refresh(2);
    let draft = fixture.draft(0);
    let fact = fixture.append_result(&draft);
    let (before,after) = snapshots(&fixture,&[
        (10305,json!({"assets":[{"label":3,"val":4970},{"label":3,"val":4970}]})),
        (10302,assets(&fixture.codec,4970,0,10_000)),
    ]);
    assert!(DispatchDiamonds::observe(&fact,&before,&after).is_err());
}
#[test]
fn diamond_fact_is_bound_to_the_original_draft_not_an_equal_reconstruction() {
    let mut fixture = Fixture::refresh(2);
    let draft = fixture.draft(0);
    let fact = fixture.append_result(&draft);
    let (before,after) = snapshots(&fixture,&[(10302,assets(&fixture.codec,4970,0,10_000))]);
    let proof = DispatchDiamonds::observe(&fact,&before,&after).unwrap();
    let mut same_numbers = Fixture::refresh(2);
    let other_draft = same_numbers.draft(0);
    let other = same_numbers.append_result(&other_draft);
    assert!(!proof.belongs_to(&other));
    assert!(proof.belongs_to(&fact));
}
