//! Child of original111 tests. Real loopback, real owners, real SQLite waits.
use super::*;
use std::{cell::RefCell, io::Write, sync::{Arc,Mutex,mpsc}, thread::JoinHandle};

#[path="proposal127_tests.rs"]
pub(in crate::transport::recruit_native_read::action) mod proposal127;
#[path="protected127_tests.rs"]
mod protected127;
#[path="reverse127_tests.rs"]
pub(crate) mod reverse127;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum PlanKind {Query6,Control9,Collection15,Invocation60,WireSource,WireCancel,WireReady,
    PublishSource,PublishCancel,PublishReady,StaleRefresh,StaleRole,Stale60,Protected}

#[derive(Default)]
struct Record {
    prepared:u32,clock_queries:u32,world_queries:u32,main_queries:u32,cross_queries:u32,love_queries:u32,
    query_began:Option<Instant>,deadline:Option<Instant>,sql_start:Option<std::time::Instant>,
    sql_phase:Option<String>,sql_elapsed:Option<Duration>,sql_ok:Option<bool>,
    query_age:Option<Duration>,native_age:Option<Duration>,collection_expired:bool,invocation_expired:bool,
    before_sql:Vec<DrawRow>,after_sql:Vec<DrawRow>,before_entries:Vec<Ledger>,after_entries:Vec<Ledger>,
    stale_age:Option<Duration>,stale_before_queries:u32,protected_journal:Option<PathBuf>,
    actual_begin_calls:u32,commit_pending_seen:bool,exclusive_pending_seen:bool,
}
struct Plan {kind:PlanKind,record:Arc<Mutex<Record>>,peer:Option<std::net::TcpStream>,workers:Vec<JoinHandle<()>>,
    pending_sql:Option<(ActionOwner,String)>}
thread_local! {static PLAN:RefCell<Option<Plan>>=const {RefCell::new(None)};}
struct Installed {record:Arc<Mutex<Record>>}
impl Drop for Installed {
    fn drop(&mut self) {PLAN.with(|slot| {if let Some(plan)=slot.borrow_mut().take() {
        let failed=plan.workers.into_iter().map(|worker|worker.join().is_err())
            .fold(false,|failed,next|failed||next);
        if failed {
            if std::thread::panicking() {eprintln!("actual SQLite/peer worker also failed while unwinding");}
            else {panic!("actual SQLite/peer worker must terminate");}
        }
    }});}
}
fn install(fixture:&mut Fixture,kind:PlanKind)->Installed {
    let peer=fixture.peer.take().unwrap().into_std().unwrap();let extra=peer.try_clone().unwrap();
    fixture.peer=Some(TcpStream::from_std(peer).unwrap());let record=Arc::new(Mutex::new(Record::default()));
    PLAN.with(|slot| {assert!(slot.borrow().is_none());*slot.borrow_mut()=Some(Plan {kind,record:record.clone(),peer:Some(extra),workers:Vec::new(),pending_sql:None});});
    Installed {record}
}
fn kind()->Option<PlanKind> {PLAN.with(|slot|slot.borrow().as_ref().map(|plan|plan.kind))}
pub(super) fn peer_wait()->Duration {
    match kind() {
        Some(PlanKind::Collection15)=>Duration::from_secs(22),
        Some(PlanKind::Stale60|PlanKind::Invocation60)=>Duration::from_secs(65),
        _ if super::configured180_tests::deadline_peer_wait253()=>Duration::from_secs(65),
        _=>PEER_WAIT,
    }
}

