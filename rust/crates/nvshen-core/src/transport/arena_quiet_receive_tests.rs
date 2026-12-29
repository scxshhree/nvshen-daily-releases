//! Actual saved Store/service/Actor/TCP/SQL definitions. UNCOMPILED / UNRUN.
//! Existing SparseProgressClockWait remains 19/23/50 seconds and watchdog95.
use super::*;
use crate::transport::arena235::{capture_quiet90,set_quiet_hook90,QuietTrace90};
use std::sync::atomic::{AtomicBool,Ordering};

fn peer_clone(fixture:&Fixture)->std::net::TcpStream{
    use std::os::windows::io::AsSocket;
    std::net::TcpStream::from(fixture.peer.as_ref().unwrap().as_socket().try_clone_to_owned().unwrap())
}
fn write_native(peer:&mut std::net::TcpStream,bytes:&[u8]){
    use std::io::Write;
    peer.write_all(bytes).unwrap();
}
fn full_quiet(trace:&QuietTrace90){
    for query in &trace.closed{
        let original=trace.packets.iter().find(|packet|packet.began==query.began&&packet.sequence==query.last.0).unwrap();
        assert_eq!(original.at,query.last.1,"Completion must retain the exact native receive Instant");
        assert_eq!(original.query,query.command);
        if !query.fast{assert!(query.closed.duration_since(query.last.1)>=Duration::from_millis(250));}
        assert!(query.closed.duration_since(query.began)<Duration::from_secs(6));
        assert!(!trace.packets.iter().any(|packet|packet.began==query.began&&packet.at<=query.closed&&packet.sequence>query.last.0));
    }
}
fn no_attempts(run:&Run90){
    let path=run.source.join("diamond_spending.sqlite3");
    if path.exists(){assert!(records90(&path).is_empty());}
}
#[tokio::test]
async fn arena_quiet_original_sparse19_clock23_and_result50_keep_true_receive_origin_and_original_full_quiet(){
    let(_capture,trace)=capture_quiet90();
    let run=execute90(fixture90(options90(1),NOW).await,ArenaWorld235::new(1),Mode90::SparseProgressClockWait).await;
    assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);
    assert_eq!(run.trace.clock_waits,1);assert_eq!(run.trace.draws.len(),1);
    let elapsed=run.trace.results[0].duration_since(run.trace.accepted[0]);
    assert!(elapsed>=Duration::from_secs(50));assert!(elapsed<Duration::from_secs(90));
    assert_eq!(records90(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");
    let trace=trace.lock().unwrap();full_quiet(&trace);
    assert!(trace.packets.iter().any(|packet|packet.query==1199&&packet.command==20002));
    assert!(trace.closed.iter().any(|query|query.command==1199&&query.last.1.duration_since(query.began)>Duration::from_secs(5)));
}
#[tokio::test]
async fn arena_quiet_real_late_complete_packet_resets_full250ms_before_next_request(){
    let fixture=fixture90(options90(1),NOW).await;let mut peer=peer_clone(&fixture);
    let(_capture,trace)=capture_quiet90();
    set_quiet_hook90("received",1199,Box::new(move|_,_|{
        write_native(&mut peer,&frame(10924,json!({"act_list":[]})));
    }));
    let run=execute90(fixture,ArenaWorld235::new(1),Mode90::Quick).await;
    assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);
    let trace=trace.lock().unwrap();full_quiet(&trace);
    let late=trace.packets.iter().find(|packet|packet.query==1199&&packet.command==10924).unwrap();
    let closed=trace.closed.iter().find(|query|query.began==late.began).unwrap();
    assert_eq!(closed.last,(late.sequence,late.at));
    assert!(closed.closed.duration_since(late.at)>=Duration::from_millis(250));
}
#[tokio::test]
async fn arena_quiet_final_drain_partial_native_frame_refuses_without_clearing_or_sending_challenge(){
    let fixture=fixture90(options90(1),NOW).await;let source=fs::read(fixture.source.join("task_params.json")).unwrap();let mut peer=peer_clone(&fixture);
    let(_capture,trace)=capture_quiet90();
    let injected=Arc::new(AtomicBool::new(false));let marked=injected.clone();
    set_quiet_hook90("received",1199,Box::new(move|_,_|{
        let packet=frame(10905,json!({"world_lev":70}));write_native(&mut peer,&packet[..3]);
        marked.store(true,Ordering::SeqCst);
    }));
    let run=execute90(fixture,ArenaWorld235::new(1),Mode90::Quick).await;
    assert_ne!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);
    assert!(run.trace.draws.is_empty());assert!(!run.trace.commands.contains(&20203));
    assert!(injected.load(Ordering::SeqCst));
    let trace=trace.lock().unwrap();assert!(trace.closed.is_empty());assert!(trace.packets.iter().any(|packet|packet.command==1199));
    no_attempts(&run);
    assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),source);
}
#[tokio::test]
async fn arena_quiet_late_native_packet_during_final_checks_cannot_complete_using_previous_old_quiet(){
    let fixture=fixture90(options90(1),NOW).await;let mut peer=peer_clone(&fixture);
    let(_capture,trace)=capture_quiet90();
    let injected=Arc::new(AtomicBool::new(false));let marked=injected.clone();
    set_quiet_hook90("candidate",1199,Box::new(move|began,_|{
        std::thread::sleep((began+Duration::from_millis(5850)).saturating_duration_since(Instant::now()));
        write_native(&mut peer,&frame(10905,json!({"world_lev":70})));
        marked.store(true,Ordering::SeqCst);
    }));
    let run=execute90(fixture,ArenaWorld235::new(1),Mode90::Quick).await;
    assert_ne!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);
    assert!(run.trace.draws.is_empty());assert!(!run.trace.commands.contains(&20203));
    assert!(injected.load(Ordering::SeqCst));
    let trace=trace.lock().unwrap();assert!(trace.closed.is_empty());assert!(trace.packets.iter().any(|packet|packet.command==1199));
    // A not-yet-visible reactor edge may be refused by the original native peek.
    // If the real drain consumed it, its exact receive anchor has <250ms left.
    if let Some(late)=trace.packets.iter().find(|packet|packet.command==10905){
        assert!(late.at.duration_since(late.began)>=Duration::from_millis(5850));
    }
    no_attempts(&run);
}
#[tokio::test]
async fn arena_quiet_exact_original_query6_boundary_refuses_even_with_complete_reply_and_old250ms_quiet(){
    let fixture=fixture90(options90(1),NOW).await;
    let(_capture,trace)=capture_quiet90();
    let reached=Arc::new(AtomicBool::new(false));let marked=reached.clone();
    set_quiet_hook90("candidate",1199,Box::new(move|began,_|{
        std::thread::sleep((began+Duration::from_secs(6)).saturating_duration_since(Instant::now()));
        assert!(Instant::now()>=began+Duration::from_secs(6));
        marked.store(true,Ordering::SeqCst);
    }));
    let run=execute90(fixture,ArenaWorld235::new(1),Mode90::Quick).await;
    assert_ne!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);
    assert!(run.trace.draws.is_empty());assert!(!run.trace.commands.contains(&20203));
    assert!(reached.load(Ordering::SeqCst));
    let trace=trace.lock().unwrap();assert!(trace.closed.is_empty());
    assert!(trace.packets.iter().any(|packet|packet.command==1199));
    no_attempts(&run);
}

