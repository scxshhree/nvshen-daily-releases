//! Same production Session/Actor, default runtime stack and real loopback TCP.
use super::*;

#[test]
fn actor_heap_entry_keeps_a_boxed_owner_and_erased_future_boundary(){
    type Running=std::pin::Pin<Box<dyn std::future::Future<Output=()>+Send>>;
    let _entry:fn(Box<Actor>)->Running=Actor::run_heap;
    fn layout<F,Fut>(_:F)->usize where F:FnOnce(Box<Actor>)->Fut{std::mem::size_of::<Fut>()}
    let state=std::mem::size_of::<Actor>();let raw=layout(Actor::run_inner257);let boundary=layout(Actor::run_heap);
    eprintln!("ACTOR_HEAP_LAYOUT actor={state} inner_future={raw} entry_future={boundary}");
    assert_eq!(boundary,2*std::mem::size_of::<usize>());assert!(boundary<state);
}

#[tokio::test(flavor="current_thread")]
async fn actor_heap_default_stack_real_tcp_startup_reads_and_closes_without_gameplay(){
    for _ in 0..3{
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let address=listener.local_addr().unwrap();
        let codec=std::sync::Arc::new(Codec::new(crate::PROTOCOL).unwrap());let server_codec=codec.clone();
        let server=tokio::spawn(async move{
            let(mut peer,_)=listener.accept().await.unwrap();let mut preamble=vec![0u8;PREAMBLE.len()];peer.read_exact(&mut preamble).await.unwrap();assert_eq!(preamble,PREAMBLE);
            let mut signed=false;loop{
                let mut header=[0u8;4];tokio::time::timeout(Duration::from_secs(8),peer.read_exact(&mut header)).await.unwrap().unwrap();let length=u32::from_be_bytes(header)as usize;assert!((2..=4096).contains(&length));let mut payload=vec![0u8;length];peer.read_exact(&mut payload).await.unwrap();let command=u16::from_be_bytes(payload[..2].try_into().unwrap());
                if command==1197{assert!(!signed);signed=true;continue;}assert_eq!(command,1199);assert!(signed);assert_eq!(&payload[2..],server_codec.encode(1199,&json!({})).unwrap().as_slice());
                let body=crate::codec::encode_fields(&server_codec.schema.recv["1199"],&json!({"time":1794614400u32}),0).unwrap();peer.write_all(&crate::codec::frame(1199,&body).unwrap()).await.unwrap();break;
            }
            let mut remaining=vec![];tokio::time::timeout(Duration::from_secs(8),peer.read_to_end(&mut remaining)).await.unwrap().unwrap();assert!(remaining.is_empty(),"startup/read/close sent an extra command");
        });
        let cancel=CancellationToken::new();let session=Session::connect(address,codec.clone(),&cancel).await.unwrap();assert!(session.is_connected());
        let packet=session.request(&codec,RequestSpec{command:1199,expected:1199,effect:Effect::ReadOnly,timeout:Duration::from_secs(6)},&json!({}),&cancel).await.unwrap();assert_eq!(packet.command,1199);assert_eq!(packet.data.as_ref().unwrap()["time"],1794614400u32);
        session.close().await;assert!(!session.is_connected());let refused=session.request(&codec,RequestSpec{command:1199,expected:1199,effect:Effect::ReadOnly,timeout:Duration::from_secs(6)},&json!({}),&cancel).await.unwrap_err();assert_eq!(refused.outcome,Outcome::NotSent);server.await.unwrap();
    }
}