pub(in crate::transport::recruit_native_read::action) fn prepared(owner:&ActionOwner) {
    let Some(plan_kind)=kind() else{return;};
    PLAN.with(|slot| {let mut slot=slot.borrow_mut();let plan=slot.as_mut().unwrap();let mut record=plan.record.lock().unwrap();
        record.prepared+=1;assert_eq!(record.prepared,1);record.deadline=Some(owner.0.admission.deadline().unwrap());
        assert!(owner.0.before.check_collection_age(Instant::now()).is_ok());
        if plan_kind==PlanKind::Protected {
            assert!(owner.0.admission.source_folder().is_none());assert!(owner.0.legacy.is_none());
            let evidence=owner.source_evidence();
            assert_eq!(owner.journal_path().parent(),Path::new(evidence["selection"]["settingsPath"].as_str().unwrap()).parent());
            record.protected_journal=Some(owner.journal_path().into());
        }
    });
    match plan_kind {
        PlanKind::Control9=>wait_until(owner.0.before.0.clock.original_sampled_at().into_std(),Duration::from_millis(6250)),
        PlanKind::Collection15=>{
            let oldest=owner.0.before.0.passes.iter().map(|pass|pass.ended).min().unwrap();
            let entry_age=super::super::super::MAX_WINDOW+Duration::from_millis(350)-Duration::from_millis(8600);
            if let Some(wait)=(oldest+entry_age).checked_duration_since(Instant::now()) {std::thread::sleep(wait);}
        },
        PlanKind::Invocation60=>{
            let due=owner.0.admission.deadline().unwrap()-Duration::from_secs(8);
            if let Some(wait)=due.checked_duration_since(Instant::now()) {std::thread::sleep(wait);}
        },
        _=>{}
    }
    assert!(owner.0.before.check_collection_age(Instant::now()).is_ok(),"both original passes must still be valid before query entry");
    assert!(owner.0.before.0.clock.original_sampled_at().elapsed()<Duration::from_secs(9),"the original control sample must still be valid before query entry");
    assert!(Instant::now()<owner.0.admission.deadline().unwrap());
}
pub(in crate::transport::recruit_native_read::action) fn before_acquisition(admission:&ReadAdmission) {
    if kind()!=Some(PlanKind::Invocation60) {return;}
    let deadline=admission.deadline().unwrap();
    let begin=deadline-Duration::from_secs(30);
    if let Some(wait)=begin.checked_duration_since(Instant::now()) {std::thread::sleep(wait);}
    assert!(Instant::now()<deadline);
}

pub(in crate::transport::recruit_native_read::action) fn entered_query(owner:&ActionOwner,began:Instant) {
    PLAN.with(|slot| {if let Some(plan)=slot.borrow().as_ref() {
        assert_eq!(owner.0.wire.load(Ordering::SeqCst),1);let mut record=plan.record.lock().unwrap();
        assert!(record.query_began.replace(began).is_none());
        assert!(owner.0.before.check_collection_age(Instant::now()).is_ok());
    }});
}

fn wait_until(start:std::time::Instant,age:Duration) {
    if let Some(remaining)=age.checked_sub(start.elapsed()) {std::thread::sleep(remaining);}
}
fn write_native(mut peer:std::net::TcpStream,bytes:Vec<u8>) {
    let started=std::time::Instant::now();let mut sent=0;
    while sent<bytes.len() {
        match peer.write(&bytes[sent..]) {
            Ok(0)=>panic!("actual peer closed before ready native frame"),Ok(count)=>sent+=count,
            Err(error) if error.kind()==std::io::ErrorKind::WouldBlock && started.elapsed()<Duration::from_secs(1)=>
                std::thread::sleep(Duration::from_millis(1)),
            Err(error)=>panic!("actual ready native frame write failed: {error}"),
        }
    }
}

