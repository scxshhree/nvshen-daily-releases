//! Real queued Actor/TCP regressions for tickets, original max_buy and list refresh.
use super::*;
use crate::arena235_domain::completion::ControlKind;

pub(super) fn item_completion(bid:u32,quantity:u32)->Value {
    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["10500"].iter().find(|field|field.name=="item_list").unwrap().fields;
    let mut row=defaults(fields);row["id"]=json!(42);row["base_id"]=json!(bid);row["quantity"]=json!(quantity);row["pos"]=json!(1);row
}
pub(super) fn bag_completion(world:&ArenaWorld235)->Option<Vec<u8>> {
    if world.tickets==0&&!world.full_absence&&!world.ticket_empty_fixture {return None;}
    let items=if world.tickets>0 {vec![item_completion(10103,world.tickets)]}
        else if world.full_absence {vec![item_completion(10001,1)]}else{Vec::new()};
    let mut bytes=frame(10500,json!({"volume":1,"item_list":items}));bytes.extend(frame(10504,json!({"item_list":[]})));Some(bytes)
}
pub(super) async fn control_completion(peer:&mut TcpStream,world:&mut ArenaWorld235,command:u16,value:&Value,
    fault:ArenaFault235,cancel:&CancellationToken,started:Instant)->bool {
    if !matches!(command,20206|20207) {return false;}
    assert!(world.full_absence||world.refresh_fixture,"old fixtures must never reach a new control");
    let reply=frame(command,json!({"code":1,"msg":"accepted"}));peer.write_all(&reply).await.unwrap();
    if fault==ArenaFault235::ControlCancelCompletion {cancel.cancel();return true;}
    if command==20207 {
        assert_eq!(value,&json!({"num":1}));world.bought+=1;
        if fault!=ArenaFault235::BuyNoResourceCompletion {world.free+=1;}
        let gold=world.wallet["gold"].as_u64().unwrap();world.wallet["gold"]=json!(gold-20);
        if fault==ArenaFault235::BuyHiddenDebitCompletion {
            peer.write_all(&frame(10305,json!({"assets":[{"label":3,"val":gold-30}]}))).await.unwrap();
        }
        peer.write_all(&frame(10305,json!({"assets":[{"label":3,"val":gold-20}]}))).await.unwrap();
    }else {
        assert_eq!(value,&json!({}));
        if fault!=ArenaFault235::RefreshNoChangeCompletion {
            world.refreshes+=1;world.ref_time=world.now+started.elapsed().as_secs() as u32+3;
        }
    }
    true
}
pub(super) fn ticket_debit_completion(world:&mut ArenaWorld235,fault:ArenaFault235)->Vec<u8> {
    if world.free>0 {return Vec::new();}
    assert!(world.tickets>0);let spent=if fault==ArenaFault235::TicketDoubleCompletion {2}else{1};
    world.tickets=world.tickets.checked_sub(spent).unwrap();
    if world.tickets==0 {frame(10511,json!({"item_list":[{"storage":1,"id":42,"pos":1}]}))}
    else {let mut row=item_completion(10103,world.tickets);row["storage"]=json!(1);
        // Native10512 includes this field although the10500 bag row does not.
        row["holy_eqm_attr"]=json!([]);row["gemstones"]=json!([]);frame(10512,json!({"item_list":[row]}))}
}
async fn funded_fixture_completion(options:Value,other:u64)->Fixture {
    let first=fixture235(options).await;
    let Fixture {root,source,accounts,settings,authority,actor,peer,..}=first;drop((authority,actor,peer));
    let saved=settings.snapshot().unwrap();let mut care=saved.care;
    care["spending"]["reserve"]=json!(0);care["spending"]["day_limit"]=json!(1000);care["spending"]["categories"]["other"]=json!(other);
    settings.save_care(saved.revision.as_deref(),None,care).unwrap();
    Fixture::bind(root,source,accounts,settings,Purpose::Manual).await
}
fn control_rows_completion(path:&Path)->Vec<Value> {
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='arena_controls_v1')",[],|row|row.get(0)).unwrap();
    if !exists {return Vec::new();}
    let mut statement=db.prepare("SELECT record_json FROM arena_controls_v1 ORDER BY rowid").unwrap();
    let rows=statement.query_map([],|row|row.get::<_,String>(0)).unwrap();
    rows.map(|row|serde_json::from_str(&row.unwrap()).unwrap()).collect()
}

