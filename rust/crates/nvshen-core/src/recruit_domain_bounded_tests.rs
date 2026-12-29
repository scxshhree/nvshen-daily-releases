use super::*;

fn boundary()->ReadBoundary {ReadBoundary::from_actor_read(SessionNonce::generate(),5,10,1000).unwrap()}
fn observation(c:&Codec,b:ReadBoundary,free:u32,next:u32)->RecruitObservation {
    let data=json!({"recruit_list":([100,200,300].iter().map(|id|json!({"group_id":id,"draw_list":[{
        "times":1,"kv_list":[{"key":4,"val":if *id==200 {0}else{free},"str_val":""},
        {"key":5,"val":next,"str_val":""}]}]})).collect::<Vec<_>>()),"is_share":0,"is_day_share":0,"must_five_num":0});
    let body=crate::codec::encode_fields(c.schema.recv.get("23200").unwrap(),&data,0).unwrap();
    RecruitObservation::from_native_read(c,&Packet {sequence:6,command:23200,body:body.into(),tail:Vec::new().into(),data:Some(data)},&[],b).unwrap()
}
fn resources(b:ReadBoundary)->RecruitResources {RecruitResources {items:Some(OwnedRecruitItems::from_actor_owned_inventory(b,1,1,0)),
    wallet:Some(RecruitWallet::from_actor_wallet(b,1000,1000,0)),roster:Some(RecruitRoster::from_actor_full_roster(b,100,20,0).unwrap()),
    high_unlock:Some((b,true)),..RecruitResources::default()}}
fn planner(value:Value)->RecruitPlanner {let options=RecruitOptions::parse(Some(&value)).unwrap();
    RecruitPlanner::new(RecruitRules::bundled().unwrap(),options.clone(),RecruitBudget::manual(&options)).unwrap()}
fn proposal(next:RecruitNext)->RecruitProposal {match next {RecruitNext::Proposal(proposal)=>*proposal,other=>panic!("{other:?}")}}

#[test]
fn recruit111_bounded_roster_is_not_complete_or_a_free_slot_count() {
    let c=Codec::bundled().unwrap();let b=boundary();
    let observation=observation(c,b,1,2000);
    let mut planner=planner(json!({"high_times":1,"normal_times":0}));
    let resources=resources(b);
    let roster=BoundedSingleRoster::observed(b,100,20,0).unwrap();
    let RecruitNext::Proposal(proposal)=planner.propose_bounded_single(0,Some(&observation),&resources,Some(b),&roster).unwrap() else {panic!("bounded single missing")};
    assert!(matches!(proposal.slot_admission(),SlotAdmission::BoundedSingleAttempt {observed_owned:20,capacity:100,ticket_absence_established:false,..}));
    assert_eq!(proposal.request_values()["times"],1);
    assert!(matches!(planner.propose_bounded_single(0,Some(&observation),&resources,Some(b),&roster).unwrap(),
        RecruitNext::Blocked(RecruitBlock::AttemptUnresolved(RecruitAttemptState::Prepared))));
}

#[test]
fn recruit111_independent_planner_keys_do_not_become_equal_display_settlements() {
    let c=Codec::bundled().unwrap();let b=boundary();
    let observation=observation(c,b,1,2000);let resources=resources(b);
    let mut first=planner(json!({"high_times":1,"normal_times":0}));
    let mut other=planner(json!({"high_times":1,"normal_times":0}));
    let first=proposal(first.propose(0,Some(&observation),&resources,Some(b)).unwrap());
    let other=proposal(other.propose(0,Some(&observation),&resources,Some(b)).unwrap());
    assert_eq!(first.evidence(),other.evidence());
    assert!(!first.same_original(&other));assert!(first.same_original(&first.clone()));
}

#[test]
fn recruit111_bounded_positive_ticket_wins_over_explicit_paid_unknown_absence() {
    let c=Codec::bundled().unwrap();let b=boundary();
    let observation=observation(c,b,0,0);
    let mut resources=resources(b);resources.items=None;
    resources.diamond_policy=Some(RecruitDiamondPolicy {role_allows_diamonds:true,remaining_budget:Some(440)});
    let roster=BoundedSingleRoster::observed(b,100,20,0).unwrap().with_positive_items(None,Some(2),None).unwrap()
        .allow_explicit_diamond_mode_with_unproven_ticket_absence();
    let mut planner=planner(json!({"high_times":1,"normal_times":0,"allow_gold":true}));
    let proposal=proposal(planner.propose_bounded_single(0,Some(&observation),&resources,Some(b),&roster).unwrap());
    assert!(matches!(proposal.consumption(),Consumption::OwnedItem {base_id:10403,quantity:1}));
}

#[test]
fn recruit111_bounded_paid_mode_requires_explicit_policy_without_claiming_ticket_zero() {
    let c=Codec::bundled().unwrap();let b=boundary();
    let observation=observation(c,b,0,0);
    let mut resources=resources(b);resources.items=None;
    resources.diamond_policy=Some(RecruitDiamondPolicy {role_allows_diamonds:true,remaining_budget:Some(440)});
    let roster=BoundedSingleRoster::observed(b,100,20,0).unwrap()
        .allow_explicit_diamond_mode_with_unproven_ticket_absence();
    let mut planner=planner(json!({"high_times":1,"normal_times":0,"allow_gold":true}));
    let proposal=proposal(planner.propose_bounded_single(0,Some(&observation),&resources,Some(b),&roster).unwrap());
    assert!(matches!(proposal.consumption(),Consumption::Diamonds {gold:220,red_gold:0,..}));
    assert_eq!(proposal.evidence()["hasOwnedInventoryInput"],false);
    assert!(matches!(proposal.slot_admission(),SlotAdmission::BoundedSingleAttempt {ticket_absence_established:false,observed_high_10403:None,..}));
}


#[test]
fn recruit_mixed_bounded_paid_and_original_cleanup_intent_retain_both_wallets() {
    for (gold,red) in [(100,120),(0,220),(500,50)] {
        let c=Codec::bundled().unwrap();let b=boundary();let observation=observation(c,b,0,0);
        let mut resources=resources(b);resources.items=None;
        resources.wallet=Some(RecruitWallet::from_actor_wallet(b,1000,gold,red));
        resources.diamond_policy=Some(RecruitDiamondPolicy {role_allows_diamonds:true,remaining_budget:Some(440)});
        for full in [false,true] {
            let roster=BoundedSingleRoster::observed(b,20,if full {20}else{19},0).unwrap()
                .allow_explicit_diamond_mode_with_unproven_ticket_absence();
            let mut planner=planner(json!({"high_times":1,"normal_times":0,"allow_gold":true}));
            match planner.propose_bounded_single(0,Some(&observation),&resources,Some(b),&roster).unwrap() {
                RecruitNext::Proposal(proposal) if !full =>
                    assert_eq!(proposal.consumption(),&Consumption::CombinedDiamonds {asset_id:3,total:220}),
                RecruitNext::Blocked(RecruitBlock::NeedProtectedCleanup(requirement)) if full => {
                    let intent=requirement.take_original_intent(&planner,&observation,&planner.options).unwrap();
                    assert_eq!(intent.consumption(),&Consumption::CombinedDiamonds {asset_id:3,total:220});
                    assert!(intent.validate_native_route(&observation,&planner.options,1000,gold,red,None,None,true).is_ok());
                    assert!(intent.validate_native_route(&observation,&planner.options,1000,0,219,None,None,true).is_err());
                },
                other=>panic!("mixed original route unavailable: {other:?}"),
            }
        }
    }
}