pub(crate) fn before_sql(owner:&ActionOwner,path:&Path,phase:&str) {
    let Some(plan_kind)=kind() else{return;};
    let wire=phase=="wire_entered" && matches!(plan_kind,PlanKind::Query6|PlanKind::Control9|PlanKind::Collection15|PlanKind::Invocation60
        |PlanKind::WireSource|PlanKind::WireCancel|PlanKind::WireReady);
    let publication=phase=="complete" && matches!(plan_kind,PlanKind::PublishSource|PlanKind::PublishCancel|PlanKind::PublishReady);
    if wire||publication {assert_eq!(path,owner.journal_path());PLAN.with(|slot| {
        let mut slot=slot.borrow_mut();let plan=slot.as_mut().unwrap();assert!(plan.pending_sql.is_none());
        plan.pending_sql=Some((owner.clone(),phase.into()));
    });}
}
pub(crate) fn before_transaction(path:&Path,exclusive:bool) {
    let pending=PLAN.with(|slot|slot.borrow_mut().as_mut().and_then(|plan|plan.pending_sql.take()));
    if let Some((owner,phase))=pending {
        assert_eq!(exclusive,phase=="complete");start_sql_wait(&owner,path,&phase);
    }
}
fn observe_pending_lock(path:&Path) {
    let probe=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    probe.busy_timeout(Duration::ZERO).unwrap();let began=std::time::Instant::now();
    loop {
        match probe.query_row("SELECT COUNT(*) FROM recruit_draw_attempts_v1",[],|row|row.get::<_,u32>(0)) {
            Err(rusqlite::Error::SqliteFailure(error,_)) if matches!(error.code,
                rusqlite::ErrorCode::DatabaseBusy|rusqlite::ErrorCode::DatabaseLocked)=>return,
            Ok(_)=>{},Err(error)=>panic!("read probe failed outside actual pending lock: {error}"),
        }
        assert!(began.elapsed()<Duration::from_secs(2),"actual action never reached its exclusive/COMMIT lock wait");
        std::thread::sleep(Duration::from_millis(1));
    }
}
fn start_sql_wait(owner:&ActionOwner,path:&Path,phase:&str) {
    let Some(plan_kind)=kind() else{return;};
    let wire=phase=="wire_entered" && matches!(plan_kind,PlanKind::Query6|PlanKind::Control9|PlanKind::Collection15|PlanKind::Invocation60
        |PlanKind::WireSource|PlanKind::WireCancel|PlanKind::WireReady);
    let publication=phase=="complete" && matches!(plan_kind,PlanKind::PublishSource|PlanKind::PublishCancel|PlanKind::PublishReady);
    if !wire&&!publication {return;}
    assert_eq!(path,owner.journal_path());
    let (writer_for,reader_for)=match plan_kind {
        PlanKind::Query6=>(Some(Duration::from_millis(3000)),Duration::from_millis(6100)),
        PlanKind::Control9=>(Some(Duration::from_millis(3000)),Duration::ZERO),
        PlanKind::Collection15=>(Some(Duration::from_millis(4300)),Duration::from_millis(8600)),
        PlanKind::Invocation60=>(Some(Duration::from_millis(4600)),Duration::from_millis(9200)),
        PlanKind::WireSource|PlanKind::WireCancel|PlanKind::WireReady=>(Some(Duration::from_millis(240)),Duration::ZERO),
        _=>(None,Duration::from_millis(240)),
    };
    let path=path.to_owned();let cancel=owner.0.before.0.cancel.clone();
    let source=owner.0.admission.source_folder().map(Path::to_owned);
    let (ready_tx,ready_rx)=mpsc::channel();
    PLAN.with(|slot| {let mut slot=slot.borrow_mut();let plan=slot.as_mut().unwrap();
        {let mut record=plan.record.lock().unwrap();assert!(record.sql_phase.is_none());record.actual_begin_calls+=1;
            record.sql_phase=Some(phase.into());record.before_sql=draw_rows(&path);record.before_entries=ledger(&path);
            if wire {assert_eq!(record.before_sql[0].state,"handed");}
            else {assert_eq!(record.before_sql[0].state,"known");assert!(record.before_sql[0].known.is_some());}
        }
        let mut peer=if matches!(plan_kind,PlanKind::PublishReady|PlanKind::WireReady) {Some(plan.peer.take().unwrap())}else{None};
        let observed=plan.record.clone();
        let worker=std::thread::spawn(move || {
            let start=std::time::Instant::now();
            let mode:String=Connection::open(&path).unwrap().query_row("PRAGMA journal_mode",[],|row|row.get(0)).unwrap();
            assert_eq!(mode.to_ascii_lowercase(),"delete","this fixture must really conflict with COMMIT");
            let mut writer=writer_for.map(|_|Connection::open(&path).unwrap());
            let writer=writer.as_mut().map(|db|db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap());
            let mut reader=(!reader_for.is_zero()).then(||Connection::open(&path).unwrap());
            let reader=reader.as_mut().map(|db| {
                let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Deferred).unwrap();
                tx.query_row("SELECT COUNT(*) FROM recruit_draw_attempts_v1",[],|row|row.get::<_,u32>(0)).unwrap();tx
            });
            ready_tx.send(()).unwrap();
            if matches!(plan_kind,PlanKind::WireSource|PlanKind::WireCancel|PlanKind::WireReady) {
                wait_until(start,Duration::from_millis(100));
                match plan_kind {
                    PlanKind::WireSource=>equal_replace(&source.as_ref().unwrap().join("task_params.json")),
                    PlanKind::WireCancel=>cancel.cancel(),
                    PlanKind::WireReady=>write_native(peer.take().unwrap(),frame(16607,json!({"type":0}))),
                    _=>unreachable!(),
                }
            }
            if let Some(duration)=writer_for {wait_until(start,duration);writer.unwrap().rollback().unwrap();}
            if publication||!reader_for.is_zero() {
                observe_pending_lock(&path);let mut record=observed.lock().unwrap();
                if publication {record.exclusive_pending_seen=true;}else{record.commit_pending_seen=true;}
            }
            if publication {
                wait_until(start,Duration::from_millis(100));
                match plan_kind {
                    PlanKind::PublishSource=>equal_replace(&source.as_ref().unwrap().join("task_params.json")),
                    PlanKind::PublishCancel=>cancel.cancel(),
                    PlanKind::PublishReady=>write_native(peer.take().unwrap(),frame(16607,json!({"type":0}))),
                    _=>unreachable!(),
                }
            }
            if let Some(reader)=reader {wait_until(start,reader_for);reader.commit().unwrap();}
        });
        plan.workers.push(worker);ready_rx.recv().unwrap();
        plan.record.lock().unwrap().sql_start=Some(std::time::Instant::now());
    });
}

