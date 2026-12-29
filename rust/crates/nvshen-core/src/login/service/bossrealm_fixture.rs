//! Test entry retains the actual Context, Operation and V8 reservation owner.
use super::*;
pub(crate) struct ReviewRun{pub(crate) step:Arc<crate::daily_complete::DailyStep>,pub(crate) summary:ResultSummary,pub(crate) facts:Option<DailyBossrealmFacts>}
impl LoginService{
    pub(crate) async fn bossrealm_fixture_daily(&self,execution:&ExecutionAdmission,owner:Arc<crate::care::runtime_store::daily190::DailyRole190>)->Result<ReviewRun,String>{
        let operation=self.begin()?;let result=async{
            let held=self.context.lock().await;let context=held.as_ref().ok_or("Original BOSS-secret fixture Context missing")?;
            let session=context.session.as_ref().ok_or("Original fixture Session missing")?;let role=context.selected.as_ref().ok_or("Original fixture role missing")?;
            let guard=context.account_guard.as_ref().ok_or("Original fixture account missing")?;owner.original_for(execution,guard,&context.account,context.channel.id(),role)?;
            let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|error|error.to_string())?;
            let lease=context.role_lease.as_ref().ok_or("Original role lease missing")?;
            let step=owner.begin_complete_step_v8("bossrealm",execution,guard,&context.account,context.channel.id(),role,session,&clock,&operation.cancel,
                context._account_lease.dispatch_account_witness(&context.account,context.channel)?,lease.dispatch_role_witness(role.rid,&role.server_id)?)?;
            let run=self.bossrealm_task_daily_boxed(context,&operation,execution,step.clone()).await;
            Ok::<_,String>(ReviewRun{step,summary:run.summary,facts:run.facts})
        }.await;self.finish(&operation);result
    }
}

use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::{TcpListener, TcpStream}};
use std::time::Duration;

fn role102() -> Role {
    Role { rid: 7, server_id: "ns_300".into(), name: "Fixture".into(), level: 80 }
}

fn frame102(command: u16, role: &Role) -> Vec<u8> {
    let schema = &Codec::bundled().unwrap().schema.recv[&command.to_string()];
    let value = schema.iter().map(|field| {
        let value = match field.name.as_str() {
            "rid" => json!(role.rid), "srv_id" => json!(role.server_id),
            "name" => json!(role.name), "lev" => json!(role.level), "time" => json!(1_793_621_877),
            _ if field.kind == "array" => json!([]), _ if field.kind == "string" => json!(""), _ => json!(0),
        };
        (field.name.clone(), value)
    }).collect();
    crate::codec::frame(command, &crate::codec::encode_fields(schema, &value, 0).unwrap()).unwrap()
}

async fn connection102() -> (Session, TcpStream, CancellationToken) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cancel = CancellationToken::new();
    let (session, peer) = tokio::join!(
        Session::connect(listener.local_addr().unwrap(), Arc::new(Codec::new(crate::PROTOCOL).unwrap()), &cancel),
        listener.accept()
    );
    let (mut peer, _) = peer.unwrap();
    let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
    peer.read_exact(&mut preamble).await.unwrap();
    assert_eq!(preamble, crate::transport::PREAMBLE);
    (session.unwrap(), peer, cancel)
}

async fn push102(session: &Session, peer: &mut TcpStream, cmd: u16, role: &Role) {
    let seq = || if cmd == 10301 { session.native_role_sequence() } else { session.native_clock_sequence() };
    let before = seq();
    peer.write_all(&frame102(cmd, role)).await.unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        while seq() == before { tokio::task::yield_now().await; }
    }).await.unwrap();
}

async fn read102(peer: &mut TcpStream) -> u16 {
    let count = peer.read_u32().await.unwrap() as usize;
    assert!((2..=100).contains(&count));
    let mut frame = vec![0; count];
    peer.read_exact(&mut frame).await.unwrap();
    u16::from_be_bytes([frame[0],frame[1]])
}

async fn closed_without_request102(session: Session, peer: &mut TcpStream) {
    session.close().await;
    let mut bytes = Vec::new();
    peer.read_to_end(&mut bytes).await.unwrap();
    assert!(bytes.is_empty(), "Unexpected BOSS preflight output: {bytes:?}");
}

#[tokio::test]
async fn bossrealm102_recent_original_role_needs_no_wire_refresh() {
    let (session, mut peer, cancel) = connection102().await;
    push102(&session, &mut peer, 1199, &role102()).await;
    push102(&session, &mut peer, 10301, &role102()).await;
    let clock = preflight_clock(&session, session.scope_nonce(), &role102(), &cancel).await.unwrap();
    assert_eq!(clock.sequence(), session.native_clock_sequence());
    closed_without_request102(session, &mut peer).await;
}

