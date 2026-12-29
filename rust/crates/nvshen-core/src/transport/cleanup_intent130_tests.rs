//! Child of the actual117 TCP fixture module, not a second Cargo tree or authority factory.
#[path="history146_cleanup_tests.rs"]
pub(in crate::transport::recruit_native_read::cleanup) mod history146;
use super::*;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum Route130 {Free,Ticket,Normal,Friendship,Paid}
impl Route130 {
    pub(super) fn pool(self)->u16 {match self {Self::Normal=>100,Self::Friendship=>200,_=>300}}
    pub(super) fn request(self)->Value {json!({"group_id":self.pool(),"times":1,"recruit_type":match self {
        Self::Free=>1,Self::Paid=>3,_=>4}})}
    fn options(self)->Value {json!({"high_times":u8::from(matches!(self,Self::Free|Self::Ticket|Self::Paid)),
        "normal_times":u8::from(self==Self::Normal),"friend_times":u8::from(self==Self::Friendship),
        "allow_gold":self==Self::Paid,"dry_run":false})}
    pub(super) fn gains(self)->(u32,u32) {match self {Self::Normal=>(1000,1),Self::Friendship=>(2000,2),_=>(5000,20)}}
}
thread_local! {
    static DROP_WALLET:Cell<bool>=const {Cell::new(false)};
    static ROUTE_BLOCKED:Cell<bool>=const {Cell::new(false)};
    static PREFLIGHT_AUDIT:std::cell::RefCell<Option<(PathBuf,Vec<u8>)>>=const {std::cell::RefCell::new(None)};
}
pub(super) fn take_wallet_drop()->bool {DROP_WALLET.with(|value|value.replace(false))}
pub(super) fn route_blocked()->bool {ROUTE_BLOCKED.with(Cell::get)}
pub(super) fn after_preview_native_change(world:&mut World)->Vec<u8> {
    if !route_blocked() {return vec![];}
    match world.route {
        Route130::Free=>frame(23202,json!({"group_id":300,"free_times":0,"free_cd_end":0})),
        Route130::Ticket|Route130::Normal=>{let id=if world.route==Route130::Ticket {101}else{100};
            world.items.retain(|row|row["id"]!=id);frame(10511,json!({"item_list":[{"storage":1,"id":id,"pos":id}]}))},
        Route130::Friendship=>{world.wallet["friend_point"]=json!(50);frame(10305,json!({"assets":[{"label":14,"val":50}]}))},
        Route130::Paid=>vec![],
    }
}
pub(super) fn before_preview_audit(path:&Path) {
    PREFLIGHT_AUDIT.with(|slot|if let Some((expected,bytes))=slot.borrow_mut().take() {
        assert_eq!(path,expected);assert_eq!(fs::read(path).unwrap(),bytes,
            "actual read-only preflight changed the original selected database before11075");
        assert!(rows(path,"recruit_cleanup_attempts_v1").is_empty());assert!(rows(path,"recruit_draw_attempts_v1").is_empty());
    });
}
struct Reset130;
impl Drop for Reset130 {fn drop(&mut self) {DROP_WALLET.with(|value|value.set(false));
    ROUTE_BLOCKED.with(|value|value.set(false));
    let _=PREFLIGHT_AUDIT.with(|slot|slot.borrow_mut().take());crate::recruit_domain::corrupt_cleanup_intent_for_test(0);}}
#[derive(Clone,Copy)]
struct Policy130 {day:u64,other:u64,reserve:u64,role_zero:bool}
impl Default for Policy130 {fn default()->Self {Self {day:440,other:440,reserve:0,role_zero:false}}}
fn care(policy:Policy130)->Value {let mut value=crate::care::defaults();
    value["spending"]["day_limit"]=json!(policy.day);value["spending"]["reserve"]=json!(policy.reserve);
    value["spending"]["categories"]["other"]=json!(policy.other);value}
