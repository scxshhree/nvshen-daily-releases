//! Current V8: recruit confirms, a real failed sign read retries, then maintenance.
use super::*;

async fn fixture202()->Fixture {
    let first=fixture190(json!({"high_times":1,"normal_times":0,"friend_times":0})).await;
    let Fixture {root,source,accounts,settings,authority,actor,peer,..}=first;
    drop((authority,actor,peer));
    let saved=settings.snapshot().unwrap();let mut care=saved.care;
    care["daily"]["retry_min"]=json!(1);care["daily"]["max_retries"]=json!(3);
    care["dispatch"]["enabled"]=json!(true);care["dispatch"]["idle_enabled"]=json!(false);
    care["dispatch"]["diamond_refresh"]=json!(false);care["dispatch"]["interval_min"]=json!(1);
    care["dispatch"]["max_orders"]=json!(1);care["monitor"]["adaptive"]=json!(false);
    let saved=settings.save_care(saved.revision.as_deref(),None,care).unwrap();
    settings.save_task(saved.revision.as_deref(),"dispatch",json!({"max_orders":1,"claim_first":false})).unwrap();
    Fixture::bind(root,source,accounts,settings,Purpose::Daily).await
}

#[inline(never)]
fn fixture202_clock315(clock:ScenarioClock315)->std::pin::Pin<Box<dyn std::future::Future<Output=TimerFixture>>> {
    Box::pin(async move {
        let first=Box::pin(fixture202()).await;
        let Fixture {root,source,accounts,settings,authority,actor,peer,..}=first;
        drop((authority,actor,peer));
        let fixture=Box::pin(Fixture::bind_server_origin315(root,source,accounts,settings,Purpose::Daily,clock.epoch,clock.origin)).await;
        TimerFixture::from_bound(fixture)
    })
}

struct TimerFixture {
    root: tempfile::TempDir,
    source: PathBuf,
    accounts: PathBuf,
    settings: Store,
    service: crate::login::service::LoginService,
    http: crate::login::auth::scripted::Transport,
    actor: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>,
    peer: TcpStream,
    native_started: Instant,
}

impl TimerFixture {
    #[inline(never)]
    fn from_bound(fixture: Fixture) -> Self {
        let Fixture {root,source,accounts,settings,authority,actor,peer,native_started}=fixture;
        let (service,_,http)=authority.recruit180_into_service();
        Self {root,source,accounts,settings,service,http,actor:actor.unwrap().run(),peer:peer.unwrap(),native_started}
    }
}

struct Maintenance202 {assets:Value,roster:Value,activity:Value,orders:Value,assigned:bool}
impl Maintenance202 {
    fn new()->Self {
        let original=crate::dispatch_execute::tests::Fixture::assignment(0);
        Self {assets:original.cache[1].data.clone().unwrap(),roster:original.cache[2].data.clone().unwrap(),
            activity:original.cache[3].data.clone().unwrap(),orders:original.cache[4].data.clone().unwrap(),assigned:false}
    }
    fn response(&mut self,command:u16,values:&Value,now:u32,runtime:&RuntimeStore,identity:&str)->Vec<u8> {
        match command {
            1199=>frame(1199,json!({"time":now})),
            10300=>{let mut bytes=frame(10301,json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80,"vip_lev":1}));
                bytes.extend(frame(10302,self.assets.clone()));bytes},
            10905=>frame(10905,json!({"world_lev":80})),
            11000=>frame(11000,self.roster.clone()),
            23805=>frame(23805,self.activity.clone()),
            23800=>frame(23800,self.orders.clone()),
            13017=>frame(13017,json!({"hook_time":0,"list":[]})),
            10500=>{let mut bytes=frame(10500,json!({"volume":999,"open_times":0,"item_list":[]}));
                bytes.extend(frame(10504,json!({"item_list":[]})));bytes},
            23802=>{
                assert!(!self.assigned,"the native maintenance assignment must not replay");self.assigned=true;
                let state=runtime.snapshot().unwrap();assert!(state.pending_id.is_some());
                assert_eq!(state.ledger.value()["roles"][identity]["maintenance_state"],"reserved");
                assert_eq!(state.ledger.value()["roles"][identity]["daily_state"],"done");
                assert!(!state.ledger.value()["roles"][identity]["daily_retry"].as_array().unwrap().iter().any(|key|key=="recruit"));
                assert_eq!(state.ledger.value()["roles"][identity]["daily_retry"],json!(["sign"]));
                assert!(state.ledger.value()["roles"][identity]["daily_next_at"].as_f64().unwrap()>f64::from(now));
                let id=values["order_id"].as_u64().unwrap();
                let row=self.orders["order_list"].as_array_mut().unwrap().iter_mut().find(|row|row["order_id"]==id).unwrap();
                assert_eq!(row["status"],1);row["status"]=json!(2);row["end_time"]=json!(now+3600);
                row["assign_ids"]=values["assign_ids"].clone();
                self.assets["energy"]=json!(self.assets["energy"].as_u64().unwrap().checked_sub(2000).unwrap());
                let mut bytes=frame(10302,self.assets.clone());bytes.extend(frame(23802,json!({"flag":1,"msg":""})));bytes
            },
            other=>panic!("unsupported actual maintenance fixture query {other}"),
        }
    }
}

