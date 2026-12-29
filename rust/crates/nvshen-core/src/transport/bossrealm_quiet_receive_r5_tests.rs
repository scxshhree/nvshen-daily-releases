//! Actual saved Store/service/Actor/native TCP/SQLite definitions. UNCOMPILED/UNRUN.
use super::*;
use crate::transport::bossrealm_native::{capture_quiet_r5,set_quiet_hook_r5,QuietTraceR5};
use std::sync::atomic::{AtomicBool,Ordering};

fn peer_clone_r5(fixture:&Fixture)->std::net::TcpStream{
    use std::os::windows::io::AsSocket;
    std::net::TcpStream::from(fixture.peer.as_ref().unwrap().as_socket().try_clone_to_owned().unwrap())
}
fn write_native_r5(peer:&mut std::net::TcpStream,bytes:&[u8]){
    use std::io::Write;
    peer.write_all(bytes).unwrap();
}
fn one_original_fight_r5()->Value{let mut value=options();value["max_fights"]=json!(1);value}
fn full_quiet_r5(trace:&QuietTraceR5){
    assert!(!trace.closed.is_empty());
    for query in &trace.closed{
        if query.absent_primary{
            assert_eq!(query.command,11025);assert!(query.closed.duration_since(query.began)>=Duration::from_secs(10));continue;
        }
        let last=query.last.unwrap();
        let received=trace.packets.iter().find(|packet|packet.began==query.began&&packet.sequence==last.0).unwrap();
        assert_eq!(received.query,query.command);assert_eq!(received.at,last.1);
        let quiet=Duration::from_millis(if matches!(query.command,11025|11000){600}else{250});
        let limit=Duration::from_secs(if matches!(query.command,11025|11000){10}else if query.command==20030{3}else{6});
        assert!(query.closed.duration_since(received.at)>=quiet);
        assert!(query.closed.duration_since(query.began)<limit);
        assert!(!trace.packets.iter().any(|packet|packet.began==query.began&&packet.at<=query.closed&&packet.sequence>last.0));
    }
}
fn no_mutation_r5(run:&Run){
    assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);
    assert!(run.trace.writes.is_empty());assert!(run.trace.controls.is_empty());
    assert!(!run.trace.commands.iter().any(|command|[31001,31004,31002,31003,11212,20062].contains(command)));
    assert!(rows(&run.source.join("diamond_spending.sqlite3")).is_empty());
}

#[tokio::test]
async fn bossrealm_quiet_r5_real_native_queries_keep_exact_receive_origin_full250_and_roster600(){
    let f=fixture(one_original_fight_r5(),7,None,NOW).await;let source=fs::read(f.source.join("task_params.json")).unwrap();
    let protected=fs::read(f.root.path().join("settings.protected")).unwrap();
    let(_capture,trace)=capture_quiet_r5();let run=execute(f,World::new(7),Fault::None).await;
    assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);
    assert_eq!(run.trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),vec![31001]);
    assert_eq!(rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");
    let trace=trace.lock().unwrap();full_quiet_r5(&trace);
    assert!(trace.closed.iter().any(|query|query.command==11025));assert!(trace.closed.iter().any(|query|query.command==1199));
    assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),source);
    assert_eq!(fs::read(run.root.path().join("settings.protected")).unwrap(),protected);
}

#[tokio::test]
async fn bossrealm_quiet_r5_real_late_allowed_complete_packet_resets_full250_and_full600(){
    for command in [1199,11025]{
        let f=fixture(one_original_fight_r5(),7,None,NOW).await;let mut peer=peer_clone_r5(&f);
        let(_capture,trace)=capture_quiet_r5();
        set_quiet_hook_r5("received",command,Box::new(move|_,_|{
            write_native_r5(&mut peer,&frame(10924,json!({"act_list":[]})));
        }));
        let run=execute(f,World::new(7),Fault::None).await;
        assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);
        let trace=trace.lock().unwrap();full_quiet_r5(&trace);
        let late=trace.packets.iter().find(|packet|packet.query==command&&packet.command==10924).unwrap();
        let closed=trace.closed.iter().find(|query|query.began==late.began).unwrap();
        assert_eq!(closed.last,Some((late.sequence,late.at)));
        assert!(closed.closed.duration_since(late.at)>=Duration::from_millis(if command==11025{600}else{250}));
    }
}

#[tokio::test]
async fn bossrealm_quiet_r5_final_current_partial_native_input_refuses_without_attempt_or_fallback(){
    let f=fixture(one_original_fight_r5(),7,None,NOW).await;let source=fs::read(f.source.join("task_params.json")).unwrap();let mut peer=peer_clone_r5(&f);
    let(_capture,trace)=capture_quiet_r5();let injected=Arc::new(AtomicBool::new(false));let mark=injected.clone();
    set_quiet_hook_r5("after-current",1199,Box::new(move|_,_|{
        let packet=frame(10924,json!({"act_list":[]}));write_native_r5(&mut peer,&packet[..3]);mark.store(true,Ordering::SeqCst);
    }));
    let run=execute(f,World::new(7),Fault::None).await;
    assert_ne!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);no_mutation_r5(&run);assert!(injected.load(Ordering::SeqCst));
    assert!(!run.trace.commands.contains(&11000));assert!(trace.lock().unwrap().closed.is_empty());
    assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),source);
}

#[tokio::test]
async fn bossrealm_quiet_r5_late_complete_during_final_checks_cannot_reuse_old_quiet_or_extend_query6(){
    let f=fixture(one_original_fight_r5(),7,None,NOW).await;let mut peer=peer_clone_r5(&f);
    let(_capture,trace)=capture_quiet_r5();let injected=Arc::new(AtomicBool::new(false));let mark=injected.clone();
    set_quiet_hook_r5("candidate",1199,Box::new(move|began,_|{
        std::thread::sleep((began+Duration::from_millis(5850)).saturating_duration_since(Instant::now()));
        write_native_r5(&mut peer,&frame(10924,json!({"act_list":[]})));mark.store(true,Ordering::SeqCst);
    }));
    let run=execute(f,World::new(7),Fault::None).await;
    assert_ne!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);no_mutation_r5(&run);assert!(injected.load(Ordering::SeqCst));
    let trace=trace.lock().unwrap();assert!(trace.closed.is_empty());
    if let Some(late)=trace.packets.iter().find(|packet|packet.command==10924){assert!(late.at.duration_since(late.began)>=Duration::from_millis(5850));}
}

#[tokio::test]
async fn bossrealm_quiet_r5_exact_query6_during_final_checks_cannot_complete_or_mutate(){
    let f=fixture(one_original_fight_r5(),7,None,NOW).await;let(_capture,trace)=capture_quiet_r5();
    let reached=Arc::new(AtomicBool::new(false));let mark=reached.clone();
    set_quiet_hook_r5("candidate",1199,Box::new(move|began,_|{
        std::thread::sleep((began+Duration::from_secs(6)).saturating_duration_since(Instant::now()));
        assert!(Instant::now()>=began+Duration::from_secs(6));mark.store(true,Ordering::SeqCst);
    }));
    let run=execute(f,World::new(7),Fault::None).await;
    assert_ne!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);no_mutation_r5(&run);assert!(reached.load(Ordering::SeqCst));
    assert!(trace.lock().unwrap().closed.is_empty());
}