fn gate(path:&Path,policy:Policy130)->crate::spending::Gate {
    crate::spending::Gate::new(path,"recruit71","gjx",7,"ns_300",
        serde_json::from_value(care(policy)["spending"].clone()).unwrap()).unwrap()
}
fn old_spend(path:&Path,amount:u64,confirmed:bool) {
    let policy=Policy130 {day:10000,other:10000,..Policy130::default()};
    let mut debit=gate(path,policy).begin("other",amount,10000,i64::from(NOW),crate::spending::Options::default()).unwrap();
    if confirmed {debit.mark_sent(i64::from(NOW)).unwrap();debit.confirm(amount,0).unwrap();}
}
impl Fixture {
    async fn configured130(route:Route130,policy:Option<Policy130>)->Self {
        Self::configured130_source(route,policy,false).await
    }
    async fn configured130_with_imported_lock(route:Route130,policy:Option<Policy130>)->Self {
        Self::configured130_source(route,policy,true).await
    }
    async fn configured130_source(route:Route130,policy:Option<Policy130>,existing_lock:bool)->Self {
        let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();
        fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"recruit":route.options()})).unwrap()).unwrap();
        if existing_lock{fs::write(source.join("unattended.lock"),b"").unwrap();}
        action::test_history146_before_import(&source);
        let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();
        if let Some(policy)=policy.filter(|_|!action::test_history146_skip_gui_default()) {
            let snapshot=settings.snapshot().unwrap();settings.save_care(snapshot.revision.as_deref(),None,care(policy)).unwrap();
            if policy.role_zero {
                let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
                let snapshot=settings.snapshot().unwrap();let zero=Policy130 {other:0,role_zero:false,..policy};
                settings.save_care(snapshot.revision.as_deref(),Some(&identity),care(zero)).unwrap();
            }
        }
        let accounts_dir=root.path().join("accounts");fs::create_dir(&accounts_dir).unwrap();
        let accounts=accounts_dir.join("accounts.protected");let store=AccountStore::new(accounts.clone());
        let mut new=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);
        new.binding=Some(Binding {rid:7,server_id:"ns_300".into(),name:"Fixture".into()});store.add(None,new).unwrap();
        Self::bind(root,source,accounts,settings).await
    }
}
impl World {
    fn route130(route:Route130)->Self {let mut world=Self::full(21);world.route=route;
        if route==Route130::Ticket {world.items.push(item(101,10403,2));}
        if route==Route130::Normal {world.items.push(item(100,10401,1));}
        world
    }
    pub(super) fn cost130(&mut self)->Vec<u8> {match self.route {
        Route130::Free=>vec![],
        Route130::Ticket=>{let row=self.items.iter_mut().find(|row|row["id"]==101).unwrap();row["quantity"]=json!(1);
            frame(10512,json!({"item_list":[update(row.clone())]}))},
        Route130::Normal=>{self.items.retain(|row|row["id"]!=100);
            frame(10511,json!({"item_list":[{"storage":1,"id":100,"pos":100}]}))},
        Route130::Friendship=>{self.wallet["friend_point"]=json!(100);frame(10305,json!({"assets":[{"label":14,"val":100}]}))},
        Route130::Paid=>{self.wallet["gold"]=json!(9780);frame(10305,json!({"assets":[{"label":3,"val":9780}]}))},
    }}
}
fn no_cleanup(run:&Run,preview:bool) {
    assert_eq!(run.trace.commands.contains(&11075),preview);assert!(!run.trace.commands.contains(&11076));
    assert!(!run.trace.commands.contains(&23201));assert!(run.cleanup.is_empty()&&run.draw.is_empty());
}

