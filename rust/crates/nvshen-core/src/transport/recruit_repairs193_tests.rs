//! Actual queued TCP and SQLite post-COMMIT/accepted-input repair fixtures, UNRUN.
use super::*;
use std::{cell::RefCell,io::{Read as _,Write as _},sync::{Arc,atomic::{AtomicBool,Ordering}}};

struct Commit193 {family:&'static str,phase:&'static str,source:PathBuf,fired:Arc<AtomicBool>}
struct Skip193 {peer:std::net::TcpStream,command:u16,fired:Arc<AtomicBool>}
thread_local! {
    static COMMIT193:RefCell<Option<Commit193>>=const {RefCell::new(None)};
    static SKIP193:RefCell<Option<Skip193>>=const {RefCell::new(None)};
    static OBSERVE193:RefCell<Option<(PathBuf,Arc<AtomicBool>)>>=const {RefCell::new(None)};
}
struct Hooks193;
impl Drop for Hooks193 {
    fn drop(&mut self) {
        COMMIT193.with(|slot| {slot.borrow_mut().take();});
        SKIP193.with(|slot| {slot.borrow_mut().take();});
        OBSERVE193.with(|slot| {slot.borrow_mut().take();});
    }
}

pub(crate) fn before_observe193() {
    if let Some((path,fired))=OBSERVE193.with(|slot|slot.borrow_mut().take()) {
        assert!(!fired.swap(true,Ordering::SeqCst));
        let bytes=fs::read(&path).unwrap();
        let retained=path.with_extension("retained193.sqlite3");
        fs::rename(&path,&retained).unwrap();
        fs::write(&path,&bytes).unwrap();
        assert_eq!(fs::read(&retained).unwrap(),bytes);
        assert_eq!(fs::read(&path).unwrap(),bytes);
    }
}

pub(crate) fn after_commit193(path:&Path) {
    let selected=COMMIT193.with(|slot| {
        let mut slot=slot.borrow_mut();let hook=slot.as_ref()?;
        let table=if hook.family=="draw" {"recruit_draw_attempts_v1"}else{"recruit_cleanup_attempts_v1"};
        let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)",
            [table],|row|row.get(0)).unwrap();
        if !present {return None;}
        let count:u32=db.query_row(&format!("SELECT COUNT(*) FROM {table} WHERE state=? AND terminal_json IS NULL"),
            [hook.phase],|row|row.get(0)).unwrap();
        if count!=1 {return None;}
        slot.take()
    });
    if let Some(hook)=selected {
        assert!(!hook.fired.swap(true,Ordering::SeqCst));
        // This is after the real COMMIT, before its original final CURRENT check.
        equal_replace(&hook.source.join("task_params.json"));
    }
}

pub(crate) fn before_skip193(actor:&mut Actor) {
    let Some(mut hook)=SKIP193.with(|slot|slot.borrow_mut().take()) else {return;};
    assert!(!hook.fired.swap(true,Ordering::SeqCst));
    let value=match hook.command {
        10305=>json!({"assets":[{"label":14,"val":1000}]}),
        23202=>json!({"group_id":300,"free_times":1,"free_cd_end":0}),
        1199=>json!({"time":u32::try_from(actor.native_clock.as_ref().unwrap().server_time().unwrap()).unwrap()}),
        _=>unreachable!(),
    };
    let bytes=frame(hook.command,value);
    let began=std::time::Instant::now();let mut sent=0;
    while sent<bytes.len() {
        match hook.peer.write(&bytes[sent..]) {
            Ok(0)=>panic!("skip fixture peer closed"),Ok(count)=>sent+=count,
            Err(error) if error.kind()==std::io::ErrorKind::WouldBlock && began.elapsed()<Duration::from_secs(1)=>
                std::thread::sleep(Duration::from_millis(1)),
            Err(error)=>panic!("skip fixture write: {error}"),
        }
    }
    use std::os::windows::io::AsSocket;
    let mut native=std::net::TcpStream::from(actor.stream.as_socket().try_clone_to_owned().unwrap());
    let mut received=Vec::new();let mut scratch=[0u8;4096];
    while received.len()<bytes.len() {
        match native.read(&mut scratch) {
            Ok(0)=>panic!("skip fixture native socket closed"),Ok(count)=>received.extend_from_slice(&scratch[..count]),
            Err(error) if error.kind()==std::io::ErrorKind::WouldBlock && began.elapsed()<Duration::from_secs(1)=>
                std::thread::sleep(Duration::from_millis(1)),
            Err(error)=>panic!("skip fixture native read: {error}"),
        }
    }
    assert_eq!(received,bytes);
    let original_sequence=actor.sequence;
    actor.stonedun_reads.input_seen();
    actor.buffer.extend(received);
    let packet=crate::transport::take_buffered_packet(&mut actor.buffer,&actor.codec,&mut actor.sequence).unwrap().unwrap();
    assert!(matches!(packet.command,10305|23202|1199));
    actor.remember(packet).unwrap();
    assert_eq!(actor.sequence,original_sequence+1);
    assert_eq!(actor.recruit_reads.cursor,actor.sequence);
    assert!(actor.buffer.is_empty());
}