#[tokio::test]
async fn arena_quiet_original_late10905_world_level_change_refuses_before_mutation_confirmation_or_replay(){
    let fixture=fixture90(options90(1),NOW).await;let source=fs::read(fixture.source.join("task_params.json")).unwrap();
    let protected=fs::read(fixture.root.path().join("settings.protected")).unwrap();let mut peer=peer_clone(&fixture);
    let(_capture,trace)=capture_quiet90();
    set_quiet_hook90("received",1199,Box::new(move|_,_|{
        // Preserve the exact original r1 packet and real loopback injection.
        write_native(&mut peer,&frame(10905,json!({"world_lev":70})));
    }));
    let run=execute90(fixture,ArenaWorld235::new(1),Mode90::Quick).await;
    let batch=run.batch.as_ref().unwrap();assert_eq!(batch.results[0].kind,Kind::Pending);assert_eq!(batch.results[0].done,0);
    assert_eq!(batch.remaining,vec!["arena"]);
    assert!(run.trace.draws.is_empty());assert!(run.trace.accepted.is_empty());assert!(run.trace.results.is_empty());assert!(run.trace.prefixes.is_empty());
    assert!(!run.trace.commands.iter().any(|command|[20203,20206,20207,20209,20001,20019,20028,20005,10958].contains(command)));
    no_attempts(&run);
    let trace=trace.lock().unwrap();full_quiet(&trace);
    let changed=trace.packets.iter().find(|packet|packet.query==1199&&packet.command==10905).unwrap();
    let closed=trace.closed.iter().find(|query|query.began==changed.began).unwrap();
    assert_eq!(closed.last,(changed.sequence,changed.at));
    assert!(closed.closed.duration_since(changed.at)>=Duration::from_millis(250));
    assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),source);
    assert_eq!(fs::read(run.root.path().join("settings.protected")).unwrap(),protected);
}