#[tokio::test]
async fn recruit130_actual_free_ticket_friendship_and_paid_keep_original_route_after_cleanup() {
    let _reset=Reset130;
    for route in [Route130::Free,Route130::Ticket,Route130::Normal,Route130::Friendship,Route130::Paid] {
        let mut fixture=Fixture::configured130(route,Some(Policy130::default())).await;
        let run=fixture.run(World::route130(route),Fault::None).await;
        let report=run.result.as_ref().unwrap();assert!(report.settled,"{route:?}: {}",report.detail);
        assert_eq!(run.cleanup.len(),1);assert_eq!(run.cleanup[0].state,"complete");
        assert_eq!(run.draw.len(),1);assert_eq!(run.draw[0].state,"complete");
        let cleanup:Value=serde_json::from_str(&run.cleanup[0].before).unwrap();
        let draw:Value=serde_json::from_str(&run.draw[0].before).unwrap();
        assert_eq!(cleanup["run"],draw["run"]);assert_eq!(draw["request"],route.request());
        assert_eq!(cleanup["original_before"]["pendingIntent"]["consumption"],draw["proposal"]["consumption"]);
        assert_eq!(entries(&fixture.journal()),u32::from(route==Route130::Paid));
    }
}
#[tokio::test]
async fn recruit130_actual_read_only_preflight_leaves_original_db_bytes_and_entries_unchanged_before_preview() {
    let _reset=Reset130;let mut fixture=Fixture::configured130(Route130::Paid,Some(Policy130::default())).await;
    old_spend(&fixture.journal(),1,true);let original=fs::read(fixture.journal()).unwrap();
    PREFLIGHT_AUDIT.with(|slot|*slot.borrow_mut()=Some((fixture.journal(),original)));
    let run=fixture.run(World::route130(Route130::Paid),Fault::None).await;
    assert!(PREFLIGHT_AUDIT.with(|slot|slot.borrow().is_none()));assert_eq!(run.draw[0].state,"complete");
    assert_eq!(entries(&fixture.journal()),2);
    let db=Connection::open(fixture.journal()).unwrap();
    let rows:Vec<(u32,u32,String)>=db.prepare("SELECT reserved,spent,state FROM entries ORDER BY reserved").unwrap()
        .query_map([],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap()
        .collect::<std::result::Result<Vec<_>,_>>().unwrap();
    assert_eq!(rows,vec![(1,1,"confirmed".into()),(220,220,"confirmed".into())]);
}
#[tokio::test]
async fn recruit130_actual_exhausted_day_category_and_reserve_refuse_before_preview_without_new_rows() {
    let _reset=Reset130;
    for (policy,spent) in [(Policy130 {day:300,other:440,..Policy130::default()},100),
        (Policy130 {day:440,other:300,..Policy130::default()},100),
        (Policy130 {reserve:9900,..Policy130::default()},1)] {
        let mut fixture=Fixture::configured130(Route130::Paid,Some(policy)).await;old_spend(&fixture.journal(),spent,true);
        let original=fs::read(fixture.journal()).unwrap();let run=fixture.run(World::route130(Route130::Paid),Fault::None).await;
        no_cleanup(&run,false);assert_eq!(fs::read(fixture.journal()).unwrap(),original);assert_eq!(entries(&fixture.journal()),1);
    }
}
#[tokio::test]
async fn recruit130_actual_missing_and_explicit_role_zero_paid_policy_never_preview_or_delete() {
    let _reset=Reset130;
    for policy in [None,Some(Policy130 {role_zero:true,..Policy130::default()})] {
        let mut fixture=Fixture::configured130(Route130::Paid,policy).await;
        let run=fixture.run(World::route130(Route130::Paid),Fault::None).await;no_cleanup(&run,false);
    }
}
#[tokio::test]
async fn recruit130_actual_native_wallet_reserve_crossing_between_preview_and_delete_is_not_funded_by_rewards() {
    let _reset=Reset130;let mut fixture=Fixture::configured130(Route130::Paid,Some(Policy130 {reserve:100,..Policy130::default()})).await;
    DROP_WALLET.with(|flag|flag.set(true));let run=fixture.run(World::route130(Route130::Paid),Fault::None).await;
    no_cleanup(&run,true);
}
#[tokio::test]
async fn recruit130_actual_old_feature_spent_or_pending_between_preview_and_delete_blocks_delete() {
    let _reset=Reset130;
    for confirmed in [false,true] {
        let mut fixture=Fixture::configured130(Route130::Paid,Some(Policy130::default())).await;let path=fixture.journal();
        PREVIEW_HOOK.with(|slot|*slot.borrow_mut()=Some(Box::new(move||old_spend(&path,221,confirmed))));
        let run=fixture.run(World::route130(Route130::Paid),Fault::None).await;no_cleanup(&run,true);
        assert_eq!(entries(&fixture.journal()),1);
    }
}
#[tokio::test]
async fn recruit130_actual_foreign_planner_cursor_pool_window_and_session_intent_refuse_before_preview() {
    let _reset=Reset130;
    for kind in 1..=7 {
        let mut fixture=Fixture::configured130(Route130::Free,None).await;
        crate::recruit_domain::corrupt_cleanup_intent_for_test(kind);
        let run=fixture.run(World::route130(Route130::Free),Fault::None).await;no_cleanup(&run,false);
    }
}
#[tokio::test]
async fn recruit130_actual_source_role_time_cancel_drift_still_refuses_before_delete() {
    let _reset=Reset130;
    for fault in [Fault::SourceAfterPreview,Fault::ClockRegression,Fault::DayChanged,Fault::CancelPreview,
        Fault::ForeignReady,Fault::ProtectedAfterPreview,Fault::ForeignRecheckRole] {
        let mut fixture=Fixture::configured130(Route130::Paid,Some(Policy130::default())).await;
        let run=fixture.run(World::route130(Route130::Paid),fault).await;
        assert!(!run.trace.commands.contains(&11076), "unexpected cleanup after {fault:?}: {:?}", run.trace.commands);
        no_cleanup(&run,true);
    }
}
#[tokio::test]
async fn recruit130_actual_paid_attempted_partial_wire_remains_original_pending_across_restart() {
    let _reset=Reset130;let mut fixture=Fixture::configured130(Route130::Paid,Some(Policy130::default())).await;
    let run=fixture.run(World::route130(Route130::Paid),Fault::Partial).await;run.pending();let id=run.cleanup[0].id.clone();
    let mut restarted=fixture.restart().await;let retry=restarted.run(World::route130(Route130::Paid),Fault::None).await;
    assert_eq!(retry.cleanup[0].id,id);assert!(retry.cleanup[0].terminal.is_none());
    assert!(!retry.trace.commands.iter().any(|command|matches!(command,11075|11076|23201)));
    assert_eq!(entries(&restarted.journal()),0);
}
#[tokio::test]
async fn recruit130_actual_released_credit_rejects_a_new_foreign_planner_with_equal_native_route() {
    let _reset=Reset130;
    CREDIT_HOOK.with(|slot|*slot.borrow_mut()=Some(Box::new(|credit,admission,before|{
        use crate::recruit_domain::{RecruitPlanner,RecruitRules,RecruitBudget,RecruitResources,
            RecruitWallet,BoundedSingleRoster};
        let used=credit.clone().consume(admission,before).unwrap();
        let mut foreign=RecruitPlanner::new(RecruitRules::bundled().unwrap(),admission.options().clone(),
            RecruitBudget::manual(admission.options())).unwrap();
        let boundary=before.pools().boundary();let wallet=before.resources().wallet();
        let resources=RecruitResources {wallet:Some(RecruitWallet::from_actor_wallet(boundary,
            before.resources().friendship().unwrap(),wallet["gold"].as_u64().unwrap() as u32,
            wallet["red_gold"].as_u64().unwrap() as u32)),high_unlock:Some((boundary,true)),..RecruitResources::default()};
        let roster=BoundedSingleRoster::observed(boundary,before.protection().capacity,
            before.protection().owned.len() as u32,before.protection().buy_count).unwrap();
        let result=foreign.propose_released_single(0,Some(before.pools()),&resources,Some(boundary),&roster,&used);
        assert!(result.is_err(),"equal route/display cannot replace original private planner lineage");
    })));
    let mut fixture=Fixture::configured130(Route130::Free,None).await;
    let run=fixture.run(World::route130(Route130::Free),Fault::None).await;
    assert_eq!(run.cleanup[0].state,"complete");assert!(run.draw.is_empty());assert!(!run.trace.commands.contains(&23201));
}
#[tokio::test]
async fn recruit130_actual_common_scanner_rejects_two_consistent_draw_rows_claiming_one_cleanup_credit() {
    let _reset=Reset130;let mut fixture=Fixture::configured130(Route130::Free,None).await;
    let run=fixture.run(World::route130(Route130::Free),Fault::None).await;
    assert_eq!(run.draw[0].state,"complete");let db=Connection::open(fixture.journal()).unwrap();
    let mut before:Value=serde_json::from_str(&run.draw[0].before).unwrap();
    let attempt=uuid::Uuid::new_v4().simple().to_string();before["attempt"]=json!(attempt);
    let original:&Value=&before;let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let role=crate::legacy_giftcode::role_digest(7,"ns_300").unwrap();let now=chrono::Utc::now().timestamp();
    db.execute("INSERT INTO recruit_draw_attempts_v1 VALUES
        (?,?,?,?,?,?,'reserved',NULL,NULL,NULL,NULL,NULL,NULL,0,?,?)",rusqlite::params![attempt,identity,role,
            original["day"].as_i64().unwrap(),original["run"].as_str().unwrap(),serde_json::to_string(original).unwrap(),now,now]).unwrap();
    drop(db);
    let journal=Journal::for_role(&fixture.journal(),&identity,7,"ns_300").unwrap();
    assert!(matches!(journal.recruit_pending(),Err(crate::economic::Error::Storage)));
    assert_eq!(rows(&fixture.journal(),"recruit_draw_attempts_v1").len(),2);
}
#[tokio::test]
async fn recruit130_actual_free_ticket_and_friendship_unavailable_routes_never_delete() {
    let _reset=Reset130;
    for route in [Route130::Free,Route130::Ticket,Route130::Normal,Route130::Friendship] {
        let mut fixture=Fixture::configured130(route,None).await;let mut world=World::route130(route);
        match route {Route130::Free=>world.drawn=true,Route130::Ticket=>world.items.retain(|row|row["base_id"]!=10403),
            Route130::Normal=>world.items.retain(|row|row["base_id"]!=10401),Route130::Friendship=>world.wallet["friend_point"]=json!(50),
            Route130::Paid=>unreachable!()}
        let run=fixture.run(world,Fault::None).await;no_cleanup(&run,false);
        let mut fixture=Fixture::configured130(route,None).await;ROUTE_BLOCKED.with(|value|value.set(true));
        let run=fixture.run(World::route130(route),Fault::None).await;no_cleanup(&run,true);
        ROUTE_BLOCKED.with(|value|value.set(false));
    }
}
#[tokio::test]
async fn recruit130_actual_competing_old_gate_commit_during_reserve_sql_wait_is_rechecked_without_new_cleanup_row() {
    let _reset=Reset130;let mut fixture=Fixture::configured130(Route130::Paid,Some(Policy130::default())).await;
    old_spend(&fixture.journal(),1,true);
    let path=fixture.journal();let worker=Arc::new(Mutex::new(None));let retained=worker.clone();
    let began=Arc::new(Mutex::new(None));let recorded=began.clone();
    let _=SQL_HOOKS.with(|hooks|hooks.borrow_mut().insert(SqlPoint::Reserve,Box::new(move||{
        let (ready,receive)=std::sync::mpsc::channel();
        let handle=std::thread::spawn(move||{
            let mut db=Connection::open(&path).unwrap();db.busy_timeout(Duration::from_secs(5)).unwrap();
            let transaction=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
            let policy=Policy130 {day:10000,other:10000,..Policy130::default()};
            gate(&path,policy).recruit130_old_gate_reserve_fixture_in(&transaction,
                &uuid::Uuid::new_v4().simple().to_string(),221,10000,i64::from(NOW)).unwrap();
            ready.send(()).unwrap();std::thread::sleep(Duration::from_millis(300));transaction.commit().unwrap();
        });
        receive.recv_timeout(Duration::from_secs(5)).unwrap();*recorded.lock().unwrap()=Some(std::time::Instant::now());
        *retained.lock().unwrap()=Some(handle);
    })));
    let run=fixture.run(World::route130(Route130::Paid),Fault::None).await;
    worker.lock().unwrap().take().unwrap().join().unwrap();
    assert!(began.lock().unwrap().take().unwrap().elapsed()>=Duration::from_millis(250));
    no_cleanup(&run,true);assert_eq!(entries(&fixture.journal()),2);
}
