//! Independent native TCP late-frame cases, not synthetic completion flags.
use super::super::*;

#[derive(Clone,Copy)]
pub(in super::super) enum ReadFault {DuplicateWallet,PartialFinalClock,OldClockAtFinal,Role,Day,Source}
pub(in super::super) struct FaultState {kind:ReadFault,clocks:u8,first_clock:Option<Vec<u8>>}
impl FaultState {
    fn new(kind:ReadFault)->Self {Self {kind,clocks:0,first_clock:None}}
}

pub(in super::super) async fn interpose(peer:&mut TcpStream,world:&mut ArenaWorld235,command:u16,
    fault:ArenaFault235,started:Instant,source:&Path)->bool {
    let Some(mut state)=world.read_fault.take() else{return false;};
    if command==1199 {state.clocks+=1;}
    if matches!(state.kind,ReadFault::OldClockAtFinal)&&command==1199&&state.clocks==1 {
        let reply=world.response(command,started,fault);state.first_clock=Some(reply.clone());
        peer.write_all(&reply).await.unwrap();world.read_fault=Some(state);return true;
    }
    let trigger=match state.kind {
        ReadFault::DuplicateWallet|ReadFault::Role|ReadFault::Day|ReadFault::Source=>command==10300,
        ReadFault::PartialFinalClock|ReadFault::OldClockAtFinal=>command==1199&&state.clocks==2,
    };
    if !trigger {world.read_fault=Some(state);return false;}
    world.assembly_faulted=true;
    if matches!(state.kind,ReadFault::OldClockAtFinal) {
        // This is the exact first clock frame, arriving inside the later same-command query.
        peer.write_all(state.first_clock.as_ref().unwrap()).await.unwrap();
        // The real final reply arrives after the original250ms barrier; the old
        // reply must be refused on its own rather than rescued by a quick duplicate.
        tokio::time::sleep(Duration::from_millis(400)).await;
        let _=peer.write_all(&world.response(command,started,fault)).await;
        return true;
    }
    peer.write_all(&world.response(command,started,fault)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(120)).await;
    match state.kind {
        ReadFault::DuplicateWallet=>peer.write_all(&frame(10302,world.wallet.clone())).await.unwrap(),
        ReadFault::PartialFinalClock=>{
            let extra=frame(10302,world.wallet.clone());peer.write_all(&extra[..3]).await.unwrap();
        },
        ReadFault::Role=>peer.write_all(&frame(10301,json!({"rid":99,"srv_id":"ns_300","name":"Foreign","lev":80}))).await.unwrap(),
        ReadFault::Day=>peer.write_all(&frame(1199,json!({"time":world.now+86400}))).await.unwrap(),
        ReadFault::Source=>equal_replace(&source.join("task_params.json")),
        ReadFault::OldClockAtFinal=>unreachable!(),
    }
    true
}

#[inline(never)]
fn refused(kind:ReadFault)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>> {
    Box::pin(refused_inner(kind))
}
async fn refused_inner(kind:ReadFault) {
    let mut world=ArenaWorld235::new(1);world.read_fault=Some(FaultState::new(kind));
    let run=run235(fixture235(options235(1)).await,world,ArenaFault235::None).await;
    let report=run.report.unwrap();assert_eq!(report.settled,0);assert!(!report.pending);
    assert_eq!(report.stopped,Some(Cause::ScopeChanged.to_string()));
    assert!(run.trace.draws.is_empty());
    assert!(!run.trace.commands.iter().any(|command|[20203,20206,20207,20209].contains(command)));
    assert!(states235(&run.source.join("diamond_spending.sqlite3")).is_empty());
}

#[tokio::test]
async fn arena_assembly_late_closed_fixed_reply_inside_former_quiet_window_refuses_before_wire() {
    refused(ReadFault::DuplicateWallet).await;
}
#[tokio::test]
async fn arena_assembly_partial_frame_at_final_barrier_never_publishes_or_sends() {
    refused(ReadFault::PartialFinalClock).await;
}
#[tokio::test]
async fn arena_assembly_old_first1199_inside_final1199_cannot_rebind_the_clock() {
    refused(ReadFault::OldClockAtFinal).await;
}
#[tokio::test]
async fn arena_assembly_role_day_and_equal_byte_source_replacement_all_refuse_before_mutation() {
    for kind in [ReadFault::Role,ReadFault::Day,ReadFault::Source] {refused(kind).await;}
}
#[tokio::test]
async fn arena_assembly_positive_preserves_every_original_read_order_and_versioned_native_evidence() {
    let run=run235(fixture235(options235(1)).await,ArenaWorld235::new(1),ArenaFault235::None).await;
    let report=run.report.unwrap();assert_eq!(report.settled,1);assert!(!report.pending);
    let reads=[1199u16,10300,20030,20200,20208,20201,20222,10400,10500,1199];
    let first=run.trace.commands.iter().position(|command|*command==20203).unwrap();
    assert_eq!(&run.trace.commands[first-reads.len()..first],&reads);
    let rows=states235(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);
    let row:Value=serde_json::from_str(&rows[0].1).unwrap();assert_eq!(row["state"],"complete");
    for (native,side) in [(&row["before"]["native"],&row["before"]["reads"]),(&row["known"]["after"],&row["known"]["reads"])] {
        let records=side.as_array().unwrap();assert_eq!(records.len(),10);
        assert!(records.iter().all(|read|read["assembly"]=="arena_fixed_reads_v1"));
        let packets=native.as_array().unwrap().iter().map(|fact|Packet {
            sequence:fact["sequence"].as_u64().unwrap(),command:u16::try_from(fact["command"].as_u64().unwrap()).unwrap(),
            body:serde_json::from_value::<Vec<u8>>(fact["body"].clone()).unwrap().into(),tail:Vec::new().into(),data:Some(fact["data"].clone()),
        }).collect::<Vec<_>>();
        assert!(crate::economic::arena235::validate_assembly_reads_test(&packets,records).is_ok());
        let mut legacy=records.clone();
        for read in &mut legacy {assert!(read.as_object_mut().unwrap().remove("assembly").is_some());}
        assert!(crate::economic::arena235::validate_assembly_reads_test(&packets,&legacy).is_ok());
        legacy[0]["assembly"]=json!("arena_fixed_reads_v1");
        assert!(crate::economic::arena235::validate_assembly_reads_test(&packets,&legacy).is_err());
    }
}