async fn committed193(family:&'static str) {
    for phase in ["reserved","handed"] {
        let _hooks=Hooks193;
        let mut fixture=fixture180(json!({"high_times":2,"normal_times":0,"friend_times":0}),Purpose::Manual).await;
        let fired=Arc::new(AtomicBool::new(false));
        COMMIT193.with(|slot| {assert!(slot.borrow().is_none());*slot.borrow_mut()=Some(Commit193 {
            family,phase,source:fixture.source.clone(),fired:fired.clone(),
        });});
        let mut world=World180::new(1,2,0);
        if family=="cleanup" {world.capacity=21;world.roster=(1..=21).collect();}
        let run=run180(&mut fixture,world,Fault180::None).await;
        assert!(fired.load(Ordering::SeqCst),"{family}/{phase} actual COMMIT was not reached");
        assert!(run.report.pending()&&run.report.must_stop());
        assert_eq!(run.report.confirmed_count(),0);
        assert!(!run.trace.iter().any(|request|matches!(request.command,11076|23201)));
        let table=if family=="draw" {"recruit_draw_attempts_v1"}else{"recruit_cleanup_attempts_v1"};
        let original_journal=fixture.journal();
        let rows=|| {
            let db=Connection::open_with_flags(&original_journal,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            db.query_row(&format!("SELECT id,state,before_json FROM {table} WHERE terminal_json IS NULL"),[],
                |row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?))).unwrap()
        };
        let original=rows();assert_eq!(original.1,phase);
        let evidence=run.report.evidence();assert_eq!(evidence["attemptObservationUncertain"],false);
        let states=evidence["nativeAttemptStates"].as_array().unwrap();
        assert!(states.iter().any(|row|row["attempt"]==original.0&&row["family"]==family
            &&row["state"]==phase&&row["pending"]==true&&row["wireMayHaveEntered"]==false));
        let journal_bytes=fs::read(&original_journal).unwrap();
        let mut restart=fixture.restart(Purpose::Manual).await;
        let (result,trace)=run180_result(&mut restart,World180::new(1,2,0),Fault180::None).await;
        assert_eq!(result.err(),Some(Error {cause:Cause::ScopeChanged,outcome:Outcome::NotSent}));
        assert!(trace.is_empty());
        assert_eq!(rows(),original);
        assert_eq!(fs::read(&original_journal).unwrap(),journal_bytes);
        restore_equal_replaced_source(&restart.source.join("task_params.json"));
        let mut restart=restart.restart(Purpose::Manual).await;
        let again=run180(&mut restart,World180::new(1,2,0),Fault180::None).await;
        assert!(again.report.pending());assert!(again.trace.is_empty());
        assert_eq!(rows(),original,"same original durable attempt must remain unchanged after restart");
        assert_eq!(fs::read(&original_journal).unwrap(),journal_bytes);
    }
}

#[tokio::test]
async fn recruit193_actual_draw_postcommit_reserved_and_handed_failure_retains_same_pending_attempt_on_restart() {
    committed193("draw").await;
}

#[tokio::test]
async fn recruit193_actual_cleanup_postcommit_reserved_and_handed_failure_retains_same_pending_attempt_on_restart() {
    committed193("cleanup").await;
}

#[tokio::test]
async fn recruit193_actual_accepted_wallet_quota_clock_push_invalidates_unavailable_before_skip() {
    for command in [10305,23202,1199] {
        let _hooks=Hooks193;
        let mut fixture=fixture180(json!({"high_times":1,"normal_times":1,"friend_times":0}),Purpose::Manual).await;
        let mut world=World180::new(0,2,0);world.high_unlocked=false;
        let peer=fixture.peer.take().unwrap().into_std().unwrap();let extra=peer.try_clone().unwrap();
        fixture.peer=Some(TcpStream::from_std(peer).unwrap());
        let fired=Arc::new(AtomicBool::new(false));
        SKIP193.with(|slot| {*slot.borrow_mut()=Some(Skip193 {peer:extra,command,fired:fired.clone()});});
        let run=run180(&mut fixture,world,Fault180::None).await;
        assert!(fired.load(Ordering::SeqCst));
        assert!(run.report.must_stop());assert_eq!(run.report.confirmed_count(),0);
        assert_eq!(run.report.evidence()["configuredCursor"],0);
        assert_eq!(run.report.evidence()["skippedUnavailable"],0);
        assert!(run.rows.is_empty());assert!(run.entries.is_empty());
        assert!(!run.trace.iter().any(|request|matches!(request.command,11075|11076|23201)));
    }
}

#[tokio::test]
async fn recruit193_actual_failed_physical_journal_observation_keeps_prefix_and_explicit_pending_uncertainty() {
    let _hooks=Hooks193;
    let mut fixture=fixture180(json!({"high_times":3,"normal_times":0,"friend_times":0}),Purpose::Manual).await;
    let journal=fixture.journal();let fired=Arc::new(AtomicBool::new(false));
    OBSERVE193.with(|slot| {*slot.borrow_mut()=Some((journal.clone(),fired.clone()));});
    let run=run180(&mut fixture,World180::new(1,2,0),Fault180::MissingSecondAck).await;
    assert!(fired.load(Ordering::SeqCst));
    assert!(run.report.pending()&&run.report.must_stop());
    assert_eq!(run.report.confirmed_count(),1);
    assert_eq!(run.report.evidence()["attemptObservationUncertain"],true);
    assert!(run.report.evidence()["nativeAttemptStates"].as_array().unwrap().iter()
        .any(|row|row["state"]=="observation_unavailable"&&row["pending"]==true));
    assert_eq!(run.trace.iter().filter(|request|request.command==23201).count(),2);
    let retained=journal.with_extension("retained193.sqlite3");
    assert_eq!(fs::read(&retained).unwrap(),fs::read(&journal).unwrap());
    let rows=draw_rows(&retained);assert_eq!(rows.len(),2);
    assert_eq!(rows.iter().filter(|row|row.state=="complete").count(),1);
    assert_eq!(rows.iter().filter(|row|row.terminal.is_none()).count(),1);
}