#[tokio::test]
async fn arena_completion_observed_native_ticket_settles_exact_instance_without_purchase_or_diamonds() {
    let mut world=ArenaWorld235::new(1);world.free=0;world.tickets=2;
    let run=run235(fixture235(options235(1)).await,world,ArenaFault235::None).await;
    let report=run.report.unwrap();assert_eq!(report.settled,1);assert_eq!(report.tickets_used,1);assert!(!report.pending);
    assert_eq!(run.trace.draws.len(),1);assert!(!run.trace.commands.contains(&20207));
    let row:Value=serde_json::from_str(&states235(&run.source.join("diamond_spending.sqlite3"))[0].1).unwrap();
    assert_eq!(row["state"],"complete");assert_eq!(row["known"]["facts"]["freeAttemptsUsed"],0);
}

#[tokio::test]
async fn arena_completion_ticket_double_debit_keeps_original_battle_pending_and_never_retries() {
    let mut world=ArenaWorld235::new(1);world.free=0;world.tickets=2;
    let run=run235(fixture235(options235(1)).await,world,ArenaFault235::TicketDoubleCompletion).await;
    let report=run.report.unwrap();assert_eq!(report.settled,0);assert!(report.pending);assert_eq!(run.trace.draws.len(),1);
    assert!(!run.trace.commands.contains(&20207));
    let original=states235(&run.source.join("diamond_spending.sqlite3"));
    let retry=run235(Fixture::bind(run.root,run.source,run.accounts,run.settings,Purpose::Manual).await,
        ArenaWorld235::new(1),ArenaFault235::None).await;
    assert!(retry.report.unwrap().pending);assert!(retry.trace.draws.is_empty());
    assert_eq!(states235(&retry.source.join("diamond_spending.sqlite3")),original);
}