#[tokio::test]
async fn bossrealm102_rejects_partial_projected_and_superseded_role() {
    let (session, mut peer, _) = connection102().await;
    let role = role102();
    push102(&session, &mut peer, 10301, &role).await;
    let packet = session.latest_role().await.unwrap();
    let codec = Codec::bundled().unwrap();
    let mut invalid = packet.clone();
    invalid.data.as_mut().unwrap()["lev"] = json!(1);
    assert!(check_preflight_role(codec, &invalid, &role, session.native_role_sequence()).is_err());
    invalid = packet.clone();
    invalid.tail = vec![1].into();
    assert!(check_preflight_role(codec, &invalid, &role, session.native_role_sequence()).is_err());
    invalid = packet.clone();
    invalid.body = [&packet.body[..], &[1u8]].concat().into();
    assert!(check_preflight_role(codec, &invalid, &role, session.native_role_sequence()).is_err());
    push102(&session, &mut peer, 10301, &role).await;
    assert!(check_preflight_role(codec, &packet, &role, session.native_role_sequence()).is_err());
    closed_without_request102(session, &mut peer).await;
}

#[tokio::test]
async fn bossrealm102_wrong_nonce_changed_identity_or_cancel_never_refreshes() {
    let (session, mut peer, cancel) = connection102().await;
    let role = role102();
    push102(&session, &mut peer, 1199, &role).await;
    push102(&session, &mut peer, 10301, &role).await;
    let nonce = session.scope_nonce();
    assert!(preflight_clock(&session, SessionNonce::generate(), &role, &cancel).await.is_err());
    for changed in [
        Role { rid: 8, ..role.clone() }, Role { server_id: "ns_301".into(), ..role.clone() },
        Role { name: "Renamed".into(), ..role.clone() },
    ] {
        push102(&session, &mut peer, 10301, &changed).await;
        assert!(preflight_clock(&session, nonce, &role, &cancel).await.is_err());
    }
    push102(&session, &mut peer, 10301, &role).await;
    cancel.cancel();
    assert!(preflight_clock(&session, nonce, &role, &cancel).await.is_err());
    closed_without_request102(session, &mut peer).await;
}

#[tokio::test]
async fn bossrealm102_missing_role_uses_original_read_once() {
    let (session, mut peer, cancel) = connection102().await;
    let role = role102();
    push102(&session, &mut peer, 1199, &role).await;
    let (result, ()) = tokio::join!(preflight_clock(&session, session.scope_nonce(), &role, &cancel), async {
        assert_eq!(read102(&mut peer).await, 10300);
        peer.write_all(&frame102(10301, &role)).await.unwrap();
    });
    result.unwrap();
    closed_without_request102(session, &mut peer).await;
}

#[tokio::test]
async fn bossrealm102_clock_after_fresh_role_does_not_require_another_role_push() {
    let (session, mut peer, cancel) = connection102().await;
    let role = role102();
    push102(&session, &mut peer, 10301, &role).await;
    push102(&session, &mut peer, 1199, &role).await;
    preflight_clock(&session, session.scope_nonce(), &role, &cancel).await.unwrap();
    closed_without_request102(session, &mut peer).await;
}

#[tokio::test]
async fn bossrealm105_old_identity_and_expired_clock_refreshes_only_time_on_same_session() {
    let (session, mut peer, cancel) = connection102().await;
    let role = role102();
    push102(&session, &mut peer, 1199, &role).await;
    push102(&session, &mut peer, 10301, &role).await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(9)).await;
    tokio::time::resume();
    let (result, ()) = tokio::join!(preflight_clock(&session, session.scope_nonce(), &role, &cancel), async {
        assert_eq!(read102(&mut peer).await, 1197);
        assert_eq!(read102(&mut peer).await, 1199);
        peer.write_all(&frame102(1199, &role)).await.unwrap();
    });
    result.unwrap();
    closed_without_request102(session, &mut peer).await;
}

#[tokio::test]
async fn bossrealm105_role_change_while_clock_is_in_flight_refuses_without_role_requery() {
    let (session, mut peer, cancel) = connection102().await;
    let role = role102();
    push102(&session,&mut peer,10301,&role).await;
    let (result, ()) = tokio::join!(preflight_clock(&session,session.scope_nonce(),&role,&cancel), async {
        assert_eq!(read102(&mut peer).await,1197);
        assert_eq!(read102(&mut peer).await,1199);
        let mut changed=frame102(10301,&Role{name:"Renamed".into(),..role.clone()});
        changed.extend(frame102(1199,&role));
        peer.write_all(&changed).await.unwrap();
    });
    assert!(result.is_err());
    closed_without_request102(session,&mut peer).await;
}
