use super::*;
use crate::{
    economic_callers::{EconomicSelection, ExecutionAdmission},
    login::gateway::Role,
    settings::{Snapshot as SettingsSnapshot, Store},
};

const NOW: i64 = 1_793_621_877;
const WAIT: Duration = Duration::from_secs(9);

fn role() -> Role {
    Role { rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80 }
}

fn frame(command: u16, value: Value) -> Vec<u8> {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let body = codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    codec::frame(command, &body).unwrap()
}

fn item(id: u32, bid: u32, quantity: u32) -> Value {
    json!({
        "id":id,"base_id":bid,"bind":1,"quantity":quantity,"pos":7,
        "expire_type":0,"expire_time":0,
        "main_attr":[{"attr_id":3,"attr_val":8}],"enchant":11,
        "attr":[{"attr_id":4,"attr_val":9}],"extra_attr":[{"attr_id":5,"attr_val":10}],
        "score":12,"all_score":13,"extra":[{"extra_k":14,"extra_v":15}],
        "gemstones":[{"lev":2}],"holy_eqm_attr":[{"pos":1,"attr_id":16,"attr_val":17}]
    })
}

struct Settings {
    source: tempfile::TempDir,
    destination: tempfile::TempDir,
    store: Store,
    saved: SettingsSnapshot,
    admission: ExecutionAdmission,
    selected: EconomicSelection,
    source_before: Vec<u8>,
}

impl Settings {
    fn new(row: Value) -> Self {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let source_before = serde_json::to_vec(&json!({"equipmake":row})).unwrap();
        std::fs::write(source.path().join("task_params.json"), &source_before).unwrap();
        let store = Store::new(destination.path().join("settings.protected"));
        let saved = store.import_folder(None, source.path()).unwrap();
        let admission = ExecutionAdmission::load(
            &store, saved.revision.as_deref(),
            &destination.path().join("free-rewards-v1.sqlite3"),
        ).unwrap();
        let selected = admission.select(&["equipmake".into()]).unwrap();
        Self { source,destination,store,saved,admission,selected,source_before }
    }

    fn read_admission(&self, session: &Session, actor: &Actor, scope: &RunScope) -> EquipmentReadAdmission {
        let clock = actor.native_clock.as_ref().unwrap().observation(actor.session_nonce).unwrap();
        EquipmentReadAdmission::from_selected(
            session,&role(),scope,&clock,&self.admission,&self.selected,
        ).unwrap()
    }