#[tokio::test]
async fn arena_completion_saved_one_purchase_reserves_original_budget_and_confirms_native_counter_and_gross_wallet() {
    let mut options=options235(1);options["max_buy"]=json!(1);
    let mut world=ArenaWorld235::new(1);world.free=0;world.full_absence=true;
    let run=run235(funded_fixture_completion(options,20).await,world,ArenaFault235::None).await;
    let report=run.report.unwrap();assert_eq!(report.bought,1);assert_eq!(report.settled,1);assert!(!report.pending);
    assert_eq!(run.trace.commands.iter().filter(|command|**command==20207).count(),1);
    let path=run.source.join("diamond_spending.sqlite3");let controls=control_rows_completion(&path);assert_eq!(controls.len(),1);
    assert_eq!(controls[0]["state"],"complete");assert_eq!(controls[0]["known"]["facts"]["grossGoldDebit"],20);
    let db=Connection::open(&path).unwrap();
    let debit:(i64,i64,String)=db.query_row("SELECT reserved,spent,state FROM entries",[],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();
    assert_eq!(debit,(20,20,"confirmed".into()));
}

#[tokio::test]
async fn arena_completion_saved_two_purchase_limit_preserves_prefix_and_never_buys_a_third_attempt() {
    let mut options=options235(3);options["max_buy"]=json!(2);
    let mut world=ArenaWorld235::new(1);world.free=0;world.full_absence=true;
    let run=run235(funded_fixture_completion(options,100).await,world,ArenaFault235::None).await;
    let report=run.report.unwrap();assert_eq!(report.bought,2);assert_eq!(report.settled,2);assert!(!report.goal_reached);assert!(!report.pending);
    assert_eq!(run.trace.commands.iter().filter(|command|**command==20207).count(),2);
    let path=run.source.join("diamond_spending.sqlite3");assert_eq!(control_rows_completion(&path).len(),2);
    let db=Connection::open(&path).unwrap();
    assert_eq!(db.query_row::<i64,_,_>("SELECT SUM(spent) FROM entries WHERE state='confirmed'",[],|row|row.get(0)).unwrap(),40);
}

#[tokio::test]
async fn arena_completion_preview_with_saved_buy_limit_does_not_reserve_or_acquire_when_free_is_zero() {
    let mut options=options235(1);options["max_buy"]=json!(3);options["dry_run"]=json!(true);
    let mut world=ArenaWorld235::new(1);world.free=0;world.full_absence=true;
    let run=run235(funded_fixture_completion(options,100).await,world,ArenaFault235::None).await;
    let report=run.report.unwrap();assert_eq!(report.settled,0);assert_eq!(report.bought,0);assert!(!report.pending);
    assert!(!run.trace.commands.iter().any(|command|matches!(*command,20203|20206|20207|20209)));
    assert!(control_rows_completion(&run.source.join("diamond_spending.sqlite3")).is_empty());
    let db=Connection::open(run.source.join("diamond_spending.sqlite3")).unwrap();
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM sqlite_master WHERE name='entries'",[],|row|row.get(0)).unwrap(),0);
}

#[tokio::test]
async fn arena_completion_zero_limit_budget_denial_and_sparse_unknown_absence_do_not_send_purchase() {
    for mode in [0,1,2] {
        let mut options=options235(1);options["max_buy"]=json!(if mode==0 {0}else{1});
        let mut world=ArenaWorld235::new(1);world.free=0;world.full_absence=mode!=2;
        let run=run235(funded_fixture_completion(options,if mode==1 {0}else{20}).await,world,ArenaFault235::None).await;
        assert_eq!(run.report.unwrap().settled,0);assert!(run.trace.draws.is_empty());assert!(!run.trace.commands.contains(&20207));
        assert!(control_rows_completion(&run.source.join("diamond_spending.sqlite3")).is_empty());
    }
}

#[tokio::test]
async fn arena_completion_purchase_missing_resource_or_hidden_gross_debit_preserves_independent_pending_row() {
    for fault in [ArenaFault235::BuyNoResourceCompletion,ArenaFault235::BuyHiddenDebitCompletion,ArenaFault235::ControlCancelCompletion] {
        let mut options=options235(1);options["max_buy"]=json!(1);
        let mut world=ArenaWorld235::new(1);world.free=0;world.full_absence=true;
        let run=run235(funded_fixture_completion(options,100).await,world,fault).await;
        let report=run.report.unwrap();assert!(report.pending);assert_eq!(report.settled,0);assert!(run.trace.draws.is_empty());
        let path=run.source.join("diamond_spending.sqlite3");let original=control_rows_completion(&path);assert_eq!(original.len(),1);
        assert_ne!(original[0]["state"],"complete");
        let retry=run235(Fixture::bind(run.root,run.source,run.accounts,run.settings,Purpose::Manual).await,
            ArenaWorld235::new(1),ArenaFault235::None).await;
        assert!(retry.report.unwrap().pending);assert!(retry.trace.draws.is_empty());assert!(!retry.trace.commands.contains(&20207));
        assert_eq!(control_rows_completion(&path),original);
    }
}

#[tokio::test]
async fn arena_completion_exhausted_native_opponents_refresh_once_then_continue_same_original_actor() {
    let mut world=ArenaWorld235::new(1);world.refresh_fixture=true;
    let run=run235(fixture235(options235(2)).await,world,ArenaFault235::None).await;
    let report=run.report.unwrap();assert_eq!(report.settled,2);assert_eq!(report.refreshed,1);assert!(!report.pending);
    assert_eq!(run.trace.commands.iter().filter(|command|**command==20206).count(),1);
    let rows=control_rows_completion(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");
    assert_ne!(run.trace.draws[0]["rid"],run.trace.draws[1]["rid"]);
}

#[tokio::test]
async fn arena_completion_refresh_ack_without_fresh_state_retains_pending_and_stops_without_second_refresh() {
    let mut world=ArenaWorld235::new(1);world.refresh_fixture=true;
    let run=run235(fixture235(options235(2)).await,world,ArenaFault235::RefreshNoChangeCompletion).await;
    let report=run.report.unwrap();assert_eq!(report.settled,1);assert!(report.pending);assert_eq!(run.trace.draws.len(),1);
    assert_eq!(run.trace.commands.iter().filter(|command|**command==20206).count(),1);
    assert_ne!(control_rows_completion(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");
}

#[tokio::test]
async fn arena_completion_refresh_cooldown_above_twenty_seconds_keeps_confirmed_prefix_without_reservation() {
    let mut world=ArenaWorld235::new(1);world.refresh_fixture=true;world.ref_time=NOW+100;
    let run=run235(fixture235(options235(2)).await,world,ArenaFault235::None).await;
    let report=run.report.unwrap();assert_eq!(report.settled,1);assert_eq!(report.refreshed,0);assert!(!report.pending);
    assert!(!run.trace.commands.contains(&20206));assert_eq!(run.trace.draws.len(),1);
    assert!(control_rows_completion(&run.source.join("diamond_spending.sqlite3")).is_empty());
}

#[tokio::test]
async fn arena_completion_corrupt_completed_purchase_is_rejected_by_original_gate_without_new_debit() {
    let mut options=options235(1);options["max_buy"]=json!(1);
    let mut world=ArenaWorld235::new(1);world.free=0;world.full_absence=true;
    let run=run235(funded_fixture_completion(options,100).await,world,ArenaFault235::None).await;
    assert_eq!(run.report.unwrap().bought,1);let path=run.source.join("diamond_spending.sqlite3");
    let mut row=control_rows_completion(&path).remove(0);row["known"]["facts"]["grossGoldDebit"]=json!(0);
    let db=Connection::open(&path).unwrap();
    db.execute("UPDATE arena_controls_v1 SET record_json=?",[serde_json::to_string(&row).unwrap()]).unwrap();drop(db);
    let mut policy=crate::spending::Policy::default();policy.day_limit=1000;policy.reserve=0;policy.categories.insert("other".into(),1000);
    let gate=crate::spending::Gate::new(&path,"same-role-completion-alias","gjx",7,"ns_300",policy).unwrap();
    assert!(matches!(gate.begin("other",20,10000,i64::from(NOW),crate::spending::Options::default()),Err(crate::spending::Error::Storage)));
    assert_eq!(Connection::open(&path).unwrap().query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap(),1);
}

#[test]
fn arena_completion_control_protocol_and_original_zero_false_limits_are_exact() {
    let codec=Codec::bundled().unwrap();assert_eq!(codec.encode(20207,&ControlKind::Buy.values()).unwrap(),vec![0,1]);
    assert!(codec.encode(20206,&ControlKind::Refresh.values()).unwrap().is_empty());
    assert_eq!(ControlKind::Buy.price(),20);assert_eq!(ControlKind::Refresh.price(),0);
    assert!(crate::economic_callers::arena235::ArenaOptions315::parse(&json!({"max_buy":0,"is_auto":false})).is_ok());
    assert_eq!(crate::arena235_domain::completion::buy_limit(&json!({"max_buy":false})).unwrap(),0);
    assert_eq!(crate::arena235_domain::completion::buy_limit(&json!({"max_buy":true})).unwrap(),1);
    assert!(crate::economic_callers::arena235::ArenaOptions315::parse(&json!({"max_buy":false})).is_ok());
}

#[path="arena_read_assembly_tests.rs"]
pub(super) mod assembly;

#[path="arena_replacement_tests.rs"]
mod replacement_tests;
