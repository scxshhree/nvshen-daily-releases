//! Real TCP startup pieces remain separate from the original quiet proof windows.
use super::*;

#[derive(Clone,Copy,Debug)]
enum PartFault {None,Partial,Malformed,Role,Day,Source,Receiver}

fn response(read:&Read)->Vec<u8> {
    match read {
        Read::World=>frame(10905,json!({"world_lev":80})),
        Read::Campaign=>frame(13000,json!({"max_dun_id":10020})),
        Read::Pools=>frame(23200,pools()),
        Read::Daily=>frame(10400,daily()),
        _=>panic!("not an allowed startup part"),
    }
}

async fn part(read:Read,fault:PartFault)->(Result<Query,Error>,Fixture,ReadAdmission,ReplyLife) {
    let mut fixture=Fixture::new(Purpose::Daily).await;
    let admission=fixture.authority.queued_original().await;
    let cancel=CancellationToken::new();let (call,life)=call_life(&cancel);
    fixture.actor.recruit_reads.begin(&admission,fixture.actor.sequence,call).unwrap();
    let (mut reply,receiver)=oneshot::channel();let mut receiver=Some(receiver);
    let source=fixture.source.clone();
    let result={
        let actor=&mut fixture.actor;let peer=&mut fixture.peer;
        let selected=read.clone();
        let client=actor.recruit_startup_part(&admission,read,&cancel,&mut reply);
        let server=async {
            request(peer,&selected).await;
            if matches!(fault,PartFault::Source) {equal_replace(&source.join("task_params.json"));}
            let mut bytes=response(&selected);
            match fault {
                PartFault::Partial=>bytes.extend([0,0,0]),
                PartFault::Malformed=>{
                    let mut body=bytes[6..].to_vec();body.push(0);
                    bytes=codec::frame(selected.command(),&body).unwrap();
                },
                PartFault::Role=>bytes.extend(frame(10301,json!({"rid":8,"srv_id":"ns_300","name":"Foreign","lev":80}))),
                PartFault::Day=>bytes.extend(frame(1199,json!({"time":NOW+86400}))),
                _=>{},
            }
            peer.write_all(&bytes).await.unwrap();
            if matches!(fault,PartFault::Receiver) {drop(receiver.take());}
        };
        tokio::join!(client,server).0
    };
    drop(reply);drop(receiver);
    (result,fixture,admission,life)
}

#[tokio::test]
async fn startup_parts_four_real_fixed_values_cannot_mint_any_quiet_window() {
    for read in [Read::World,Read::Campaign,Read::Pools,Read::Daily] {
        let (result,fixture,admission,_life)=part(read.clone(),PartFault::None).await;
        let query=result.unwrap();
        assert!(matches!(query.completion,QueryCompletion::StartupPart));
        assert_eq!(query.responses.len(),1);assert_eq!(query.responses[0].command,read.command());
        assert_eq!(query.send.read,read);assert_eq!(query.through,query.responses[0].sequence);
        fixture.actor.recruit_reads.check_owner(&admission).unwrap();
        fixture.actor.recruit_reads.frames(&admission).unwrap();
        let identity=ActorIdentity::new(admission.role().rid,&admission.role().server_id,
            fixture.actor.session_nonce,admission.revision().unwrap()).unwrap();
        for domain in [Domain::Access,Domain::OwnedRoster,Domain::MainArenaTeam] {
            assert!(fixture.actor.recruit_reads.window(&admission,&identity,domain,&query,&query).is_err());
        }
        assert!(fixture.actor.recruit_reads.pending.is_none());assert!(fixture.actor.recruit_reads.writing.is_none());
        assert!(fixture.actor.buffer.is_empty());
    }
}