    fn no_ledger(&self) -> bool {
        [self.source.path(),self.destination.path()].iter().all(|folder| {
            !folder.join("diamond_spending.sqlite3").exists()
                && !folder.join("free-rewards-v1.sqlite3").exists()
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    None,
    Cancel,
    Settings,
    Source,
    Role,
    Wallet,
    Supplement,
    StalePreview,
    Eof,
    Partial,
    Timeout,
    Disconnect,
}

struct Spec {
    rows: Vec<Value>,
    supplements: Option<Vec<Value>>,
    ready: Option<u32>,
    statuses: Vec<u8>,
    capacity: u16,
    batch_coin: u32,
    daily: u8,
    coin: u32,
    day_offset: i64,
    prior_ready: bool,
    hook: u16,
    action: Action,
}

impl Default for Spec {
    fn default() -> Self {
        Self {
            rows:vec![item(1,40101,1)],supplements:Some(vec![item(2,40101,2)]),
            ready:Some(40102),statuses:vec![1,2,3,1],capacity:1,batch_coin:1056,
            daily:0,coin:50000,day_offset:0,prior_ready:false,hook:0,action:Action::None,
        }
    }
}

#[derive(Debug, Default)]
struct PeerReport {
    requests: Vec<(u16, Value)>,
    signatures: usize,
    errors: Vec<String>,
    clean_end: bool,
}

struct Control {
    store: Store,
    revision: Option<String>,
    source: std::path::PathBuf,
    cancel: CancellationToken,
    stop: CancellationToken,
    diagnostic: Arc<CloseState>,
}

async fn wire(peer: &mut TcpStream, codec: &Codec) -> Result<Option<(u16,Value)>, String> {
    let mut header = [0;4];
    let first = peer.read(&mut header[..1]).await.map_err(|error|error.to_string())?;
    if first == 0 { return Ok(None); }
    peer.read_exact(&mut header[1..]).await.map_err(|error|error.to_string())?;
    let size = u32::from_be_bytes(header) as usize;
    if !(2..=4096).contains(&size) { return Err("outbound fixture frame length".into()); }
    let mut bytes = vec![0;size];
    peer.read_exact(&mut bytes).await.map_err(|error|error.to_string())?;
    let command = u16::from_be_bytes(bytes[..2].try_into().unwrap());
    let fields = codec.schema.send.get(&command.to_string()).ok_or("unknown outbound command")?;
    let mut position = 0;
    let values = codec::decode_fields(fields,&bytes[2..],&mut position,0).map_err(|error|error.to_string())?;
    if position != size - 2 { return Err("outbound fixture body tail".into()); }
    Ok(Some((command,values)))
}

async fn serve(
    mut peer: TcpStream,
    spec: Spec,
    control: Control,
    started: std::time::Instant,
) -> PeerReport {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let mut report = PeerReport::default();
    loop {
        let incoming = tokio::time::timeout(WAIT,wire(&mut peer,&codec)).await;
        let (command, values) = match incoming {
            Ok(Ok(Some(value))) => value,
            Ok(Ok(None)) => { report.clean_end = true; break; }
            Ok(Err(error)) => { report.errors.push(error); break; }
            Err(_) => { report.errors.push("peer teardown deadline".into()); break; }
        };
        if command == 1197 {
            report.signatures += 1;
            continue;
        }
        report.requests.push((command,values.clone()));
        let now = NOW + i64::try_from(started.elapsed().as_secs()).unwrap();
        let mut response = match command {
            10400 => frame(10400,json!({"quest_list":[{
                "id":90024,"finish":spec.daily,"accept_time":NOW,
                "progress":[{
                    "id":1,"finish":u8::from(spec.daily>0),"target":0,"target_val":1,
                    "value":u32::from(spec.daily>0),"ext_data":[]
                }]
            }]})),
            10501 => {
                let mut bytes = frame(10501,json!({"volume":200,"open_times":2,"item_list":spec.rows}));
                if let Some(rows) = &spec.supplements {
                    bytes.extend(frame(10505,json!({"item_list":rows})));
                }
                bytes
            }
            10300 => frame(10302,json!({"lev":80,"coin":spec.coin,"gold":100,"red_gold":7})),
            1199 => frame(1199,json!({"time":now+spec.day_offset})),
            11079 => {
                let Some(root) = values["base_id"].as_u64().and_then(|id|u32::try_from(id).ok()) else {
                    report.errors.push("preview root missing".into()); break;
                };
                if values["num"].as_u64() != Some(1) {
                    report.errors.push("preview num was not one".into()); break;
                }
                let index = [40102,40202,40302,40402].iter().position(|id|*id==root);
                let Some(index) = index else { report.errors.push("non-root request".into()); break; };
                let ready = spec.ready == Some(root);
                frame(11079,json!({
                    "type":if ready {0}else{spec.statuses[index]},
                    "coin":if ready {spec.batch_coin}else{0},
                    "list":[{"bid":root,"num":if ready {spec.capacity}else{0}}]
                }))
            }
            _ => {
                report.errors.push(format!("forbidden/unexpected request {command}"));
                break;
            }
        };
        if command == spec.hook {
            let mutation = match spec.action {
                Action::Settings => control.store.save_task(
                    control.revision.as_deref(),"equipmake",json!({"dry_run":true}),
                ).map(|_|()),
                Action::Source => std::fs::read(&control.source)
                    .and_then(|mut bytes|{ bytes.push(b' '); std::fs::write(&control.source,bytes) })
                    .map_err(|error|error.to_string()),
                _ => Ok(()),
            };
            if let Err(error) = mutation { report.errors.push(error); break; }
            match spec.action {
                Action::Cancel => { control.cancel.cancel(); continue; }
                Action::Disconnect => {
                    control.diagnostic.owner_close(false);
                    control.stop.cancel();
                    continue;
                }
                Action::Timeout => continue,
                Action::Eof => {
                    if let Err(error) = peer.shutdown().await { report.errors.push(error.to_string()); }
                    report.clean_end = true;
                    break;
                }
                Action::Partial => {
                    response.truncate(5);
                    if let Err(error) = peer.write_all(&response).await { report.errors.push(error.to_string()); }
                    if let Err(error) = peer.shutdown().await { report.errors.push(error.to_string()); }
                    report.clean_end = true;
                    break;
                }
                Action::Role => {
                    let mut drift = frame(10301,json!({"rid":8,"srv_id":"ns_300","name":"Changed","lev":80}));
                    drift.extend(response);
                    response = drift;
                }
                Action::Wallet => {
                    let mut drift = frame(10305,json!({"assets":[{"label":1,"val":49999}]}));
                    drift.extend(response);
                    response = drift;
                }
                Action::Supplement => {
                    let mut drift = frame(10505,json!({"item_list":[item(3,40101,1)]}));
                    drift.extend(response);
                    response = drift;
                }
                Action::StalePreview => {
                    let mut drift = frame(11079,json!({"type":0,"coin":1056,"list":[{"bid":40102,"num":1}]}));
                    drift.extend(response);
                    response = drift;
                }
                _ => {}
            }
        }
        if let Err(error) = peer.write_all(&response).await {
            report.errors.push(error.to_string());
            break;
        }
    }
    report
}

struct Harness {
    settings: Settings,
    session: Session,
    cancel: CancellationToken,
    admission: EquipmentReadAdmission,
    actor: tokio::task::JoinHandle<()>,
    peer: tokio::task::JoinHandle<PeerReport>,
}

struct Run {
    result: Result<EquipmentObservation,Error>,
    current: Option<Result<(),NativeError>>,
    report: PeerReport,
    diagnostic: Option<CloseDiagnostic>,
    first_diagnostic: Option<CloseDiagnostic>,
    no_ledger: bool,
    source_unchanged: bool,
    actor_joined: bool,
    peer_joined: bool,
}

impl Harness {
    async fn start(row: Value, spec: Spec) -> Self {
        let settings = Settings::new(row);
        let started = std::time::Instant::now();
        let (session,mut actor,mut peer,scope,_) = close_diagnostic_tests::seeded_actor().await;
        actor.heartbeat_interval = Duration::from_secs(3600);
        if spec.prior_ready {
            peer.write_all(&frame(11079,json!({"type":0,"coin":1056,"list":[{"bid":40102,"num":1}]}))).await.unwrap();
            tokio::time::timeout(WAIT,actor.stream.readable()).await.unwrap().unwrap();
            actor.drain_scope_input().unwrap();
        }
        let admission = settings.read_admission(&session,&actor,&scope);
        let cancel = CancellationToken::new();
        let control = Control {
            store:settings.store.clone(),revision:settings.saved.revision.clone(),
            source:settings.source.path().join("task_params.json"),cancel:cancel.clone(),
            stop:session.stop.clone(),diagnostic:session.diagnostic.clone(),
        };
        let actor = tokio::spawn(actor.run());
        let peer = tokio::spawn(serve(peer,spec,control,started));
        Self { settings,session,cancel,admission,actor,peer }
    }

    async fn inspect(&self) -> Result<EquipmentObservation,Error> {
        self.session.inspect_lowest_equipment(self.admission.clone(),&self.cancel).await
    }

    async fn finish(mut self, result: Result<EquipmentObservation,Error>) -> Run {
        let current = result.as_ref().ok().map(|observation|observation.check_current(&self.session));
        let first_diagnostic = self.session.close_diagnostic();
        let closed = tokio::time::timeout(WAIT,self.session.close()).await.is_ok();
        if !closed { self.actor.abort(); }
        let actor_joined = match tokio::time::timeout(WAIT,&mut self.actor).await {
            Ok(result) => result.is_ok(),
            Err(_) => { self.actor.abort(); let _ = self.actor.await; false }
        };
        let (report,peer_joined) = match tokio::time::timeout(WAIT,&mut self.peer).await {
            Ok(Ok(report)) => (report,true),
            Ok(Err(error)) => (PeerReport { errors:vec![error.to_string()],..PeerReport::default() },false),
            Err(_) => {
                self.peer.abort();
                let _ = self.peer.await;
                (PeerReport { errors:vec!["peer cleanup timeout".into()],..PeerReport::default() },false)
            }
        };
        Run {
            result,current,report,diagnostic:self.session.close_diagnostic(),first_diagnostic,
            no_ledger:self.settings.no_ledger(),
            source_unchanged:std::fs::read(self.settings.source.path().join("task_params.json")).ok()
                == Some(self.settings.source_before),
            actor_joined:closed && actor_joined,peer_joined,
        }
    }
}

fn assert_cleanup(run: &Run) {
    assert!(run.actor_joined && run.peer_joined);
    assert!(run.report.clean_end);
    assert!(run.report.errors.is_empty(), "{:?}",run.report.errors);
    assert!(run.no_ledger);
    assert!(run.report.requests.iter().all(|(command,_)|[10400,10501,10300,1199,11079].contains(command)));
    assert!(!run.report.requests.iter().any(|(command,_)|[11080,11081,10406].contains(command)));
    if let Some(first) = &run.first_diagnostic { assert_eq!(Some(first),run.diagnostic.as_ref()); }
}

fn commands(run: &Run) -> Vec<u16> {
    run.report.requests.iter().map(|(command,_)|*command).collect()
}

fn readonly_evidence(observation: &crate::transport::EquipmentObservation) -> Value {
    let value = observation.evidence();
    assert_eq!(value["confirmedItems"],0);
    for key in ["allocationAuthority","mutationAuthorized","settlementAuthorized","anotherAttemptAuthorized"] {
        assert_eq!(value[key],false);
    }
    value
}

#[tokio::test]
async fn equipment_actor_ordered_native_read_seals_first_ready_root() {
    let harness = Harness::start(json!({}),Spec::default()).await;
    let cached = harness.session.observe_equipment(&harness.cancel).await;
    let result = harness.inspect().await;
    let same_actor = cached.as_ref().ok().zip(result.as_ref().ok())
        .map(|(before,after)|before.same_actor(after));
    let run = harness.finish(result).await;
    assert_cleanup(&run);
    assert!(cached.is_ok());
    assert_eq!(same_actor,Some(true));
    assert_eq!(run.current,Some(Ok(())));
    assert_eq!(commands(&run),vec![10400,10501,10300,1199,11079]);
    assert_eq!(run.report.signatures,4);
    assert_eq!(run.diagnostic.as_ref().unwrap().foreground_clocks_started,1);
    assert_eq!(run.diagnostic.as_ref().unwrap().heartbeat_clocks_started,0);
    assert!(run.source_unchanged);
    let evidence = readonly_evidence(run.result.as_ref().unwrap());
    assert_eq!(evidence["selectedRoot"],40102);
    assert_eq!(evidence["materialWitness"]["observedUnits"],3);
    assert_eq!(evidence["materialWitness"]["instances"].as_array().unwrap().len(),2);
    assert_eq!(evidence["originalAdmission"]["savedDryRun"],true);
    assert_eq!(evidence["confirmedItems"],0);
    assert_eq!(evidence["allocationAuthority"],false);
    assert_eq!(evidence["inventoryCompleteness"],"QuietWindowOnly");
}

#[tokio::test]
async fn equipment_actor_incomplete_materials_do_not_skip_or_fallback() {
    for rows in [vec![],vec![item(8,40201,99)],vec![item(1,40101,2)]] {
        let spec = Spec { rows,supplements:None,capacity:100,batch_coin:105600,..Spec::default() };
        let harness = Harness::start(json!({"dry_run":false}),spec).await;
        let result = harness.inspect().await;
        let run = harness.finish(result).await;
        assert_cleanup(&run);
        let evidence = run.result.unwrap().evidence();
        assert_eq!(evidence["selectedRoot"],40102);
        assert_eq!(evidence["materialWitness"]["observedSufficient"],false);
        assert_eq!(evidence["orderedRoots"].as_array().unwrap().len(),1);
        assert_eq!(evidence["orderedRoots"][0]["configuredSingleCoin"],1056);
        assert_eq!(evidence["orderedRoots"][0]["batchCoin"],105600);
        assert_eq!(run.report.requests.last().unwrap().1,json!({"base_id":40102,"num":1}));
    }
}

#[tokio::test]
async fn equipment_actor_saved_zero_dry_run_daily_and_explicit_root_remain_readonly() {
    for (row,spec,expected,root) in [
        (json!({"num":0}),Spec::default(),vec![],None),
        (json!({"times":0}),Spec::default(),vec![],None),
        (json!({"dry_run":false}),Spec { daily:1,..Spec::default() },vec![10400],None),
        (json!({"base_id":40302}),Spec { ready:Some(40302),..Spec::default() },
            vec![10400,10501,10300,1199,11079],Some(40302)),
        (json!({}),Spec { coin:1055,..Spec::default() },vec![10400,10501,10300,1199],None),
        (json!({}),Spec { coin:1056,..Spec::default() },vec![10400,10501,10300,1199,11079],Some(40102)),
    ] {
        let harness = Harness::start(row,spec).await;
        let result = harness.inspect().await;
        let run = harness.finish(result).await;
        assert_cleanup(&run);
        assert_eq!(commands(&run),expected);
        assert_eq!(run.current,Some(Ok(())));
        let evidence = run.result.unwrap().evidence();
        assert_eq!(evidence["selectedRoot"].as_u64(),root);
        assert_eq!(evidence["mutationAuthorized"],false);
        assert_eq!(evidence["settlementAuthorized"],false);
        assert!(run.source_unchanged);
    }
}

#[tokio::test]
async fn equipment_actor_four_nonready_queries_keep_raw_statuses() {
    let spec = Spec { ready:None,statuses:vec![1,2,3,0],rows:vec![],supplements:None,..Spec::default() };
    let harness = Harness::start(json!({}),spec).await;
    let result = harness.inspect().await;
    let run = harness.finish(result).await;
    assert_cleanup(&run);
    let roots = run.report.requests.iter().filter(|(command,_)|*command==11079)
        .map(|(_,value)|value["base_id"].as_u64().unwrap()).collect::<Vec<_>>();
    assert_eq!(roots,vec![40102,40202,40302,40402]);
    let evidence = run.result.unwrap().evidence();
    assert!(evidence["selectedRoot"].is_null());
    assert_eq!(evidence["orderedRoots"].as_array().unwrap().iter()
        .map(|reply|reply["nativeType"].as_u64().unwrap()).collect::<Vec<_>>(),vec![1,2,3,0]);
}

#[tokio::test]
async fn equipment_actor_prior_ready_reply_and_interleaved_drift_never_bind() {
    let spec = Spec { prior_ready:true,ready:None,..Spec::default() };
    let harness = Harness::start(json!({}),spec).await;
    let result = harness.inspect().await;
    let run = harness.finish(result).await;
    assert_cleanup(&run);
    assert_eq!(run.report.requests.iter().filter(|(command,_)|*command==11079).count(),4);
    assert!(run.result.unwrap().evidence()["selectedRoot"].is_null());
    for (action,hook) in [(Action::StalePreview,10400),(Action::Supplement,11079),(Action::Wallet,11079)] {
        let spec = Spec { action,hook,..Spec::default() };
        let harness = Harness::start(json!({}),spec).await;
        let result = harness.inspect().await;
        let run = harness.finish(result).await;
        assert_cleanup(&run);
        assert!(run.result.is_err());
        assert_eq!(run.result.unwrap_err().outcome,Outcome::UnconfirmedRead);
        assert_eq!(run.report.requests.iter().filter(|(command,_)|*command==11079).count(),
            usize::from(hook==11079));
    }
}

#[tokio::test]
async fn equipment_actor_foreign_pair_same_nonce_cursor_and_content_is_refused() {
    let (session_a,mut actor_a,mut peer_a,_,_) = close_diagnostic_tests::seeded_actor().await;
    let (mut session_b,mut actor_b,mut peer_b,_,_) = close_diagnostic_tests::seeded_actor().await;
    let nonce = session_a.scope_nonce();
    session_b.session_nonce = nonce;
    actor_b.session_nonce = nonce;
    actor_b.coins = crate::assets::CoinTracker::new(nonce);
    actor_b.wallet = crate::assets::WalletTracker::new(nonce);
    actor_b.equipment = EquipmentActorState::new(nonce);
    let original = actor_b.cache.iter().cloned().collect::<Vec<_>>();
    for packet in original { actor_b.remember(packet).unwrap(); }
    let cancel = CancellationToken::new();
    let first = actor_a.equipment_current(&cancel).await;
    let second = actor_b.equipment_current(&cancel).await;
    let comparison = match (&first,&second) {
        (Ok(first),Ok(second)) => Some((
            first.evidence()==second.evidence(),first.same_actor(second),
            first.check_current(&session_b),second.check_current(&session_a),
        )),
        _ => None,
    };
    let shut_a = actor_a.stream.shutdown().await;
    let shut_b = actor_b.stream.shutdown().await;
    let mut byte_a = [0];
    let mut byte_b = [0];
    let eof_a = tokio::time::timeout(WAIT,peer_a.read(&mut byte_a)).await;
    let eof_b = tokio::time::timeout(WAIT,peer_b.read(&mut byte_b)).await;
    drop(actor_a);
    drop(actor_b);
    session_a.close().await;
    session_b.close().await;
    assert!(shut_a.is_ok() && shut_b.is_ok());
    assert!(matches!(eof_a,Ok(Ok(0))) && matches!(eof_b,Ok(Ok(0))));
    assert!(first.is_ok() && second.is_ok());
    assert_eq!(comparison,Some((true,false,Err(NativeError::Foreign),Err(NativeError::Foreign))));
}

#[tokio::test]
async fn equipment_actor_wallet_role_day_settings_and_source_drift_invalidate() {
    for (action,hook,day_offset) in [
        (Action::Role,11079,0),(Action::Wallet,11079,0),
        (Action::Settings,10400,0),(Action::Source,10400,0),(Action::None,0,86400),
    ] {
        let spec = Spec { action,hook,day_offset,..Spec::default() };
        let harness = Harness::start(json!({"dry_run":false}),spec).await;
        let result = harness.inspect().await;
        let run = harness.finish(result).await;
        assert_cleanup(&run);
        assert!(run.result.is_err());
        assert_eq!(run.result.unwrap_err().outcome,Outcome::UnconfirmedRead);
        assert!(run.report.requests.iter().filter(|(command,_)|*command==11079).count() <= 1);
    }
    for source in [false,true] {
        let harness = Harness::start(json!({}),Spec::default()).await;
        let result = harness.inspect().await;
        if source {
            let mut bytes = harness.settings.source_before.clone();
            bytes.push(b' ');
            std::fs::write(harness.settings.source.path().join("task_params.json"),bytes).unwrap();
        } else {
            harness.settings.store.save_task(
                harness.settings.saved.revision.as_deref(),"equipmake",json!({"dry_run":false}),
            ).unwrap();
        }
        let run = harness.finish(result).await;
        assert_cleanup(&run);
        assert_eq!(run.current,Some(Err(NativeError::Settings)));
    }
}

#[tokio::test]
async fn equipment_actor_prequeue_queued_midread_and_postcapture_cancel_do_not_fallback() {
    let harness = Harness::start(json!({}),Spec::default()).await;
    harness.cancel.cancel();
    let result = harness.inspect().await;
    let run = harness.finish(result).await;
    assert_cleanup(&run);
    assert_eq!(commands(&run),Vec::<u16>::new());
    assert_eq!(run.result.unwrap_err(),Error::before(Cause::Cancelled));
    let spec = Spec { hook:11079,action:Action::Cancel,..Spec::default() };
    let harness = Harness::start(json!({}),spec).await;
    let result = harness.inspect().await;
    let run = harness.finish(result).await;
    assert_cleanup(&run);
    assert_eq!(run.result.as_ref().unwrap_err(),&Error::after(Cause::Cancelled,Effect::ReadOnly));
    assert_eq!(commands(&run),vec![10400,10501,10300,1199,11079]);
    let harness = Harness::start(json!({}),Spec::default()).await;
    let result = harness.inspect().await;
    harness.cancel.cancel();
    let run = harness.finish(result).await;
    assert_cleanup(&run);
    assert_eq!(run.current,Some(Err(NativeError::Invalidated)));

    let settings = Settings::new(json!({}));
    let (session,actor,peer,scope,_) = close_diagnostic_tests::seeded_actor().await;
    let admission = settings.read_admission(&session,&actor,&scope);
    let cancel = CancellationToken::new();
    let (reply,receive) = oneshot::channel();
    session.messages.send(Message::EquipmentObservation(EquipmentMessage {
        query:Query::Inspect(Box::new(admission.clone())),cancel:cancel.clone(),reply,
    })).await.unwrap();
    cancel.cancel();
    let actor = tokio::spawn(actor.run());
    let control = Control {
        store:settings.store.clone(),revision:settings.saved.revision.clone(),
        source:settings.source.path().join("task_params.json"),
        cancel:cancel.clone(),stop:session.stop.clone(),diagnostic:session.diagnostic.clone(),
    };
    let peer = tokio::spawn(serve(peer,Spec::default(),control,std::time::Instant::now()));
    let received = tokio::time::timeout(WAIT,receive).await;
    let result = received.as_ref().ok().and_then(|result|result.as_ref().ok())
        .cloned().unwrap_or_else(||Err(Error::before(Cause::Timeout)));
    let harness = Harness { settings,session,cancel,admission,actor,peer };
    let run = harness.finish(result).await;
    assert_cleanup(&run);
    assert!(commands(&run).is_empty());
    assert_eq!(received.unwrap().unwrap().unwrap_err(),Error::before(Cause::Cancelled));
}

#[tokio::test]
async fn equipment_actor_partial_eof_timeout_and_disconnect_keep_read_outcomes() {
    for action in [Action::Eof,Action::Partial,Action::Timeout,Action::Disconnect] {
        let spec = Spec { hook:11079,action,..Spec::default() };
        let harness = Harness::start(json!({}),spec).await;
        let result = harness.inspect().await;
        let run = harness.finish(result).await;
        assert_cleanup(&run);
        let error = run.result.as_ref().unwrap_err();
        assert_eq!(error.outcome,Outcome::UnconfirmedRead);
        assert_eq!(error.cause,match action {
            Action::Timeout => Cause::Timeout,
            Action::Disconnect => Cause::Cancelled,
            _ => Cause::Disconnected,
        });
        assert_eq!(commands(&run),vec![10400,10501,10300,1199,11079]);
        let diagnostic = run.diagnostic.unwrap();
        assert_eq!(diagnostic.command,Some(11079));
        assert_eq!(diagnostic.expected,Some(11079));
        assert_eq!(diagnostic.effect,Some("readOnly"));
        if action == Action::Partial {
            assert_eq!(diagnostic.reason,CloseReason::PeerEof);
            assert_eq!(diagnostic.wire_fault.unwrap().buffered_bytes,5);
        }
        if action == Action::Eof { assert_eq!(diagnostic.reason,CloseReason::PeerEof); }
        if action == Action::Timeout { assert_eq!(diagnostic.reason,CloseReason::Timeout); }
        assert_eq!(diagnostic.heartbeat_clocks_started,0);
    }
    let (session,mut actor,mut peer,_,_) = close_diagnostic_tests::seeded_actor().await;
    let cancel = CancellationToken::new();
    let before = actor.equipment_current(&cancel).await;
    let partial = frame(10505,json!({"item_list":[]}));
    let sent = peer.write_all(&partial[..5]).await;
    let readable = tokio::time::timeout(WAIT,actor.stream.readable()).await;
    let result = actor.equipment_current(&cancel).await;
    let old_current = before.as_ref().ok().map(|view|view.check_current(&session));
    let shutdown = actor.stream.shutdown().await;
    let mut byte = [0];
    let eof = tokio::time::timeout(WAIT,peer.read(&mut byte)).await;
    drop(actor);
    let closed = tokio::time::timeout(WAIT,session.close()).await;
    assert!(sent.is_ok() && matches!(readable,Ok(Ok(()))));
    assert!(shutdown.is_ok() && matches!(eof,Ok(Ok(0))) && closed.is_ok());
    assert_eq!(result.unwrap_err(),Error::before(Cause::ScopeChanged));
    assert_eq!(old_current,Some(Err(NativeError::Invalidated)));
}

#[cfg(test)]
#[path = "equipment_actor_clock10102_tests.rs"]
#[rustfmt::skip]
mod clock10102_tests;
