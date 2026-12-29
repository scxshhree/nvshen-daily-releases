//! Independent original queued TCP/SQL scenarios for combined native diamonds.
use super::*;

#[derive(Clone,Copy)]
pub(super) struct Payment {pub(super) gold:u32,pub(super) red:u32,pub(super) gold_debit:u32,pub(super) red_debit:u32}
thread_local! {static PAYMENT:Cell<Option<Payment>>=const {Cell::new(None)};}
pub(super) fn scenario()->Option<Payment> {PAYMENT.with(Cell::get)}
pub(super) struct Reset;
impl Drop for Reset {fn drop(&mut self) {PAYMENT.with(|p|p.set(None));}}
pub(super) fn install(pay:Payment)->Reset {
    assert_eq!(pay.gold_debit+pay.red_debit,220);
    assert!(pay.red>0);
    PAYMENT.with(|p|{assert!(p.replace(Some(pay)).is_none());});Reset
}
pub(super) fn split()->Payment {Payment {gold:100,red:150,gold_debit:70,red_debit:150}}
fn amounts(run:&Run,gold:u32,red:u32,income:bool) {
    let known:Value=serde_json::from_str(run.rows[0].known.as_ref().unwrap()).unwrap();
    let facts=&known["facts"];
    assert_eq!((facts["grossGoldDebit"].as_u64(),facts["grossRedGoldDebit"].as_u64()),(Some(gold.into()),Some(red.into())));
    assert_eq!(facts["grossDiamondDebit"],220);
    assert_eq!(facts["grossGoldIncome"],if income {gold}else{0});
    assert_eq!(facts["grossRedGoldIncome"],if income {red}else{0});
    assert_eq!(facts["grossDiamondIncome"],if income {220}else{0});
    let before:Value=serde_json::from_str(&run.rows[0].before).unwrap();
    assert_eq!(before["proposal"]["consumption"],json!({"CombinedDiamonds":{"asset_id":3,"total":220}}));
    assert_eq!(before["proposal"]["originalOptions"],Route::Paid.options());
}

#[tokio::test]
async fn recruit_mixed_actual_both_coins_red_only_and_gold_only_with_red_balance_are_not_predicted() {
    for pay in [split(),Payment {gold:0,red:440,gold_debit:0,red_debit:220},
        Payment {gold:500,red:50,gold_debit:220,red_debit:0}] {
        let _reset=install(pay);
        let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;
        let raw=fs::read(fixture.source.join("task_params.json")).unwrap();
        let run=fixture.run(Route::Paid,Fault::None,None).await;
        assert_complete(&run,Route::Paid,0);amounts(&run,pay.gold_debit,pay.red_debit,false);
        assert_eq!(run.trace.entries_at_wire[0].reserved,220);
        let known:Value=serde_json::from_str(run.rows[0].known.as_ref().unwrap()).unwrap();
        assert_eq!(known["facts"]["gross"]["newOwnedIds"],json!([9001]));
        assert!(original_journal(&fixture,&run.rows[0]).recruit_pending().unwrap().is_empty());
        assert_eq!(fs::read(fixture.source.join("task_params.json")).unwrap(),raw);
    }
}

#[tokio::test]
async fn recruit_mixed_actual_same_coin_ack_rewards_preserve_gross_ledger_income_not_net_zero() {
    let pay=split();let _reset=install(pay);
    let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;
    let run=fixture.run(Route::Paid,Fault::Collision,None).await;
    assert_complete(&run,Route::Paid,220);amounts(&run,70,150,true);
    let known:Value=serde_json::from_str(run.rows[0].known.as_ref().unwrap()).unwrap();
    assert_eq!(known["facts"]["after"]["wallet"]["data"]["gold"],pay.gold);
    assert_eq!(known["facts"]["after"]["wallet"]["data"]["red_gold"],pay.red);
    assert!(original_journal(&fixture,&run.rows[0]).recruit_pending().unwrap().is_empty());
}

#[tokio::test]
async fn recruit_mixed_actual_combined_reserve_boundary_and_saved_zero_policy_remain_authoritative() {
    let _reset=install(split());
    let mut allowed=Fixture::new_with_reserve(Route::Paid,Purpose::Manual,30).await;
    let run=allowed.run(Route::Paid,Fault::None,None).await;assert_complete(&run,Route::Paid,0);
    let mut blocked=Fixture::new_with_reserve(Route::Paid,Purpose::Manual,31).await;
    let run=blocked.run(Route::Paid,Fault::None,None).await;
    assert!(run.trace.draws().is_empty());assert!(run.rows.is_empty());assert!(run.entries.is_empty());
    let mut zero=Fixture::new(Route::Paid,Purpose::Manual).await;
    save_care(&zero.settings,0);
    let run=zero.run(Route::Paid,Fault::None,None).await;
    assert!(run.trace.draws().is_empty());assert!(run.rows.is_empty());assert!(run.entries.is_empty());
}

#[tokio::test]
async fn recruit_mixed_actual_unknown_restart_keeps_original_raw_receipts_and_debit_no_requests() {
    let _reset=install(split());
    let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;
    let first=fixture.run(Route::Paid,Fault::MissingAck,None).await;first.pending();
    assert_eq!(first.trace.draws().len(),1);assert_eq!(first.entries[0].reserved,220);
    let rows=first.rows.clone();let entries=first.entries.clone();
    let mut restarted=fixture.restart(Purpose::Manual).await;
    let next=restarted.run(Route::Paid,Fault::None,None).await;
    assert!(next.trace.requests.is_empty());assert_eq!(next.rows,rows);assert_eq!(next.entries,entries);
}