async fn serve_later202(mut peer:TcpStream,maintenance:bool,started:Instant,runtime:RuntimeStore,identity:String,
    selected:Arc<tokio::sync::Notify>)->Vec<u16> {
    // This prebound fixture peer becomes active only after the actual driver selection.
    selected.notified().await;
    let mut model=Maintenance202::new();let mut commands=Vec::new();
    while let Some(request)=next(&mut peer).await {
        assert!(request.complete);let command=request.command;commands.push(command);
        assert!(!matches!(command,23201|11075|11076|23803|23804|16607));
        if !maintenance {assert_eq!(command,1199,"second probe is native time only");}
        // This is a NEW Session/round's actual1199 observation of a later server
        // instant, not a relabelled sample or renewal of the first invocation.
        let now=NOW.checked_add(180).unwrap().checked_add(started.elapsed().as_secs() as u32).unwrap();
        let bytes=model.response(command,&decoded(&request),now,&runtime,&identity);
        if peer.write_all(&bytes).await.is_err() {break;}
    }
    if maintenance {assert!(model.assigned,"real maintenance mutation and settlement must execute");}
    commands
}
async fn serve_retry202(mut peer:TcpStream,started:Instant,selected:Arc<tokio::sync::Notify>)->Vec<u16>{
    selected.notified().await;let mut commands=Vec::new();let mut sign_reads=0;
    while let Some(request)=next(&mut peer).await{
        assert!(request.complete);commands.push(request.command);
        let now=NOW+180+started.elapsed().as_secs()as u32;
        let bytes=match request.command{
            1199=>frame(1199,json!({"time":now})),
            10400=>frame(10400,json!({"quest_list":[{"id":90003,"finish":1,"accept_time":NOW,"progress":[{"id":1,"finish":1,"target":0,"target_val":3,"value":3,"ext_data":[]}]}]})),
            10300=>{let mut bytes=frame(10301,json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80}));bytes.extend(frame(10302,NativeWorld::new(Route::HighTicket,Fault::None).wallet));bytes},
            14100=>{sign_reads+=1;frame(14100,json!({"day":1,"status":3}))},
            other=>panic!("retry of original sign must not send recruitment, finalizer or another native producer: {other}"),
        };
        if peer.write_all(&bytes).await.is_err(){break;}
    }assert_eq!(sign_reads,1);commands
}

fn daily_fields202(snapshot:&crate::care::runtime_store::Snapshot,identity:&str)->Value {
    let fields=snapshot.ledger.value()["roles"][identity].as_object().unwrap().iter()
        .filter(|(key,_)|key.starts_with("daily_")).map(|(key,value)|(key.clone(),value.clone()))
        .collect::<serde_json::Map<_,_>>();Value::Object(fields)
}