#[tokio::test]
async fn arena_quiet_active_clock_native_peek_progress_is_read_and_restarts_full_quiet_before_confirming(){
    let fixture=fixture90(options90(1),NOW).await;let mut peer=peer_clone(&fixture);
    let(_capture,trace)=capture_quiet90();
    let injected=Arc::new(AtomicBool::new(false));let marked=injected.clone();
    crate::transport::arena235::set_timing_hook90("clock-quiet-native-peek90",Box::new(move|_|{
        // Synchronous native write after drain saw WouldBlock, with no reactor
        // turn in between. This reproduces full58's exact native-peek edge.
        write_native(&mut peer,&frame(20002,json!({"combat_type":2,"action_count":1})));
        marked.store(true,Ordering::SeqCst);
    }));
    let run=execute90(fixture,ArenaWorld235::new(1),Mode90::NativePeekClock).await;
    assert!(injected.load(Ordering::SeqCst));
    let batch=run.batch.as_ref().unwrap();assert_eq!(batch.results[0].kind,Kind::Completed,"{}",batch.results[0].detail);
    assert_eq!(batch.results[0].done,1);assert_eq!(run.trace.accepted.len(),1);assert_eq!(run.trace.results.len(),1);
    assert_eq!(records90(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");
    let trace=trace.lock().unwrap();full_quiet(&trace);
    assert!(trace.packets.iter().any(|p|p.query==1199&&p.command==20002));
    assert!(trace.closed.iter().any(|query|query.command==1199&&trace.packets.iter().any(|p|
        p.began==query.began&&p.command==20002&&p.sequence<=query.last.0)));
}

#[tokio::test]
async fn arena_quiet_active_clock_native_pending_input_never_bypasses_original_source_change(){
    let fixture=fixture90(options90(1),NOW).await;let mut peer=peer_clone(&fixture);
    let params=fixture.source.join("task_params.json");let original=fs::read(&params).unwrap();
    let injected=Arc::new(AtomicBool::new(false));let marked=injected.clone();
    crate::transport::arena235::set_timing_hook90("clock-quiet-native-peek90",Box::new(move|_|{
        equal_replace(&params);
        write_native(&mut peer,&frame(20002,json!({"combat_type":2,"action_count":1})));
        marked.store(true,Ordering::SeqCst);
    }));
    let run=execute90(fixture,ArenaWorld235::new(1),Mode90::NativePeekClock).await;
    assert!(injected.load(Ordering::SeqCst));pending90(&run,0,1);
    assert_eq!(run.trace.draws.len(),1);assert!(run.trace.results.is_empty());
    assert!(!run.trace.commands.iter().any(|command|[20206,20207,20209].contains(command)));
    assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),original);
}