#[tokio::test]
async fn recruit_mixed_actual_native_new_partner_detail_and_ack_source_policy_stay_required() {
    let _reset=install(split());
    for fault in [Fault::MissingNewDetail,Fault::NewIdMismatch,Fault::SourceAfterAck,Fault::PolicyAfterAck] {
        let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;
        let run=fixture.run(Route::Paid,fault,None).await;run.pending();
        assert_eq!(run.trace.draws().len(),1);assert!(run.rows[0].known.is_none());
        assert_eq!(run.entries[0].spent,None);assert_eq!(run.entries[0].state,"pending");
    }
}

#[tokio::test]
async fn recruit_mixed_actual_sqlite_equal_total_relabel_or_gross_income_forgery_is_storage() {
    let _reset=install(split());
    let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;
    let run=fixture.run(Route::Paid,Fault::Collision,None).await;assert_complete(&run,Route::Paid,220);
    let row=&run.rows[0];let journal=original_journal(&fixture,row);let db=Connection::open(fixture.journal()).unwrap();
    for mutation in 0..3 {
        restore_draw(&db,row);let mut changed=Vec::new();
        for raw in [row.known.as_ref().unwrap(),row.terminal.as_ref().unwrap()] {
            let parsed:Value=serde_json::from_str(raw).unwrap();let mut facts=parsed["facts"].clone();
            match mutation {
                0=>{facts["grossGoldDebit"]=json!(71);facts["grossRedGoldDebit"]=json!(149);},
                1=>{facts["grossGoldIncome"]=json!(71);facts["grossRedGoldIncome"]=json!(149);},
                2=>{facts["grossRedGoldIncome"]=json!(151);facts["grossDiamondIncome"]=json!(221);},
                _=>unreachable!(),
            }
            let payment=json!({"grossGoldDebit":facts["grossGoldDebit"],
                "grossRedGoldDebit":facts["grossRedGoldDebit"],"grossGoldIncome":facts["grossGoldIncome"],
                "grossRedGoldIncome":facts["grossRedGoldIncome"],"grossDiamondDebit":facts["grossDiamondDebit"],
                "grossDiamondIncome":facts["grossDiamondIncome"]});
            facts["gross"]["combinedPayment"]=payment;
            changed.push(replace_value(raw,&parsed["facts"],&facts));
        }
        db.execute("UPDATE recruit_draw_attempts_v1 SET known_json=?,terminal_json=? WHERE id=?",
            rusqlite::params![changed[0],changed[1],row.id]).unwrap();
        db.execute("UPDATE entries SET income=? WHERE id=?",rusqlite::params![if mutation==2 {221}else{220},row.debit.as_ref().unwrap()]).unwrap();
        rejected_without_panic(&journal,&fixture.journal());
    }
    restore_draw(&db,row);db.execute("UPDATE entries SET income=220 WHERE id=?",[row.debit.as_ref().unwrap()]).unwrap();
    assert!(journal.recruit_pending().unwrap().is_empty());
}


async fn rebind_mixed_role_alias_day(fixture:Fixture,alias:bool,next_day:bool)->Fixture {
    let Fixture {root,source,accounts,settings,authority,actor,peer,..}=fixture;
    assert!(actor.is_none()&&peer.is_none());drop(authority);
    let accounts=if alias {
        let path=accounts.parent().unwrap().join("mixed-alias.protected");
        let store=AccountStore::new(path.clone());
        let mut account=NewAccount::temporary("mixed-recruit-alias".into(),"synthetic-password".into(),Channel::Gjx);
        account.binding=Some(Binding {rid:7,server_id:"ns_300".into(),name:"Fixture".into()});
        store.add(None,account).unwrap();path
    } else {accounts};
    let epoch=NOW+if next_day {86_400}else{0};
    Fixture::bind_server_origin315(root,source,accounts,settings,Purpose::Manual,epoch,Instant::now()).await
}

#[tokio::test]
async fn recruit_mixed_actual_unknown_alias_and_next_day_preserve_original_pending_no_queued_requests() {
    let _reset=install(split());
    for (alias,next_day) in [(true,false),(false,true),(true,true)] {
        let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;
        let first=fixture.run(Route::Paid,Fault::MissingAck,None).await;first.pending();
        let before:Value=serde_json::from_str(&first.rows[0].before).unwrap();
        assert_eq!(before["proposal"]["consumption"],json!({"CombinedDiamonds":{"asset_id":3,"total":220}}));
        let mut policy=crate::spending::Policy::default();policy.day_limit=10_000_000;policy.reserve=0;
        for limit in policy.categories.values_mut() {*limit=10_000_000;}
        let account=if alias {"mixed-recruit-alias"}else{"recruit71"};
        let timestamp=before["timestamp"].as_i64().unwrap()+if next_day {86_400}else{0};
        let gate=crate::spending::Gate::new(&fixture.journal(),account,"gjx",7,"ns_300",policy).unwrap();
        assert!(matches!(gate.begin("other",1,1_000_000,timestamp,crate::spending::Options::default()),
            Err(crate::spending::Error::Pending)));
        assert_eq!(draw_rows(&fixture.journal()),first.rows);assert_eq!(ledger(&fixture.journal()),first.entries);
        let mut rebound=rebind_mixed_role_alias_day(fixture,alias,next_day).await;
        let second=rebound.run(Route::Paid,Fault::None,None).await;
        assert!(second.trace.requests.is_empty(),"alias={alias} next_day={next_day}");
        assert_eq!(second.rows,first.rows);assert_eq!(second.entries,first.entries);
    }
}
