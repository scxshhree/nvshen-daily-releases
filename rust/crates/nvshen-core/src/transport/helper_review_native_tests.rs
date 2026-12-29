//! H1-H4 follow-ups use the original Store/Account/Context/Actor/socket/journal.
//! Authored definitions only; root owns compilation and all execution.
use super::*;
async fn donation_case(fault:HelperFault) -> HelperRun {
    run_helper_fixture(helper_fixture(json!({"guild_donate":1}),7,None,NOW).await,HelperWorld::new(7),fault).await
}
fn assert_donation_unresolved(run:HelperRun) {
    let result=run.result.unwrap();assert_eq!(result.kind,Kind::Pending,"{result:#?}");assert_eq!(result.done,0);assert_eq!(run.trace.writes.len(),1);
    let path=run.source.join("diamond_spending.sqlite3");let rows=helper_rows(&path);assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"ack_prefix");assert_eq!(rows[0]["prefix"]["facts"]["partial"],true);assert_eq!(rows[0]["prefix"]["facts"]["unresolvedCategories"],json!([4]));
    let identity=crate::spending::identity("reopened-account-alias","obug",7,"ns_300").unwrap();assert!(crate::economic::Journal::for_role(&path,&identity,7,"ns_300").unwrap().helper_pending().unwrap());assert!(run.settings.guildboss_replacement_guard().is_err());
}
#[tokio::test]
async fn helper_h4_full_fixed_contribution_and_guild_exp_positive_is_independently_delivered() {
    let run=donation_case(HelperFault::None).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed);assert_eq!(result.done,1);assert_eq!(run.trace.writes.len(),1);
    let row=&helper_rows(&run.source.join("diamond_spending.sqlite3"))[0];assert_eq!(row["state"],"complete");assert_eq!(row["known"]["facts"]["fixedDonationRewards"],json!({"10":100,"16":50}));assert_eq!(row["known"]["facts"]["after"]["guild"]["exp"],150);assert_eq!(row["known"]["facts"]["partial"],false);
}
#[tokio::test]
async fn helper_h4_native_missing_guild_exp16_stays_unknown() {assert_donation_unresolved(donation_case(HelperFault::DonationMissing16).await);}
#[tokio::test]
async fn helper_h4_native_short_guild_exp16_stays_unknown() {assert_donation_unresolved(donation_case(HelperFault::DonationShort16).await);}
#[tokio::test]
async fn helper_h4_native_missing_personal_contribution10_stays_unknown() {assert_donation_unresolved(donation_case(HelperFault::DonationMissing10).await);}
#[tokio::test]
async fn helper_h4_native_all_fixed_awards_missing_never_turns_debited_attempt_ready() {assert_donation_unresolved(donation_case(HelperFault::DonationAllMissing).await);}
#[tokio::test]
async fn helper_h4_native_wrong_currency_cannot_substitute_for_fixed_guild_exp() {assert_donation_unresolved(donation_case(HelperFault::DonationWrongCurrency).await);}
#[tokio::test]
async fn helper_h4_native_guild_exp_dip_and_refund_do_not_supply_owned_reward() {
    let run=donation_case(HelperFault::DonationGuildRefund).await;assert_eq!(run.result.unwrap().kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);assert_ne!(helper_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");
}
#[tokio::test]
async fn helper_h4_known_other_category_prefix_survives_missing_donation_rewards_reopen_new_day_and_alias() {
    let run=run_helper_fixture(helper_fixture_guild(json!({"dj_2":true,"guild_donate":1}),7,None,NOW,3).await,HelperWorld::new(7),HelperFault::DonationMissing16).await;
    let result=run.result.unwrap();assert_eq!(result.kind,Kind::Pending);assert_eq!(result.done,1);assert_eq!(run.trace.writes.len(),1);let path=run.source.join("diamond_spending.sqlite3");let rows=helper_rows(&path);assert_eq!(rows[0]["state"],"ack_prefix");assert_eq!(rows[0]["prefix"]["facts"]["confirmedCategories"],json!([1]));
    let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let row:(String,Option<i64>)=db.query_row("SELECT state,spent FROM entries",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();assert_eq!(row,("pending".into(),None));drop(db);let original=fs::read(&path).unwrap();
    let alias=crate::spending::identity("other-account","obug",7,"ns_300").unwrap();assert!(crate::economic::Journal::for_role(&path,&alias,7,"ns_300").unwrap().helper_pending().unwrap());assert!(run.settings.guildboss_replacement_guard().is_err());
    let next=run.root.path().join("next");fs::create_dir(&next).unwrap();fs::write(next.join("task_params.json"),b"{}").unwrap();assert!(run.settings.import_folder(run.settings.snapshot().unwrap().revision.as_deref(),&next).is_err());
    let reopened=helper_fixture(json!({"dj_2":true,"guild_donate":1}),7,Some(run.source.clone()),NOW+86400).await;let retry=run_helper_fixture(reopened,HelperWorld::new(7),HelperFault::None).await;assert_eq!(retry.result.unwrap().kind,Kind::Pending);assert!(retry.trace.commands.is_empty());assert_eq!(fs::read(path).unwrap(),original);
}
async fn research_case(fault:HelperFault)->HelperRun {run_helper_fixture(helper_fixture(json!({"egg_switch":1}),7,None,NOW).await,HelperWorld::new(7),fault).await}
fn assert_real_crossed_end(row:&Value) {
    let original=&row["before"]["snapshot"];let observed=&row["known"]["facts"]["after"];let end=original["egg"]["sprite_hatchs"][0]["all_end_time"].as_u64().unwrap();
    assert!(original["now"].as_u64().unwrap()<end);assert!(observed["now"].as_u64().unwrap()>=end);
    assert!(row["before"]["native"].as_array().unwrap().iter().any(|fact|fact["command"]==1199));assert!(row["known"]["after"].as_array().unwrap().iter().any(|fact|fact["command"]==1199));
}
#[tokio::test]
async fn helper_h3_real_actor_server_clock_crosses_original_end_natural_maturity_has_zero_productive_count() {
    let run=research_case(HelperFault::NaturalMature).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Ready,"{result:#?}");assert_eq!(result.done,0);assert_eq!(run.trace.writes.len(),1);
    let rows=helper_rows(&run.source.join("diamond_spending.sqlite3"));let row=&rows[0];assert_eq!(row["state"],"complete");assert_real_crossed_end(row);assert_eq!(row["known"]["facts"]["researchNaturallyMatured"].as_array().unwrap().len(),1);assert_eq!(row["known"]["facts"]["researchClaimed"],json!([]));assert_eq!(row["known"]["facts"]["eggsStarted"],json!({}));
}
#[tokio::test]
async fn helper_h3_real_actor_matured_original_slot_can_be_claimed_with_owned_native_item_delivery() {
    let run=research_case(HelperFault::NaturalClaim).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{result:#?}");assert_eq!(result.done,1);assert_eq!(run.trace.writes.len(),1);
    let rows=helper_rows(&run.source.join("diamond_spending.sqlite3"));assert_real_crossed_end(&rows[0]);assert_eq!(rows[0]["known"]["facts"]["researchClaimed"].as_array().unwrap().len(),1);assert_eq!(rows[0]["known"]["facts"]["awards"]["111001"],1);assert_eq!(rows[0]["known"]["facts"]["eggsStarted"],json!({}));
}
#[tokio::test]
async fn helper_h3_real_actor_matured_claim_then_restart_consumes_one_original_egg_and_native_duration() {
    let run=research_case(HelperFault::NaturalRestart).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{result:#?}");assert_eq!(result.done,1);assert_eq!(run.trace.writes.len(),1);
    let rows=helper_rows(&run.source.join("diamond_spending.sqlite3"));let row=&rows[0];assert_real_crossed_end(row);assert_eq!(row["known"]["facts"]["researchClaimed"][0]["restarted"],true);assert_eq!(row["known"]["facts"]["eggsStarted"]["10601"],1);assert_eq!(row["known"]["facts"]["after"]["egg"]["sprite_hatchs"][0]["state"],1);
}
#[tokio::test]
async fn helper_h3_early_or_changed_item_slot_purchase_and_speedup_are_not_natural_maturity() {
    for fault in [HelperFault::EarlyMature,HelperFault::ResearchWrongItem,HelperFault::ResearchWrongSlot,HelperFault::ResearchPurchase,HelperFault::ResearchSpeedup] {
        let run=research_case(fault).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Pending,"{fault:?}: {result:#?}");assert_eq!(result.done,0);assert_eq!(run.trace.writes.len(),1);let rows=helper_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");
    }
}
#[tokio::test]
async fn helper_real_five_dungeon_wallet_item_families_and_same_bid_native_stacks_remain_distinct() {
    let run=run_helper_fixture(helper_fixture(json!({"dungeon_sweep_1":1,"dungeon_sweep_2":1,"dungeon_sweep_3":1,"dungeon_sweep_4":1,"dungeon_sweep_5":1}),7,None,NOW).await,HelperWorld::new(7),HelperFault::SameBidStacks).await;
    let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{result:#?}");assert_eq!(result.done,5);assert_eq!(run.trace.writes.len(),1);let rows=helper_rows(&run.source.join("diamond_spending.sqlite3"));let facts=&rows[0]["known"]["facts"];
    for (bid,quantity) in [(1,100000),(22,50000),(29903,10),(29904,2),(72001,4),(10450,60)]{assert_eq!(facts["awards"][bid.to_string()],quantity);}
    assert_eq!(facts["after"]["assets"]["hero_exp"].as_u64().unwrap()-facts["before"]["assets"]["hero_exp"].as_u64().unwrap(),50000);
    assert_eq!(facts["categories"][8]["item_list"].as_array().unwrap().iter().filter(|row|row["item_bid"]==29903).count(),2);assert_eq!(facts["diamondSpent"],300);
}
#[tokio::test]
async fn helper_paid_boolean_uses_real_native_remaining_num_delta_instead_of_one_boolean_one_purchase() {
    for (tier,old,want,actual,camp,maximum) in [(2usize,0u32,3u32,3u32,0u32,3u32),(2,2,3,1,0,3),(3,1,2,2,0,3),(2,8,5,2,1,10)] {
        let mut world=HelperWorld::new(7);world.point_step=want;world.point["camp_type"]=json!(camp);if camp==1{world.point["list"][1]["max"]=json!(maximum);world.point["list"][2]["max"]=json!(maximum);}world.point["list"][tier-1]["num"]=json!(old);let key=if tier==2{"dj_2"}else{"dj_3"};
        let run=run_helper_fixture(helper_fixture(json!({key:true}),7,None,NOW).await,world,HelperFault::None).await;assert_eq!(run.result.unwrap().kind,Kind::Completed);assert_eq!(run.trace.writes.len(),1);
        let rows=helper_rows(&run.source.join("diamond_spending.sqlite3"));let facts=&rows[0]["known"]["facts"];assert_eq!(facts["after"]["point"]["list"][tier-1]["num"],old+actual);assert_eq!(facts["diamondSpent"],actual*if tier==2{20}else{50});
    }
}
#[tokio::test]
async fn helper_dungeon_native_multiple_free_then_paid_and_partial_used_quota_settle_exact_actual_count() {
    for (used,want,actual,cost) in [(0u32,3u32,3u32,50u32),(1,3,3,100),(8,5,1,50)] {
        let mut world=HelperWorld::new(7);world.dungeons["list"][0]["day_num"]=json!(used);
        let run=run_helper_fixture(helper_fixture(json!({"dungeon_sweep_1":want}),7,None,NOW).await,world,HelperFault::None).await;assert_eq!(run.result.unwrap().kind,Kind::Completed);assert_eq!(run.trace.writes.len(),1);
        let rows=helper_rows(&run.source.join("diamond_spending.sqlite3"));let facts=&rows[0]["known"]["facts"];assert_eq!(facts["after"]["dungeons"]["list"][0]["day_num"],used+actual);assert_eq!(facts["diamondSpent"],cost);assert_eq!(facts["awards"]["1"],100000*actual);
    }
}
#[tokio::test]
async fn helper_actual_partial_10980_socket_write_retains_original_unknown_attempt_and_never_replays() {
    let f=helper_fixture(json!({"dj_2":true}),7,None,NOW).await;crate::transport::helper_native::set_partial_10980_write();
    let run=run_helper_fixture(f,HelperWorld::new(7),HelperFault::None).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Pending);assert_eq!(result.done,0);assert!(run.trace.writes.is_empty());assert_eq!(run.trace.partial.len(),1);
    assert_eq!(run.trace.partial[0].0,10980);assert!(run.trace.partial[0].1>2&&run.trace.partial[0].1<run.trace.partial[0].2);
    let path=run.source.join("diamond_spending.sqlite3");let rows=helper_rows(&path);assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"wire_entered");assert!(rows[0]["ack"].is_null());assert!(run.settings.guildboss_replacement_guard().is_err());
    let before=fs::read(&path).unwrap();let reopened=helper_fixture(json!({"dj_2":true}),7,Some(run.source.clone()),NOW+86400).await;let retry=run_helper_fixture(reopened,HelperWorld::new(7),HelperFault::None).await;assert_eq!(retry.result.unwrap().kind,Kind::Pending);assert!(retry.trace.commands.is_empty());assert_eq!(fs::read(path).unwrap(),before);
}
#[derive(Clone,Copy,Debug)]
enum SqlMutation {Raw,Identity,Day,Schema,Trigger,Index}
async fn real_sql_mutation(point:&'static str,change:SqlMutation) {
    let f=helper_fixture(json!({"dj_2":true}),7,None,NOW).await;let path=f.source.join("diamond_spending.sqlite3");let target=path.clone();let reached=Arc::new(std::sync::atomic::AtomicBool::new(false));let signal=reached.clone();
    crate::transport::helper_native::set_test_hook(point,Box::new(move |_| {
        signal.store(true,std::sync::atomic::Ordering::SeqCst);let db=Connection::open(&target).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();
        std::thread::spawn(move || {std::thread::sleep(Duration::from_millis(120));
            match change {
                SqlMutation::Raw=>{db.execute("UPDATE helper_attempts_v1 SET record_json=record_json || ' '",[]).unwrap();},
                SqlMutation::Identity=>{db.execute("UPDATE helper_attempts_v1 SET identity=?",["0".repeat(64)]).unwrap();},
                SqlMutation::Day=>{let raw:String=db.query_row("SELECT record_json FROM helper_attempts_v1",[],|row|row.get(0)).unwrap();let mut record:Value=serde_json::from_str(&raw).unwrap();record["before"]["day"]=json!(record["before"]["day"].as_i64().unwrap()+1);db.execute("UPDATE helper_attempts_v1 SET record_json=?",[serde_json::to_string(&record).unwrap()]).unwrap();},
                SqlMutation::Schema=>{db.execute_batch("ALTER TABLE helper_attempts_v1 ADD COLUMN unexpected TEXT").unwrap();},
                SqlMutation::Trigger=>{db.execute_batch("CREATE TRIGGER helper_untrusted AFTER UPDATE ON helper_attempts_v1 BEGIN SELECT 1; END").unwrap();},
                SqlMutation::Index=>{db.execute_batch("CREATE INDEX helper_untrusted_index ON helper_attempts_v1(identity)").unwrap();},
            }db.execute_batch("COMMIT").unwrap();
        });
    }));
    let run=run_helper_fixture(f,HelperWorld::new(7),HelperFault::None).await;assert!(reached.load(std::sync::atomic::Ordering::SeqCst),"original SQL boundary was not reached: {point}/{change:?}");
    let result=run.result.unwrap();assert_eq!(result.kind,Kind::Pending,"{point}/{change:?}: {result:#?}");assert_eq!(result.done,0);assert_eq!(run.trace.writes.len(),usize::from(point=="confirm-before-lock"));
    let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let raw:String=db.query_row("SELECT record_json FROM helper_attempts_v1",[],|row|row.get(0)).unwrap();let record:Value=serde_json::from_str(&raw).unwrap();assert_ne!(record["state"],"complete");assert!(record["known"].is_null());
    let ledger:(String,Option<i64>)=db.query_row("SELECT state,spent FROM entries",[],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();assert_eq!(ledger,("pending".into(),None));drop(db);assert!(run.settings.guildboss_replacement_guard().is_err());
}
#[tokio::test]
async fn helper_actual_socket_immediate_wait_rejects_changed_raw_identity_day_schema_trigger_and_index() {
    for change in [SqlMutation::Raw,SqlMutation::Identity,SqlMutation::Day,SqlMutation::Schema,SqlMutation::Trigger,SqlMutation::Index] {real_sql_mutation("socket-before-lock",change).await;}
}
#[tokio::test]
async fn helper_actual_confirm_immediate_wait_rejects_changed_original_raw_row_and_schema_without_terminal_update() {
    for change in [SqlMutation::Raw,SqlMutation::Identity,SqlMutation::Day,SqlMutation::Schema,SqlMutation::Trigger,SqlMutation::Index] {real_sql_mutation("confirm-before-lock",change).await;}
}
async fn late_native_unknown_into_helper(from:PathBuf,table:&'static str) {
    let original=fs::read(&from).unwrap();let f=helper_fixture(json!({"dj_1":1}),7,None,NOW).await;let target=f.source.join("diamond_spending.sqlite3");let donor=from.clone();
    let reached=Arc::new(std::sync::atomic::AtomicBool::new(false));let signal=reached.clone();
    crate::transport::helper_native::set_test_hook("socket-before-lock",Box::new(move |_|{signal.store(true,std::sync::atomic::Ordering::SeqCst);copy_real_pending_table(&donor,&target,table);}));
    let run=run_helper_fixture(f,HelperWorld::new(7),HelperFault::None).await;assert!(reached.load(std::sync::atomic::Ordering::SeqCst));let result=run.result.unwrap();assert_eq!(result.kind,Kind::Pending);assert_eq!(result.done,0);assert!(run.trace.writes.is_empty());assert!(run.settings.guildboss_replacement_guard().is_err());assert_eq!(fs::read(from).unwrap(),original);
    assert_eq!(helper_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"wire_entered");
}
#[tokio::test]
async fn boss_real_unknown_arriving_at_original_helper_socket_is_rechecked_on_same_sql_connection() {
    let(_donor,path)=super::super::bossrealm_native_tests::helper_boundary::pending_donor(7).await;late_native_unknown_into_helper(path,"bossrealm_attempts_v1").await;
}
#[tokio::test]
async fn endless_real_unknown_arriving_at_original_helper_socket_is_rechecked_on_same_sql_connection() {
    let(_donor,path)=super::super::endless2_native_tests::helper_boundary::pending_donor(7).await;late_native_unknown_into_helper(path,"endless2_attempts_v1").await;
}