pub(crate) fn after_sql(owner:&ActionOwner,path:&Path,phase:&str,ok:bool) {
    PLAN.with(|slot| {if let Some(plan)=slot.borrow().as_ref() {
        let mut record=plan.record.lock().unwrap();if record.sql_phase.as_deref()!=Some(phase) {return;}
        record.sql_elapsed=Some(record.sql_start.unwrap().elapsed());record.sql_ok=Some(ok);
        record.after_sql=draw_rows(path);record.after_entries=ledger(path);
        record.query_age=record.query_began.map(|began|began.elapsed());
        record.native_age=Some(owner.0.before.0.clock.original_sampled_at().elapsed());
        record.collection_expired=owner.0.before.check_collection_age(Instant::now()).is_err();
        record.invocation_expired=Instant::now()>=record.deadline.unwrap();
    }});
}

fn ordered(command:u16)->Value {
    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv[&command.to_string()].iter().find(|field|field.name=="formations").unwrap().fields;
    json!((1..=2).map(|id| {let mut row=defaults(fields);row["order"]=json!(id);row["formation_type"]=json!(1);
        row["pos_info"]=json!([{"pos":6,"id":id}]);row["hallows_id"]=json!(0);
        if command==25605 {row["is_hidden"]=json!(1);}row}).collect::<Vec<_>>())
}
pub(super) async fn before_response(request:&Request111,world:&mut NativeWorld) {
    if kind()!=Some(PlanKind::Invocation60)||world.after {return;}
    world.wallet["lev"]=json!(120);
    let delay=PLAN.with(|slot| {let slot=slot.borrow();let plan=slot.as_ref().unwrap();let mut record=plan.record.lock().unwrap();
        match request.command {
            1199=>{record.clock_queries+=1;if record.clock_queries==5 {0}else{500}},
            10905=>{record.world_queries+=1;500},
            23200=>500,
            11213=>{record.main_queries+=1;if record.main_queries==1 {500}else{0}},
            25605=>{record.cross_queries+=1;if record.cross_queries==1 {500}else{0}},
            10353=>{record.love_queries+=1;if record.love_queries==1 {500}else{0}},
            _=>0,
        }
    });
    if delay>0 {tokio::time::sleep(Duration::from_millis(delay)).await;}
}
pub(super) fn extra_response(request:&Request111,world:&NativeWorld,started:Instant)->Option<Vec<u8>> {
    if kind()!=Some(PlanKind::Invocation60)||(world.after&&request.command!=10300) {return None;}
    let values=decoded(request);
    match request.command {
        10300=>{let mut bytes=frame(10301,json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":120}));
            bytes.extend(frame(10302,world.wallet.clone()));Some(bytes)},
        10905=>Some(frame(10905,json!({"world_lev":120}))),
        24920=>Some(frame(24920,json!({"type":values["type"],"formations":ordered(24920)}))),
        25605=>{assert_eq!(values,json!({"type":2}));Some(frame(25605,json!({"type":2,"formations":ordered(25605)})))},
        27726=>Some(frame(27726,json!({"formations":ordered(27726)}))),
        1199=>Some(frame(1199,json!({"time":NOW+started.elapsed().as_secs() as u32}))),
        _=>None,
    }
}

pub(in crate::transport::recruit_native_read::action) fn before_postreads(owner:&ActionOwner) {
    if kind()==Some(PlanKind::Stale60) {
        let end=owner.0.admission.deadline().unwrap();
        if let Some(wait)=end.checked_duration_since(Instant::now()) {std::thread::sleep(wait+Duration::from_millis(20));}
    } else if !matches!(kind(),Some(PlanKind::StaleRefresh|PlanKind::StaleRole)) {return;}
    let sampled=owner.0.before.0.clock.original_sampled_at();
    if let Some(left)=Duration::from_millis(10050).checked_sub(sampled.elapsed()) {std::thread::sleep(left);}
    PLAN.with(|slot| {let mut slot=slot.borrow_mut();let plan=slot.as_mut().unwrap();
        {let mut record=plan.record.lock().unwrap();record.stale_age=Some(sampled.elapsed());record.stale_before_queries+=1;}
        if plan.kind==PlanKind::StaleRole {write_native(plan.peer.take().unwrap(),frame(10301,
            json!({"rid":8,"srv_id":"ns_300","name":"Fixture","lev":80})));}
    });
}

async fn wire_case(kind:PlanKind)->(Installed,Run,Fixture) {
    let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;let installed=install(&mut fixture,kind);
    let run=fixture.run(Route::Paid,Fault::None,None).await;run.pending();
    assert!(run.trace.draws().is_empty(),"late23201 bytes must not leave the actual socket");
    assert_eq!(run.rows.len(),1);assert_eq!(run.rows[0].state,"wire_entered");assert!(run.rows[0].ack.is_none());
    assert!(run.rows[0].terminal.is_none());assert_eq!(run.entries.len(),1);assert_eq!(run.entries[0].state,"pending");
    {let record=installed.record.lock().unwrap();assert_eq!(record.sql_ok,Some(true));
        assert_eq!(record.before_sql[0].id,run.rows[0].id);assert_eq!(record.after_sql[0],run.rows[0]);
        assert_eq!(record.after_entries,run.entries);assert_eq!(record.prepared,1);assert_eq!(record.actual_begin_calls,1);
        if matches!(kind,PlanKind::Query6|PlanKind::Collection15|PlanKind::Invocation60) {assert!(record.commit_pending_seen);}}
    (installed,run,fixture)
}

#[tokio::test]
async fn recruit127_actual_entered_sql_begin_and_commit_waits_cross_original_query6_without_late_wire() {
    let (installed,_,_)=wire_case(PlanKind::Query6).await;let record=installed.record.lock().unwrap();
    assert!(record.sql_elapsed.unwrap()>=Duration::from_secs(6));assert!(record.query_age.unwrap()>=Duration::from_secs(6));
    assert!(record.native_age.unwrap()<Duration::from_secs(9));assert!(!record.collection_expired);assert!(!record.invocation_expired);
}
#[tokio::test]
async fn recruit127_actual_entered_sql_wait_crosses_original_control9_with_query_still_under6() {
    let (installed,_,_)=wire_case(PlanKind::Control9).await;let record=installed.record.lock().unwrap();
    assert!(record.sql_elapsed.unwrap()>=Duration::from_millis(2900));assert!(record.query_age.unwrap()<Duration::from_secs(6));
    assert!(record.native_age.unwrap()>=Duration::from_secs(9));assert!(!record.collection_expired);assert!(!record.invocation_expired);
}
#[tokio::test]
async fn recruit127_actual_entered_sql_wait_crosses_same_original_collection15_without_renewal() {
    let (installed,_,_)=wire_case(PlanKind::Collection15).await;let record=installed.record.lock().unwrap();
    assert!(record.sql_elapsed.unwrap()>=Duration::from_secs(8));assert!(record.collection_expired);assert!(!record.invocation_expired);
}
#[tokio::test]
async fn recruit127_actual_slow_original_acquisition_and_entered_sql_wait_cross_original_invocation60() {
    let (installed,_,_)=wire_case(PlanKind::Invocation60).await;let record=installed.record.lock().unwrap();
    assert!(record.sql_elapsed.unwrap()>=Duration::from_secs(9));assert!(record.invocation_expired);
    assert_eq!(record.clock_queries,6);assert_eq!(record.cross_queries,2);
}
#[tokio::test]
async fn recruit127_actual_entered_sql_wait_refuses_equal_byte_source_edit_before_any_draw_bytes() {
    let (installed,_,fixture)=wire_case(PlanKind::WireSource).await;
    assert!(fixture.source.join("task_params.recruit111-original").exists());
    assert!(installed.record.lock().unwrap().query_age.unwrap()<Duration::from_secs(6));
}
#[tokio::test]
async fn recruit127_actual_entered_sql_wait_refuses_cancellation_before_any_draw_bytes() {
    let (installed,_,_)=wire_case(PlanKind::WireCancel).await;
    assert!(installed.record.lock().unwrap().query_age.unwrap()<Duration::from_secs(6));
}
#[tokio::test]
async fn recruit127_actual_entered_sql_wait_refuses_relevant_ready_input_before_any_draw_bytes() {
    let (installed,_,_)=wire_case(PlanKind::WireReady).await;
    assert!(installed.record.lock().unwrap().query_age.unwrap()<Duration::from_secs(6));
}

async fn publication_case(kind:PlanKind) {
    let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;let installed=install(&mut fixture,kind);
    let run=fixture.run(Route::Paid,Fault::None,None).await;run.pending();assert_eq!(run.trace.draws().len(),1);
    assert_eq!(run.rows[0].state,"known");assert!(run.rows[0].known.is_some());assert!(run.rows[0].terminal.is_none());
    assert_eq!((run.entries[0].spent,run.entries[0].income,run.entries[0].state.as_str()),(Some(220),0,"confirmed"));
    {let record=installed.record.lock().unwrap();assert_eq!(record.sql_ok,Some(false));
        assert!(record.sql_elapsed.unwrap()>=Duration::from_millis(150));
        assert_eq!(record.actual_begin_calls,1);assert!(record.exclusive_pending_seen);
        assert_eq!(record.before_sql,run.rows);assert_eq!(record.after_sql,run.rows);
        assert_eq!(record.before_entries,run.entries);assert_eq!(record.after_entries,run.entries);}
    drop(installed);
    let journal=fixture.journal();let original_journal=fs::read(&journal).unwrap();
    if kind==PlanKind::PublishSource {
        let snapshot=fixture.settings.snapshot().unwrap();
        let protected_before=fs::read(fixture.root.path().join("settings.protected")).unwrap();
        assert!(fixture.settings.save_task(snapshot.revision.as_deref(),"recruit",Route::Paid.options()).is_err(),"a GUI save cannot adopt an equal-byte replaced original source");
        assert_eq!(fs::read(fixture.root.path().join("settings.protected")).unwrap(),protected_before);
        assert!(fixture.source.join("task_params.recruit111-original").exists());
        assert_eq!(draw_rows(&fixture.journal()),run.rows);assert_eq!(ledger(&fixture.journal()),run.entries);
    }
    let mut next=fixture.restart(Purpose::Manual).await;
    if kind==PlanKind::PublishSource {
        let refused=next.run(Route::Paid,Fault::None,None).await;
        assert_eq!(refused.result.err(),Some(Error {cause:Cause::ScopeChanged,outcome:Outcome::NotSent}));
        assert!(refused.trace.requests.is_empty());assert_eq!(refused.rows,run.rows);assert_eq!(refused.entries,run.entries);
        assert_eq!(fs::read(&journal).unwrap(),original_journal);
        restore_equal_replaced_source(&next.source.join("task_params.json"));
        next=next.restart(Purpose::Manual).await;
    }
    let second=next.run(Route::Paid,Fault::None,None).await;
    assert!(second.trace.requests.is_empty());assert_eq!(second.rows,run.rows);assert_eq!(second.entries,run.entries);
    let report=second.result.as_ref().unwrap();assert!(report.pending);assert!(report.before_wire);assert!(!report.settled);
    if kind==PlanKind::PublishSource {
        assert_eq!(fs::read(&journal).unwrap(),original_journal);
    }
}
#[tokio::test]
async fn recruit127_actual_final_exclusive_reader_wait_refuses_equal_byte_source_replacement_and_keeps_known_debit() {
    publication_case(PlanKind::PublishSource).await;
}
#[tokio::test]
async fn recruit127_actual_final_exclusive_reader_wait_refuses_original_cancellation_and_keeps_known_debit() {
    publication_case(PlanKind::PublishCancel).await;
}
#[tokio::test]
async fn recruit127_actual_final_exclusive_reader_wait_drains_relevant_ready_native_frame_and_keeps_known_debit() {
    publication_case(PlanKind::PublishReady).await;
}
#[tokio::test]
async fn recruit127_actual_postdraw_stale_result_clock_can_refresh1199_inside_same_original_call() {
    let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;let installed=install(&mut fixture,PlanKind::StaleRefresh);
    let run=fixture.run(Route::Paid,Fault::None,None).await;assert_complete(&run,Route::Paid,0);
    let record=installed.record.lock().unwrap();assert_eq!(record.stale_before_queries,1);
    assert!(record.stale_age.unwrap()>=Duration::from_secs(10));assert_eq!(run.trace.draws().len(),1);
}
#[tokio::test]
async fn recruit127_actual_stale_result_refresh_cannot_ignore_ready_foreign_role_or_issue_another_draw() {
    let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;let installed=install(&mut fixture,PlanKind::StaleRole);
    let run=fixture.run(Route::Paid,Fault::None,None).await;run.pending();assert_eq!(run.trace.draws().len(),1);
    let commands=run.trace.commands();let draw=commands.iter().position(|command|*command==23201).unwrap();
    assert!(commands[draw+1..].is_empty());assert!(run.rows[0].ack.is_some());assert!(run.rows[0].known.is_none());
    assert!(installed.record.lock().unwrap().stale_age.unwrap()>=Duration::from_secs(10));
}
#[tokio::test]
async fn recruit127_actual_stale_result1199_cannot_renew_expired_original60s_invocation() {
    let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;let installed=install(&mut fixture,PlanKind::Stale60);
    let run=fixture.run(Route::Paid,Fault::None,None).await;run.pending();assert_eq!(run.trace.draws().len(),1);
    let commands=run.trace.commands();let draw=commands.iter().position(|command|*command==23201).unwrap();
    assert!(commands[draw+1..].is_empty());assert!(run.rows[0].ack.is_some());assert!(run.rows[0].known.is_none());
    let record=installed.record.lock().unwrap();assert!(Instant::now()>=record.deadline.unwrap());
    assert_eq!(record.stale_before_queries,1);
}