#[tokio::test]
async fn recruit202_actual_two_round_timer_preserves_due_daily_retry_and_runs_original_maintenance_reservation() {
    two_round_owned278().await;
}
#[inline(never)]
fn two_round_owned278()->std::pin::Pin<Box<dyn std::future::Future<Output=()>>> {
    Box::pin(two_round_inner278())
}
async fn two_round_inner278() {
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    let clock=ScenarioClock315::original();
    let probe1=fixture202_clock315(clock).await;let daily=fixture202_clock315(clock).await;
    let probe2=fixture202_clock315(clock).await;let retry=fixture202_clock315(clock).await;
    let probe3=fixture202_clock315(clock).await;let maintenance=fixture202_clock315(clock).await;
    assert!([daily.native_started,probe2.native_started,retry.native_started,probe3.native_started,maintenance.native_started].into_iter().all(|origin|origin==probe1.native_started));
    let runtime=timer_recruit315(probe1.root.path());
    assert_timer_recruit_first_plan315(&runtime,&probe1.accounts,&probe1.settings);
    let request=crate::batch::CaretakerRequest {accounts:AccountStore::new(probe1.accounts.clone()),settings:probe1.settings.clone(),
        runtime:runtime.clone(),reward_journal:probe1.root.path().join("free-rewards-v1.sqlite3")};
    let journal=probe1.source.join("diamond_spending.sqlite3");let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let TimerFixture {root:_p1_root,source:p1_source,settings:p1_settings,service:p1_service,http:p1_http,actor:p1_actor,
        peer:p1_peer,native_started:p1_started,..}=probe1;
    let TimerFixture {root:_d_root,source:d_source,settings:d_settings,service:d_service,http:d_http,actor:d_actor,
        peer:d_peer,native_started:d_started,..}=daily;
    let TimerFixture {root:_p2_root,service:p2_service,http:p2_http,actor:p2_actor,peer:p2_peer,native_started:p2_started,..}=probe2;
    let TimerFixture {root:_r_root,service:r_service,http:r_http,actor:r_actor,peer:r_peer,native_started:r_started,..}=retry;
    let TimerFixture {root:_p3_root,service:p3_service,http:p3_http,actor:p3_actor,peer:p3_peer,native_started:p3_started,..}=probe3;
    let TimerFixture {root:_m_root,service:m_service,http:m_http,actor:m_actor,peer:m_peer,native_started:m_started,..}=maintenance;
    d_http.repeat_first_pending_for_fixture(1);
    let p2_selected=Arc::new(tokio::sync::Notify::new());
    let r_selected=Arc::new(tokio::sync::Notify::new());let p3_selected=Arc::new(tokio::sync::Notify::new());
    let m_selected=Arc::new(tokio::sync::Notify::new());
    let controller=crate::batch::Controller::daily190_connected_timer_shared_clock315(
        vec![p1_service,d_service,p2_service,r_service,p3_service,m_service],vec![None,None,Some(p2_selected.clone()),Some(r_selected.clone()),Some(p3_selected.clone()),Some(m_selected.clone())]);
    let id=controller.start_caretaker(request).unwrap();
    let mut p1_peer=p1_peer;let mut d_peer=d_peer;
    let mut p1_world=World180::new(1,2,2).server_clock315(clock.epoch);
    let mut d_world=World180::new(1,2,2).server_clock315(clock.epoch);let cancel=CancellationToken::new();
    let p1_server=Box::pin(serve180(&mut p1_peer,&mut p1_world,Fault180::None,&cancel,p1_started,&p1_source,&p1_settings,&journal));
    let d_server=Box::pin(serve180(&mut d_peer,&mut d_world,Fault180::None,&cancel,d_started,&d_source,&d_settings,&journal));
    let p2_server=Box::pin(serve_later202(p2_peer,false,p2_started,runtime.clone(),identity.clone(),p2_selected));
    let r_server=Box::pin(serve_retry202(r_peer,r_started,r_selected));
    let p3_server=Box::pin(serve_later202(p3_peer,false,p3_started,runtime.clone(),identity.clone(),p3_selected));
    let m_server=Box::pin(serve_later202(m_peer,true,m_started,runtime.clone(),identity.clone(),m_selected));
    let monitor=async {
        let first=tokio::time::timeout(Duration::from_secs(75),async {
            loop {let state=controller.caretaker_snapshot().unwrap();assert!(state.error.is_none(),"round1: {:?}",state.error);
                if state.completed_rounds>=1 {break runtime.snapshot().unwrap();}
                tokio::time::sleep(Duration::from_millis(20)).await;}
        }).await.expect("actual first native Daily round");
        let retained=daily_fields202(&first,&identity);
        assert!(retained["daily_retry"].as_array().unwrap().iter().any(|key|key=="sign"));
        let batch=controller.snapshot().await;
        assert!(!retained["daily_retry"].as_array().unwrap().iter().any(|key|key=="recruit"),
            "first round batch details={:?}",batch.rows.iter().map(|row|row.detail.as_str()).collect::<Vec<_>>());
        assert!(retained["daily_success_at"].is_null());
        tokio::time::timeout(Duration::from_secs(75),async {
            loop {let state=controller.caretaker_snapshot().unwrap();assert!(state.error.is_none(),"round2: {:?}",state.error);
                if state.completed_rounds>=2 {break;}
                tokio::time::sleep(Duration::from_millis(20)).await;}
        }).await.expect("current V8 must actually retry the due sign read");
        let retried=daily_fields202(&runtime.snapshot().unwrap(),&identity);
        assert_eq!(retried["daily_retry"],json!(["sign"]));assert!(retried["daily_attempts"].as_u64().unwrap()>retained["daily_attempts"].as_u64().unwrap());
        tokio::time::timeout(Duration::from_secs(75),async{
            loop{let state=controller.caretaker_snapshot().unwrap();assert!(state.error.is_none(),"round3: {:?}",state.error);if state.completed_rounds>=3{break;}tokio::time::sleep(Duration::from_millis(20)).await;}
        }).await.expect("original maintenance executes while the genuine sign retry is next due later");
        let final_state=runtime.snapshot().unwrap();assert!(final_state.pending_id.is_none());
        assert_eq!(daily_fields202(&final_state,&identity),retried);
        let row=&final_state.ledger.value()["roles"][&identity];
        assert_eq!(row["maintenance_state"],"done");assert!(row["maintenance_success_at"].is_number());
        assert_eq!(row["maintenance_evidence"]["assignmentsConfirmed"],1);
        controller.stop_caretaker(&id).await.unwrap();
    };
    let ((),(),(),(),(),(),(),p1_trace,d_trace,p2_trace,r_trace,p3_trace,m_trace)=tokio::join!(Box::pin(monitor),p1_actor,d_actor,
        p2_actor,r_actor,p3_actor,m_actor,p1_server,d_server,p2_server,r_server,p3_server,m_server);
    assert!(!p1_trace.iter().any(|request|request.command==23201));
    assert_eq!(d_trace.iter().filter(|request|request.command==23201).count(),1);
    assert!(p2_trace.iter().all(|command|*command==1199));assert!(p3_trace.iter().all(|command|*command==1199));assert_eq!(r_trace.iter().filter(|command|**command==14100).count(),1);assert!(!r_trace.contains(&23201));assert_eq!(m_trace.iter().filter(|command|**command==23802).count(),1);
    assert_eq!(draw_rows(&journal).len(),1);
    for (http,expected) in [(p1_http,2),(d_http,3),(p2_http,2),(r_http,2),(p3_http,2),(m_http,2)] {let (remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),expected);}
}