#[tokio::test]
async fn startup_parts_complete_before_keeps_exact_requests_two_passes_and_all_quiet_domains() {
    let mut fixture=Fixture::new(Purpose::Daily).await;
    let (result,seen)=fixture.run(80,80,Fault::None).await;
    let before=result.unwrap();
    let expected=logical_plan(80,80,Purpose::Daily);
    assert_eq!(before.0.sends.iter().map(|send|send.read.clone()).collect::<Vec<_>>(),expected);
    assert_eq!(seen,plan(80,80,Purpose::Daily));
    assert_eq!(before.0.passes.len(),2);
    for pass in &before.0.passes {
        assert!(!pass.windows.is_empty());
        for window in &pass.windows {
            assert!(matches!(window.boundary.end,WindowEnd::ObservedQuiet));
            assert!(window.boundary.observed_until_ms.checked_sub(window.boundary.last_packet_at_ms).unwrap()>=250);
        }
        assert_eq!(pass.snapshot.owned.len(),2);
        assert!(pass.windows.iter().any(|window|window.domain==Domain::Access));
        assert!(pass.windows.iter().any(|window|window.domain==Domain::OwnedRoster));
    }
    assert_eq!(before.0.sends.iter().filter(|send|send.read==Read::World).count(),3);
    assert!(!before.0.sends.iter().any(|send|send.read.command()==23204));
    assert_eq!(before.0.sends.last().unwrap().read,Read::Clock);
}

#[tokio::test]
async fn startup_parts_duplicate_world_after_real120ms_refuses_before_before_publication() {
    let mut fixture=Fixture::new(Purpose::Daily).await;
    let (result,seen)=fixture.run(80,80,Fault::StartupDuplicate120).await;
    assert!(result.is_err());assert_eq!(seen,vec![Read::Clock,Read::Initial,Read::World]);
    assert!(fixture.actor.recruit_reads.collection.as_ref().unwrap().failure.is_some());
    assert!(fixture.actor.recruit_reads.collection.as_ref().unwrap().sends.iter()
        .all(|send|!matches!(send.read.command(),23201|11075|11076|11015)));
    assert!(!fixture.source.join("diamond_spending.sqlite3").exists());
}

#[tokio::test]
async fn startup_parts_partial_and_malformed_actual_bytes_never_publish_a_piece() {
    for fault in [PartFault::Partial,PartFault::Malformed] {
        let (result,fixture,_,_life)=part(Read::World,fault).await;
        assert!(result.is_err());
        assert!(fixture.actor.recruit_reads.collection.as_ref().unwrap().sends.iter()
            .all(|send|send.read==Read::World));
    }
}

#[tokio::test]
async fn startup_parts_role_day_and_equal_byte_original_source_changes_keep_refusal() {
    for fault in [PartFault::Role,PartFault::Day,PartFault::Source] {
        let (result,fixture,_,_life)=part(Read::World,fault).await;
        assert!(result.is_err());assert!(!fixture.source.join("diamond_spending.sqlite3").exists());
        assert!(!fixture.root.path().join("free-rewards-v1.sqlite3").exists());
    }
}

#[tokio::test]
async fn startup_parts_dropped_original_receiver_after_tcp_reply_cannot_publish_piece() {
    let (result,fixture,_,_life)=part(Read::World,PartFault::Receiver).await;
    assert!(result.is_err());assert!(!fixture.source.join("diamond_spending.sqlite3").exists());
}

#[tokio::test]
async fn startup_parts_uncertain_groups_clock_and_protection_reads_never_take_part_path() {
    for read in [Read::Groups,Read::Clock,Read::Initial,Read::Bag,Read::Base,Read::Detail(vec![1]),Read::Main,Read::Resonance] {
        let mut fixture=Fixture::new(Purpose::Daily).await;
        let admission=fixture.authority.queued_original().await;
        let cancel=CancellationToken::new();let (call,_life)=call_life(&cancel);
        fixture.actor.recruit_reads.begin(&admission,fixture.actor.sequence,call).unwrap();
        let (mut reply,_receiver)=oneshot::channel();
        assert!(fixture.actor.recruit_startup_part(&admission,read,&cancel,&mut reply).await.is_err());
        assert!(no_ready_request_bytes(&fixture.peer).unwrap());
        assert!(fixture.actor.recruit_reads.collection.as_ref().unwrap().sends.is_empty());
    }
}
