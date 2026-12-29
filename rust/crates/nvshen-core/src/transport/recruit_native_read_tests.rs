//! Authored local native regressions. No fixture connects beyond127.0.0.1.
#[path="recruit_startup_parts_tests.rs"]
mod startup_parts;
use super::*;
use crate::{
    accounts::{Binding, NewAccount, Store as AccountStore},
    codec::{self, Field},
    economic_callers::ExecutionAdmission,
    login::{
        service::recruit_read_admission::{fixture::Authority, Purpose},
        Channel,
    },
    settings::Store,
};
use std::{fs, path::PathBuf};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const NOW: u32 = 1793621877;
const WAIT: Duration = Duration::from_secs(12);

#[derive(Clone, Debug)]
struct AggregateHistoryLimit {
    bytes: usize,
    frames: usize,
    rejected_frame_bytes: usize,
}

impl AggregateHistoryLimit {
    fn outbound(&mut self, wire: &[u8]) {
        self.bytes = self.bytes.checked_add(wire.len()).unwrap();
        assert!(
            self.bytes <= MAX_BYTES,
            "aggregate fixture must fail on an incoming frame"
        );
    }
    fn reply(&mut self, bytes: &[u8]) -> bool {
        let mut remaining = bytes;
        while !remaining.is_empty() {
            assert!(remaining.len() >= 4);
            let size = u32::from_be_bytes(remaining[..4].try_into().unwrap()) as usize;
            let framed_bytes = size.checked_add(4).unwrap();
            assert!((2..=MAX_BODY + 2).contains(&size));
            assert!(framed_bytes <= remaining.len());
            if self.bytes.checked_add(framed_bytes).unwrap() > MAX_BYTES {
                self.rejected_frame_bytes = framed_bytes;
                return true;
            }
            self.bytes += framed_bytes;
            self.frames += 1;
            remaining = &remaining[framed_bytes..];
        }
        false
    }
}

// Only the first World uses a raw startup-part boundary. The later World
// requests belong to the unchanged quiet protection passes. Bag keeps its
// ordinary collector; the aggregate fixture never injects into that collector.
fn history_quiet_read(index:usize,read:&Read)->bool {
    !matches!(read,Read::Bag|Read::Campaign|Read::Pools|Read::Daily)
        && !(index==2&&*read==Read::World)
}

impl RecruitBefore {
    pub(crate) fn original_clock_for_next_fixture_binding(&self) -> &NativeTime {
        &self.0.clock
    }
}

fn defaults(fields: &[Field]) -> Value {
    fields
        .iter()
        .map(|field| {
            (
                field.name.clone(),
                match field.kind.as_str() {
                    "array" => json!([]),
                    "string" => json!(""),
                    _ => json!(0),
                },
            )
        })
        .collect()
}
fn native_data(command: u16, patch: Value) -> Value {
    let codec = Codec::bundled().unwrap();
    let mut value = defaults(&codec.schema.recv[&command.to_string()]);
    value
        .as_object_mut()
        .unwrap()
        .extend(patch.as_object().unwrap().clone());
    value
}
fn frame(command: u16, patch: Value) -> Vec<u8> {
    let codec = Codec::bundled().unwrap();
    let body = codec::encode_fields(
        &codec.schema.recv[&command.to_string()],
        &native_data(command, patch),
        0,
    )
    .unwrap();
    codec::frame(command, &body).unwrap()
}
fn owned_row(command: u16, id: u32) -> Value {
    let codec = Codec::bundled().unwrap();
    let fields = &codec.schema.recv[&command.to_string()]
        .iter()
        .find(|field| field.name == "partners")
        .unwrap()
        .fields;
    let mut row = defaults(fields);
    row["partner_id"] = json!(id);
    if command == 11025 {
        row["bid"] = json!(10101);
        row["star"] = json!(1);
        row["lev"] = json!(1);
    }
    row
}
fn ordinary(id: u32, bid: u32, quantity: u32) -> Value {
    let codec = Codec::bundled().unwrap();
    let fields = &codec.schema.recv["10500"]
        .iter()
        .find(|field| field.name == "item_list")
        .unwrap()
        .fields;
    let mut row = defaults(fields);
    row["id"] = json!(id);
    row["base_id"] = json!(bid);
    row["quantity"] = json!(quantity);
    row
}
fn pools() -> Value {
    json!({"recruit_list":([100,200,300].iter().map(|id|json!({"group_id":id,
        "draw_list":[{"times":1,"kv_list":[{"key":4,"val":1,"str_val":""},
            {"key":5,"val":NOW+100,"str_val":""}]}]})).collect::<Vec<_>>())})
}
fn daily() -> Value {
    json!({"quest_list":[{"id":90003,"finish":0,"accept_time":NOW,"progress":[
        {"id":1,"finish":0,"target":0,"target_val":3,"value":2,"ext_data":[]}]}]})
}
fn ordered(command: u16) -> Value {
    let codec = Codec::bundled().unwrap();
    let fields = &codec.schema.recv[&command.to_string()]
        .iter()
        .find(|field| field.name == "formations")
        .unwrap()
        .fields;
    json!((1..=2)
        .map(|id| {
            let mut row = defaults(fields);
            row["order"] = json!(id);
            row["formation_type"] = json!(1);
            row["pos_info"] = json!([{"pos":6,"id":id}]);
            row["hallows_id"] = json!(0);
            if command == 25605 {
                row["is_hidden"] = json!(1);
            }
            row
        })
        .collect::<Vec<_>>())
}
fn logical_plan(personal: u16, world: u16, purpose: Purpose) -> Vec<Read> {
    let mut reads = vec![
        Read::Clock,
        Read::Initial,
        Read::World,
        Read::Campaign,
        Read::Pools,
    ];
    if purpose == Purpose::Daily {
        reads.push(Read::Daily);
    }
    reads.extend([Read::Bag, Read::Clock]);
    for pass in 0..2 {
        reads.extend([
            Read::Initial,
            Read::World,
            Read::Base,
            Read::Detail(vec![1, 2]),
            Read::Main,
        ]);
        if personal >= 90 && world >= 90 {
            reads.extend([Read::EliteNormal, Read::EliteKing]);
        }
        if personal >= 105 && world >= 110 {
            reads.extend([Read::Clock, Read::Cross, Read::Peak]);
        }
        reads.extend([Read::Resonance, Read::Love, Read::Clock]);
        assert!(pass < 2);
    }
    reads
}
fn plan(personal: u16, world: u16, purpose: Purpose) -> Vec<Read> {
    // Only the first role/wallet pair is requested on the socket. Subsequent
    // protection passes consume the same actor's updated session pair.
    logical_plan(personal,world,purpose).into_iter().enumerate()
        .filter_map(|(i,read)| (read!=Read::Initial || i==1).then_some(read)).collect()
}

#[derive(Clone, Copy, Debug)]
enum Fault {
    None,
    DetailOnlyChange,
    ForeignDetail,
    MissingDetail,
    DuplicateDetail,
    DuplicateBase,
    PartialFinal,
    EarlySupplement,
    DuplicateBag,
    MalformedTail,
    WrongRole,
    MissingWorld,
    Ack(u16),
    SourceReplace(usize),
    AccountReplace(usize),
    Finish(usize),
    Cancel(usize),
    ClockRollback,
    ClockDay,
    ClockDrainPair,
    Eof,
    HistoryOverflow,
    ManyRoster,
    GroupsOverflow,
    HeaderConflict,
    PartialMiddle,
    CampaignBelow,
    MissingCampaign,
    MissingProtection,
    DuplicateFixed,
    StartupDuplicate120,
    GuiSave(usize),
    HistoryBytes,
    StartupHistoryBurst,
    LateNotification(u16),
}

struct Fixture {
    actor: Actor,
    peer: TcpStream,
    authority: Authority,
    source: PathBuf,
    accounts: PathBuf,
    settings: Store,
    root: tempfile::TempDir,
    native_started: Instant,
    purpose: Purpose,
}
impl Fixture {
    async fn new(purpose: Purpose) -> Self {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("legacy");
        fs::create_dir(&source).unwrap();
        fs::write(
            source.join("task_params.json"),
            serde_json::to_vec(&json!({"recruit":{
                "high_times":1,"normal_times":2,"friend_times":0,"allow_gold":false,"dry_run":true
            }}))
            .unwrap(),
        )
        .unwrap();
        let settings = Store::new(root.path().join("settings.protected"));
        let saved = settings.import_folder(None, &source).unwrap();
        let execution = ExecutionAdmission::load(
            &settings,
            saved.revision.as_deref(),
            &root.path().join("free-rewards-v1.sqlite3"),
        )
        .unwrap();
        let account_directory = root.path().join("accounts");
        fs::create_dir(&account_directory).unwrap();
        let accounts = account_directory.join("accounts.protected");
        let account_store = AccountStore::new(accounts.clone());
        let mut new = NewAccount::temporary(
            "recruit71".into(),
            "synthetic-password".into(),
            Channel::Gjx,
        );
        new.binding = Some(Binding {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
        });
        let saved = account_store.add(None, new).unwrap();
        let id = saved.accounts[0].id.clone();
        let guard = account_store
            .select_batch(saved.revision.as_deref(), std::slice::from_ref(&id))
            .unwrap()
            .guard_for(&id)
            .unwrap()
            .unwrap();
        //This existing helper creates actual TcpListener/TcpStream/Codec/Actor custody.
        let (session, mut actor, peer, scope, _) =
            super::super::close_diagnostic_tests::seeded_actor().await;
        actor.heartbeat_interval = Duration::from_secs(600);
        let native_started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
        let clock = actor
            .native_clock
            .as_ref()
            .unwrap()
            .observation(session.scope_nonce())
            .unwrap();
        let authority = Authority::selected(
            &root.path().join("leases"),
            session,
            scope,
            clock,
            Constraints::role_day(),
            execution,
            guard,
            purpose,
        )
        .await;
        Self {
            actor,
            peer,
            authority,
            source,
            accounts,
            settings,
            root,
            native_started,
            purpose,
        }
    }
    async fn run(
        &mut self,
        personal: u16,
        world: u16,
        fault: Fault,
    ) -> (Result<RecruitBefore, Error>, Vec<Read>) {
        let cancel = CancellationToken::new();
        let queued = self.authority.read(&cancel);
        let (completed, completion) = oneshot::channel();
        let history_limit = Arc::new(std::sync::Mutex::new(None));
        let actor = async {
            let Some(Message::RecruitRead(message)) = self.actor.receiver.recv().await else {
                panic!("queued RecruitRead missing")
            };
            let fatal = self.actor.recruit_read_message(*message).await;
            eprintln!("[recruit112-done] fault={fault:?} fatal={fatal} cursor={} last_read={:?} cause={:?} bytes={} elapsed_ms={}",
                self.actor.sequence, self.actor.recruit_reads.collection.as_ref().and_then(|collection| collection.sends.last()).map(|send| &send.read),
                self.actor.recruit_reads.collection.as_ref().and_then(|collection| collection.failure),
                self.actor.recruit_reads.collection.as_ref().map_or(0, |collection| collection.bytes),
                self.actor.recruit_reads.collection.as_ref().map_or(0, |collection| collection.began.elapsed().as_millis()));
            let _ = completed.send(fatal);
        };
        let server = serve_with_native_completion(
            &mut self.peer,
            &self.authority,
            &self.settings,
            self.source.clone(),
            self.accounts.clone(),
            self.native_started,
            self.purpose,
            personal,
            world,
            fault,
            None,
            matches!(fault, Fault::DetailOnlyChange | Fault::HistoryBytes | Fault::StartupHistoryBurst).then_some(completion),
            matches!(fault, Fault::HistoryBytes).then_some(history_limit.clone()),
        );
        let (result, (), seen) = tokio::join!(queued, actor, server);
        if matches!(fault, Fault::HistoryBytes) {
            let expected = history_limit
                .lock()
                .unwrap()
                .clone()
                .expect("aggregate boundary must be reached");
            let collection = self.actor.recruit_reads.collection.as_ref().unwrap();
            assert_eq!(collection.bytes, expected.bytes);
            assert_eq!(collection.frames.len(), expected.frames);
            assert_eq!(collection.failure, Some(Cause::ScopeChanged));
            assert_eq!(
                self.actor.sequence,
                collection.first + expected.frames as u64 + 1
            );
            assert!(expected.bytes <= MAX_BYTES);
            assert!(expected.bytes + expected.rejected_frame_bytes > MAX_BYTES);
            assert!(collection.began.elapsed() < Duration::from_secs(60));
        }
        self.no_writes();
        (result, seen)
    }
    fn no_writes(&self) {
        if let Some(collection) = &self.actor.recruit_reads.collection {
            for send in &collection.sends {
                assert!(matches!(
                    send.read.command(),
                    1199 | 10300
                        | 10905
                        | 13000
                        | 23200
                        | 23204
                        | 10400
                        | 10500
                        | 11025
                        | 11026
                        | 11213
                        | 24920
                        | 25605
                        | 27726
                        | 26425
                        | 10353
                ));
                assert!(!matches!(
                    send.read.command(),
                    23201 | 11075 | 11076 | 11015
                ));
            }
        }
        for name in ["diamond_spending.sqlite3", "free-rewards-v1.sqlite3"] {
            assert!(!self.root.path().join(name).exists());
            assert!(!self.source.join(name).exists());
        }
    }
    async fn push(&mut self, bytes: Vec<u8>) {
        let input = self.actor.stonedun_reads.input_counter();
        let read = stonedun_native_read::read_observed_packet(
            &mut self.actor.stream,
            &mut self.actor.buffer,
            &self.actor.codec,
            &mut self.actor.sequence,
            &input,
        );
        let (sent, packet) = tokio::join!(self.peer.write_all(&bytes), read);
        sent.unwrap();
        self.actor.remember(packet.unwrap()).unwrap();
    }
}

fn equal_replace(path: &std::path::Path) {
    let bytes = fs::read(path).unwrap();
    let retained = path.with_extension("original71");
    fs::rename(path, &retained).unwrap();
    fs::write(path, bytes).unwrap();
    assert!(retained.exists());
}
fn call_life(cancel: &CancellationToken) -> (CallLife, ReplyLife) {
    let live = Arc::new(AtomicBool::new(true));
    (
        CallLife {
            cancel: cancel.clone(),
            reply_live: live.clone(),
            cleanup_mutated:Arc::new(AtomicBool::new(false)),
            cleanup_results180:None,
            cleanup_uncertain180:None,
            attempts193:None,
        },
        ReplyLife(live),
    )
}
async fn request(peer: &mut TcpStream, expected: &Read) {
    request_wire(peer, expected).await;
}
async fn request_wire(peer: &mut TcpStream, expected: &Read) -> Vec<u8> {
    let codec = Codec::bundled().unwrap();
    let mut signature = false;
    let mut wire = Vec::new();
    loop {
        let size = tokio::time::timeout(WAIT, peer.read_u32())
            .await
            .unwrap()
            .unwrap() as usize;
        assert!((2..=1024 * 1024).contains(&size));
        let command = peer.read_u16().await.unwrap();
        let mut body = vec![0; size - 2];
        peer.read_exact(&mut body).await.unwrap();
        wire.extend_from_slice(&(u32::try_from(size).unwrap()).to_be_bytes());
        wire.extend_from_slice(&command.to_be_bytes());
        wire.extend_from_slice(&body);
        if command == 1197 {
            assert!(!signature);
            signature = true;
            let mut used = 0;
            codec::decode_fields(&codec.schema.send["1197"], &body, &mut used, 0).unwrap();
            assert_eq!(used, body.len());
            continue;
        }
        assert_eq!(command, expected.command());
        assert_eq!(signature, needs_signature(command));
        assert_eq!(body, codec.encode(command, &expected.body()).unwrap());
        assert!(!matches!(command, 23201 | 11075 | 11076 | 11015));
        return wire;
    }
}

fn no_ready_request_bytes(peer: &TcpStream) -> std::io::Result<bool> {
    use std::os::windows::io::AsRawSocket;
    #[link(name = "Ws2_32")]
    extern "system" {
        #[link_name = "recv"]
        fn peek_receive(socket: usize, buffer: *mut u8, length: i32, flags: i32) -> i32;
        #[link_name = "WSAGetLastError"]
        fn last_socket_error() -> i32;
    }
    let mut byte = [0; 1];
    let received = unsafe { peek_receive(peer.as_raw_socket() as usize, byte.as_mut_ptr(), 1, 2) };
    if received >= 0 {
        return Ok(false);
    }
    let error = unsafe { last_socket_error() };
    if error == 10035 {
        Ok(true)
    } else {
        Err(std::io::Error::from_raw_os_error(error))
    }
}

async fn serve(
    peer: &mut TcpStream,
    authority: &Authority,
    settings: &Store,
    source: PathBuf,
    accounts: PathBuf,
    started: Instant,
    purpose: Purpose,
    personal: u16,
    world: u16,
    fault: Fault,
    mut drop_at: Option<(usize, oneshot::Sender<()>)>,
) -> Vec<Read> {
    serve_with_native_completion(
        peer,
        authority,
        settings,
        source,
        accounts,
        started,
        purpose,
        personal,
        world,
        fault,
        drop_at.take(),
        None,
        None,
    )
    .await
}

async fn serve_with_native_completion(
    peer: &mut TcpStream,
    authority: &Authority,
    settings: &Store,
    source: PathBuf,
    accounts: PathBuf,
    started: Instant,
    purpose: Purpose,
    personal: u16,
    world: u16,
    fault: Fault,
    mut drop_at: Option<(usize, oneshot::Sender<()>)>,
    mut completion: Option<oneshot::Receiver<bool>>,
    history_limit: Option<Arc<std::sync::Mutex<Option<AggregateHistoryLimit>>>>,
) -> Vec<Read> {
    let mut order = plan(personal, world, purpose);
    if matches!(fault, Fault::ManyRoster) {
        order = order
            .into_iter()
            .flat_map(|read| match read {
                Read::Detail(_) => vec![Read::Detail((1..=151).collect()), Read::Detail(vec![152])],
                read => vec![read],
            })
            .collect();
    }
    let mut seen = Vec::new();
    let mut details = 0;
    let history_push = matches!(fault, Fault::HistoryBytes)
        .then(|| frame(12741, json!({"msg":"x".repeat(65535)})));
    let history_pushes_per_quiet=history_push.as_ref().map_or(0,|push| {
        let quiet_reads=order.iter().enumerate().filter(|(index,read)|history_quiet_read(*index,read)).count();
        assert!(quiet_reads>0);
        // Enough actual full frames to cross the unchanged16MiB ceiling even
        // without counting normal responses/outbound bytes. Spread them over
        // the original quiet reads so no startup raw-boundary budget intervenes.
        let required_pushes=MAX_BYTES/push.len()+1;
        (required_pushes+quiet_reads-1)/quiet_reads
    });
    let mut history_budget = AggregateHistoryLimit {
        bytes: 0,
        frames: 0,
        rejected_frame_bytes: 0,
    };
    for (index, read) in order.iter().enumerate() {
        if matches!(fault, Fault::DetailOnlyChange) && completion.is_some() && details == 2 && seen.last() == Some(&Read::Love) {
            assert!(matches!(fault, Fault::DetailOnlyChange));
            let completed = completion.take().unwrap();
            assert!(tokio::time::timeout(WAIT, completed)
                .await
                .unwrap()
                .expect("original Actor must report its terminal read outcome"));
            assert!(no_ready_request_bytes(peer).unwrap());
            return seen;
        }
        eprintln!("[recruit112-next] fault={fault:?} index={index} expected={read:?}");
        let outbound = request_wire(peer, read).await;
        if history_push.is_some() {
            history_budget.outbound(&outbound);
        }
        let response_started = Instant::now();
        seen.push(read.clone());
        match fault {
            Fault::SourceReplace(at) if at == index => {
                equal_replace(&source.join("task_params.json"))
            }
            Fault::AccountReplace(at) if at == index => equal_replace(&accounts),
            Fault::Finish(at) if at == index => authority.finish(),
            Fault::Cancel(at) if at == index => authority.cancel(),
            Fault::GuiSave(at) if at == index => {
                let snapshot = settings.snapshot().unwrap();
                settings
                    .save_task(
                        snapshot.revision.as_deref(),
                        "recruit",
                        json!({"high_times":2}),
                    )
                    .unwrap();
            }
            Fault::Eof => {
                peer.shutdown().await.unwrap();
                return seen;
            }
            _ => {}
        }
        if matches!(fault, Fault::MissingWorld) && *read == Read::World {
            return seen;
        }
        if matches!(fault, Fault::MissingCampaign) && *read == Read::Campaign {
            return seen;
        }
        if matches!(fault, Fault::MissingProtection) && *read == Read::Cross {
            return seen;
        }
        let mut bytes = match read {
            Read::Clock => frame(1199, json!({"time":NOW+started.elapsed().as_secs() as u32})),
            Read::Initial => {
                let mut bytes = frame(
                    10301,
                    json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":personal}),
                );
                bytes.extend(frame(
                    10302,
                    json!({"lev":personal,"gold":10000,"red_gold":5,"coin":5000,
                    "activity":1,"friend_point":200,"recruit_hero":999,"recruithigh_hero":888}),
                ));
                bytes
            }
            Read::World => frame(10905, json!({"world_lev":world})),
            Read::Campaign => frame(
                13000,
                json!({"max_dun_id":if matches!(fault,Fault::CampaignBelow) {10019} else {10020}}),
            ),
            Read::Pools => frame(23200, pools()),
            Read::Groups => frame(23204, json!({"recruit_group":[]})),
            Read::Daily => frame(10400, daily()),
            Read::Bag => {
                let mut bytes = frame(
                    10500,
                    json!({"volume":100,"open_times":0,
                    "item_list":[ordinary(100,10401,3),ordinary(101,10403,4)]}),
                );
                bytes.extend(frame(10504, json!({"item_list":[ordinary(102,10409,5)]})));
                bytes
            }
            Read::Base => {
                let count = if matches!(fault, Fault::ManyRoster) {
                    152
                } else {
                    2
                };
                let middle = count / 2;
                let mut bytes = frame(
                    11025,
                    json!({"num":count+8,"sort_type":0,
                    "partners":(1..=middle).map(|id|owned_row(11025,id)).collect::<Vec<_>>()}),
                );
                bytes.extend(frame(11025,json!({"num":if matches!(fault,Fault::HeaderConflict) {count+9} else {count+8},
                    "sort_type":1,"partners":(middle+1..=count).map(|id|owned_row(11025,id)).collect::<Vec<_>>()})));
                bytes
            }
            Read::Detail(ids) => {
                details += 1;
                let mut rows = ids
                    .iter()
                    .map(|id| owned_row(11026, *id))
                    .collect::<Vec<_>>();
                if matches!(fault, Fault::DetailOnlyChange) && details == 2 {
                    rows[0]["atk"] = json!(99);
                }
                if matches!(fault, Fault::ForeignDetail) {
                    rows[0]["partner_id"] = json!(999);
                }
                if matches!(fault, Fault::MissingDetail) {
                    rows.pop();
                }
                frame(11026, json!({"partners":rows}))
            }
            Read::Main => frame(
                11213,
                json!({"info":([0,1,28].iter().map(|mode|json!({
                "type":mode,"formation_type":1,"pos_info":[{"pos":6,"id":1}],"hallows_id":0
            })).collect::<Vec<_>>())}),
            ),
            Read::EliteNormal => frame(24920, json!({"type":1,"formations":ordered(24920)})),
            Read::EliteKing => frame(24920, json!({"type":2,"formations":ordered(24920)})),
            Read::Cross => frame(25605, json!({"type":2,"formations":ordered(25605)})),
            Read::Peak => frame(27726, json!({"formations":ordered(27726)})),
            Read::Resonance => frame(26425, json!({"con_list":[],"res_list":[]})),
            Read::Love => frame(
                10353,
                json!({"partnerlist":[{"partnerid":10501,"cur_unlock_point":10000,
                "bind_list":[{"bind_pos":1,"bind_id":2}]}]}),
            ),
        };
        let mut stop = false;
        if *read == Read::Base && matches!(fault, Fault::DuplicateBase) {
            bytes.extend(frame(
                11025,
                json!({"num":10,"partners":[owned_row(11025,1)]}),
            ));
            stop = true;
        }
        if *read == Read::Base && matches!(fault, Fault::GroupsOverflow) {
            for _ in 0..MAX_GROUPS {
                bytes.extend(frame(11025, json!({"num":10,"partners":[]})));
            }
            stop = true;
        }
        if *read == Read::Base && matches!(fault, Fault::HeaderConflict) {
            stop = true;
        }
        if *read == Read::Pools && matches!(fault, Fault::PartialMiddle) {
            bytes.extend([0, 0, 0]);
            stop = true;
        }
        if *read == Read::World && matches!(fault, Fault::DuplicateFixed) {
            bytes.extend(frame(10905, json!({"world_lev":world})));
            stop = true;
        }
        if matches!(read, Read::Detail(_)) && matches!(fault, Fault::DuplicateDetail) {
            bytes.extend(frame(11026, json!({"partners":[]})));
            stop = true;
        }
        if *read == Read::Bag {
            match fault {
                Fault::EarlySupplement => {
                    bytes = frame(10504, json!({"item_list":[]}));
                    stop = true;
                }
                Fault::DuplicateBag => {
                    bytes.extend(frame(10500, json!({"volume":100,"item_list":[]})));
                    stop = true;
                }
                _ => {}
            }
        }
        if index == 0 {
            match fault {
                Fault::MalformedTail => {
                    bytes = codec::frame(1199, &[0, 0, 0, 1, 0]).unwrap();
                    stop = true;
                }
                Fault::ClockRollback => {
                    bytes = frame(1199, json!({"time":NOW-1}));
                    stop = true;
                }
                Fault::ClockDay => {
                    bytes = frame(1199, json!({"time":NOW+86400}));
                    stop = true;
                }
                Fault::ClockDrainPair => {
                    bytes.extend(frame(1199, json!({"time":NOW+100})));
                    bytes.extend(frame(1199, json!({"time":NOW})));
                    stop = true;
                }
                Fault::HistoryOverflow => {
                    for _ in 0..MAX_FRAMES {
                        bytes.extend(frame(10306, json!({"power":1,"max_power":1})));
                    }
                    stop = true;
                }
                _ => {}
            }
        }
        if *read == Read::Initial && matches!(fault, Fault::WrongRole) {
            bytes = frame(
                10301,
                json!({"rid":8,"srv_id":"ns_300","name":"Fixture","lev":personal}),
            );
            stop = true;
        }
        if *read == Read::Main {
            if let Fault::Ack(command) = fault {
                bytes.extend(frame(command, json!({"result":1,"msg":""})));
                stop = true;
            }
        }
        if index + 1 == order.len() {
            if let Fault::LateNotification(command) = fault {
                bytes.extend(frame(command, json!({})));
                stop = true;
            }
            if matches!(fault, Fault::PartialFinal) {
                bytes.extend([0, 0]);
                stop = true;
            }
            if matches!(fault, Fault::None) {
                bytes.extend(frame(10305, json!({"assets":[{"label":14,"val":350}]})));
                bytes.extend(frame(
                    23202,
                    json!({"group_id":300,"free_cd_end":NOW+100,"free_times":0}),
                ));
            }
        }
        let startup_history_burst=index==2&&*read==Read::World&&matches!(fault,Fault::StartupHistoryBurst);
        if startup_history_burst {
            let push=frame(12741,json!({"msg":"x".repeat(65535)}));
            for _ in 0..12 {bytes.extend_from_slice(&push);}
        }
        let mut aggregate_boundary = false;
        if let Some(push) = &history_push {
            aggregate_boundary = history_budget.reply(&bytes);
            if !aggregate_boundary && history_quiet_read(index,read) {
                for _ in 0..history_pushes_per_quiet {
                    bytes.extend_from_slice(push);
                    aggregate_boundary = history_budget.reply(push);
                    if aggregate_boundary {
                        break;
                    }
                }
            }
        }
        if history_push.is_some() || startup_history_burst {
            tokio::time::timeout(WAIT, peer.write_all(&bytes))
                .await
                .unwrap()
                .unwrap();
        } else {
            peer.write_all(&bytes).await.unwrap();
        }
        if index==2 && *read==Read::World && matches!(fault,Fault::StartupDuplicate120) {
            // The original peer sends a real later duplicate while the next
            // startup request is outstanding; no alternate reply is supplied.
            tokio::time::sleep(Duration::from_millis(120)).await;
            peer.write_all(&bytes).await.unwrap();
            return seen;
        }
        if startup_history_burst {
            let completed=completion.take().expect("raw startup burst requires original Actor terminal witness");
            assert!(tokio::time::timeout(WAIT,completed).await.unwrap()
                .expect("original Actor must terminate the raw startup read"));
            assert!(response_started.elapsed()<Duration::from_secs(6));
            assert!(no_ready_request_bytes(peer).unwrap());
            return seen;
        }
        if aggregate_boundary {
            assert!(matches!(fault, Fault::HistoryBytes));
            let completed = completion
                .take()
                .expect("aggregate byte fixture requires terminal witness");
            assert!(tokio::time::timeout(WAIT, completed)
                .await
                .unwrap()
                .unwrap());
            assert!(response_started.elapsed() < Duration::from_secs(6));
            assert!(no_ready_request_bytes(peer).unwrap());
            *history_limit
                .as_ref()
                .expect("aggregate expectation owner required")
                .lock()
                .unwrap() = Some(history_budget.clone());
            return seen;
        }
        if drop_at.as_ref().is_some_and(|(at, _)| *at == index) {
            let (_, signal) = drop_at.take().unwrap();
            let _ = signal.send(());
            return seen;
        }
        match fault {
            Fault::SourceReplace(at)
            | Fault::AccountReplace(at)
            | Fault::Finish(at)
            | Fault::Cancel(at)
            | Fault::GuiSave(at)
                if at == index =>
            {
                return seen
            }
            _ => {}
        }
        if stop {
            return seen;
        }
        if matches!(fault, Fault::ForeignDetail | Fault::MissingDetail)
            && matches!(read, Read::Detail(_))
        {
            return seen;
        }
    }
    seen
}

#[tokio::test]
async fn recruit71_actual_queued_native_order_custody_resources_and_auxiliary_wallet() {
    let mut fixture = Fixture::new(Purpose::Manual).await;
    let (result, seen) = fixture.run(105, 110, Fault::None).await;
    let before = result.unwrap();
    fixture.authority.check(&before).await.unwrap();
    assert_eq!(seen, plan(105, 110, Purpose::Manual));
    assert_eq!(before.resources().friendship(), Some(350));
    assert_eq!(before.resources().observed_item_quantity(10401), Some(3));
    assert_eq!(before.resources().observed_item_quantity(10403), Some(4));
    assert_eq!(before.resources().observed_item_quantity(10409), Some(5));
    assert_eq!(before.resources().observed_item_quantity(99999), None);
    assert!(before.resources().high_unlocked());
    assert!(before.daily().is_none());
    assert_eq!(before.protection().owned.len(), 2);
    assert_eq!(before.protection().capacity, 10);
    assert!(before.same_owner(&before.clone()));
    assert_eq!(before.evidence()["protocolComplete"], false);
    assert_eq!(before.evidence()["grantsDelete"], false);
    for pass in &before.0.passes {
        assert_eq!(pass.snapshot.evidence.roster_group_sequences.len(), 2);
        let access = pass
            .windows
            .iter()
            .find(|window| window.domain == Domain::Access)
            .unwrap();
        assert!(access.packets.iter().any(|packet| packet.command == 10302));
        let cross = pass
            .windows
            .iter()
            .find(|window| window.domain == Domain::CrossDefense)
            .unwrap();
        assert_eq!(cross.packets.first().unwrap().command, 1199);
        assert_eq!(cross.packets.last().unwrap().command, 25605);
        assert_eq!(
            cross.packets.first().unwrap().sequence,
            cross.boundary.request_floor + 1
        );
        assert!(cross
            .packets
            .windows(2)
            .all(|packets| packets[0].sequence + 1 == packets[1].sequence));
        assert!(pass.snapshot.reasons[&1].iter().any(|reason| matches!(
            reason,
            crate::recruit_domain::protection::ProtectionReason::Formation { position: 6, .. }
        )));
        assert!(pass.snapshot.reasons[&2].iter().any(|reason| matches!(
            reason,
            crate::recruit_domain::protection::ProtectionReason::LoveBinding { .. }
        )));
        for expected in [
            Domain::EliteNormal,
            Domain::EliteKing,
            Domain::CrossDefense,
            Domain::PeakDefense,
        ] {
            for id in [1, 2] {
                assert!(pass.snapshot.reasons[&id].iter().any(|reason|matches!(reason,
                crate::recruit_domain::protection::ProtectionReason::Formation{domain,position:6,..} if *domain==expected)));
            }
        }
    }
}

#[tokio::test]
async fn recruit71_daily_caretaker_and_read_only_never_send_draw_delete_or_capacity() {
    for purpose in [Purpose::Daily, Purpose::Caretaker] {
        let mut fixture = Fixture::new(purpose).await;
        let (result, seen) = fixture.run(80, 80, Fault::None).await;
        let before = result.unwrap();
        assert_eq!(before.daily().is_some(), purpose == Purpose::Daily);
        assert_eq!(seen, plan(80, 80, purpose));
        fixture.no_writes();
    }
}

#[tokio::test]
async fn recruit71_native_access_thresholds_are_not_selected_gui_level_or_season() {
    for (personal, world, elite, cross) in [
        (89, 90, false, false),
        (90, 89, false, false),
        (90, 90, true, false),
        (104, 110, true, false),
        (105, 109, true, false),
        (105, 110, true, true),
    ] {
        let mut fixture = Fixture::new(Purpose::Manual).await;
        let (result, seen) = fixture.run(personal, world, Fault::None).await;
        result.unwrap();
        assert_eq!(seen.iter().any(|read| *read == Read::EliteNormal), elite);
        assert_eq!(seen.iter().any(|read| *read == Read::Cross), cross);
    }
    let mut fixture = Fixture::new(Purpose::Manual).await;
    assert!(fixture.run(105, 110, Fault::MissingWorld).await.0.is_err());
}

#[tokio::test]
async fn recruit71_both_raw_roster_halves_must_be_stable_and_details_exact() {
    for fault in [
        Fault::DetailOnlyChange,
        Fault::ForeignDetail,
        Fault::MissingDetail,
        Fault::DuplicateDetail,
        Fault::DuplicateBase,
    ] {
        let mut fixture = Fixture::new(Purpose::Manual).await;
        assert!(fixture.run(80, 80, fault).await.0.is_err());
        fixture.no_writes();
    }
    let codec = Codec::bundled().unwrap();
    let signature = codec::frame(
        1197,
        &codec.encode(1197, &signing_fields(1199, 1, NOW)).unwrap(),
    )
    .unwrap();
    let complete = codec::frame(1199, &[]).unwrap();
    let nonempty_body = codec
        .encode(11026, &json!({"partner_ids":[{"partner_id":1}]}))
        .unwrap();
    let nonempty_frame = codec::frame(11026, &nonempty_body).unwrap();
    assert!(nonempty_body.len() > 1);
    let partial_body = nonempty_frame[..7].to_vec();
    for unexpected in [signature, vec![0, 0], partial_body, complete] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (mut peer, _) = listener.accept().await.unwrap();
        client.write_all(&unexpected).await.unwrap();
        peer.readable().await.unwrap();
        assert!(!no_ready_request_bytes(&peer).unwrap());
        let mut retained = vec![0_u8; unexpected.len()];
        peer.read_exact(&mut retained).await.unwrap();
        assert_eq!(
            retained, unexpected,
            "negative completion must not consume native request bytes"
        );
    }
}

#[tokio::test]
async fn recruit71_native_tail_bag_order_partial_tcp_and_original_clock_changes_refuse() {
    for fault in [
        Fault::MalformedTail,
        Fault::EarlySupplement,
        Fault::DuplicateBag,
        Fault::PartialFinal,
        Fault::WrongRole,
        Fault::ClockRollback,
        Fault::ClockDay,
        Fault::ClockDrainPair,
        Fault::Eof,
        Fault::HistoryOverflow,
    ] {
        let mut fixture = Fixture::new(Purpose::Manual).await;
        assert!(fixture.run(80, 80, fault).await.0.is_err());
        fixture.no_writes();
    }
}

#[tokio::test]
async fn recruit71_all_nine_original_write_acks_invalidate_without_later_push() {
    for command in [
        11003, 11004, 11005, 11010, 11011, 11030, 11032, 11033, 11034,
    ] {
        let mut acquiring = Fixture::new(Purpose::Manual).await;
        assert!(acquiring.run(80, 80, Fault::Ack(command)).await.0.is_err());
        let mut published = Fixture::new(Purpose::Manual).await;
        let before = published.run(80, 80, Fault::None).await.0.unwrap();
        published
            .push(frame(command, json!({"result":1,"msg":""})))
            .await;
        assert!(published.authority.check(&before).await.is_err());
        before.check_result_custody().unwrap();
    }
}

#[tokio::test]
async fn recruit71_equal_replacement_and_operation_finish_at_each_await_stop_without_reset() {
    for at in 0..plan(80, 80, Purpose::Manual).len() {
        for fault in [
            Fault::SourceReplace(at),
            Fault::AccountReplace(at),
            Fault::Finish(at),
            Fault::Cancel(at),
        ] {
            let mut fixture = Fixture::new(Purpose::Manual).await;
            assert!(fixture.run(80, 80, fault).await.0.is_err());
            fixture.no_writes();
        }
    }
}

#[tokio::test]
async fn recruit71_original_owner_cannot_splice_foreign_packet_arc_or_actor() {
    let mut first = Fixture::new(Purpose::Manual).await;
    let before = first.run(80, 80, Fault::None).await.0.unwrap();
    let second = Fixture::new(Purpose::Manual).await;
    assert!(second.authority.check(&before).await.is_err());
    let original = &before.0.frames[0].packet;
    let mut clone = original.clone();
    assert!(state::original(original, &clone));
    clone.body = clone.body.to_vec().into();
    assert!(!state::original(original, &clone));
    assert!(before.0.sends.iter().all(|send| before
        .0
        .frames
        .iter()
        .filter(|row| row.packet.sequence > send.floor)
        .all(|row| row.at >= send.at)));
    first.authority.finish();
    assert!(first.authority.check(&before).await.is_err());
    before.check_result_custody().unwrap();
}

#[tokio::test]
async fn recruit71_foreign_outbound_invalidates_before_signature_and_no_replay_occurs() {
    let mut fixture = Fixture::new(Purpose::Manual).await;
    let before = fixture.run(80, 80, Fault::None).await.0.unwrap();
    fixture.actor.recruit_reads.before_send(10300, &[]).unwrap();
    assert!(fixture.authority.check(&before).await.is_err());
    assert!(fixture
        .actor
        .recruit_reads
        .collection
        .as_ref()
        .unwrap()
        .failure
        .is_some());
    before.check_result_custody().unwrap();
    fixture.no_writes();
}

#[tokio::test]
async fn recruit71_queued_cancel_and_dropped_reply_do_not_send_any_native_request() {
    for dropped in [false, true] {
        let mut fixture = Fixture::new(Purpose::Manual).await;
        let admission = fixture.authority.queued_original().await;
        let cancel = CancellationToken::new();
        let (reply, receive) = oneshot::channel();
        let (call, _live) = call_life(&cancel);
        if dropped {
            drop(receive);
        } else {
            cancel.cancel();
        }
        fixture
            .actor
            .recruit_read_message(ReadMessage {
                admission,
                cancel,
                reply,
                call,
            })
            .await;
        assert_eq!(fixture.actor.recruit_reads.serial, 0);
        fixture.no_writes();
    }
}

#[tokio::test(start_paused = true)]
async fn recruit71_exact_actual_collection_age_is_not_renewed_by_later_check_or_sql_wait() {
    let ended = Instant::now();
    assert!(collected_age(ended, ended + Duration::from_secs(15)).is_ok());
    assert_eq!(
        collected_age(ended, ended + Duration::from_millis(15001)),
        Err(Cause::ScopeChanged)
    );
    assert_eq!(
        collected_age(ended, ended - Duration::from_millis(1)),
        Err(Cause::ScopeChanged)
    );
    tokio::time::advance(Duration::from_secs(15)).await;
    assert!(collected_age(ended, Instant::now()).is_ok());
    tokio::time::advance(Duration::from_millis(1)).await;
    for _ in 0..3 {
        assert!(collected_age(ended, Instant::now()).is_err());
    }
}

#[tokio::test(start_paused = true)]
async fn recruit71_original_nine_ten_second_clock_and_call_deadline_are_retained() {
    let fixture = Fixture::new(Purpose::Manual).await;
    let admission = fixture.authority.queued_original().await;
    let original = admission.deadline().unwrap();
    let sampled = fixture
        .actor
        .native_clock
        .as_ref()
        .unwrap()
        .sampled_at_for_test();
    assert!(NativeClockUse::MutationPreparation
        .reusable_at(sampled, sampled + Duration::from_millis(8999)));
    assert!(
        !NativeClockUse::MutationPreparation.reusable_at(sampled, sampled + Duration::from_secs(9))
    );
    assert!(NativeClockUse::Observation.reusable_at(sampled, sampled + Duration::from_millis(9999)));
    assert!(!NativeClockUse::Observation.reusable_at(sampled, sampled + Duration::from_secs(10)));
    tokio::time::advance(Duration::from_secs(9)).await;
    admission
        .check_actor(
            &fixture.actor.codec,
            fixture.actor.session_nonce,
            fixture.actor.latest_role.as_ref(),
            fixture.actor.native_clock.as_ref(),
            0,
        )
        .unwrap();
    assert_eq!(admission.deadline().unwrap(), original);
    tokio::time::advance(Duration::from_secs(1)).await;
    assert!(admission
        .check_actor(
            &fixture.actor.codec,
            fixture.actor.session_nonce,
            fixture.actor.latest_role.as_ref(),
            fixture.actor.native_clock.as_ref(),
            0
        )
        .is_err());
    admission
        .clock_precheck(
            &fixture.actor.codec,
            fixture.actor.session_nonce,
            fixture.actor.latest_role.as_ref(),
        )
        .unwrap();
    tokio::time::advance(Duration::from_secs(50)).await;
    assert!(admission
        .clock_precheck(
            &fixture.actor.codec,
            fixture.actor.session_nonce,
            fixture.actor.latest_role.as_ref()
        )
        .is_err());
    assert_eq!(admission.deadline().unwrap(), original);
}

#[tokio::test]
async fn recruit71_multi_chunk_151_native_details_retain_both_original_source_arcs() {
    let mut fixture = Fixture::new(Purpose::Manual).await;
    let before = fixture.run(80, 80, Fault::ManyRoster).await.0.unwrap();
    assert_eq!(before.protection().owned.len(), 152);
    for pass in &before.0.passes {
        assert_eq!(pass.details.len(), 2);
        let crate::recruit_domain::protection::RosterSources::Native(native) =
            &pass.snapshot.roster_sources
        else {
            panic!("native route missing")
        };
        for id in [1, 151, 152] {
            let (base, detail) = native.rows_for(id).unwrap();
            assert_eq!(base["partner_id"], id);
            assert_eq!(detail["partner_id"], id);
        }
        for packet in &native.packets {
            assert!(before
                .0
                .frames
                .iter()
                .any(|original| state::original(packet.packet(), &original.packet)));
        }
        for request in &native.requests {
            assert!(before
                .0
                .sends
                .iter()
                .any(|send| send.read.command() == 11026
                    && send.floor == request.request_floor
                    && Arc::ptr_eq(&send.body, &request.body)));
        }
    }
}

#[tokio::test]
async fn recruit71_current_campaign_and_required_protections_cannot_be_invented() {
    let mut below = Fixture::new(Purpose::Manual).await;
    assert!(!below
        .run(105, 110, Fault::CampaignBelow)
        .await
        .0
        .unwrap()
        .resources()
        .high_unlocked());
    for fault in [
        Fault::MissingCampaign,
        Fault::MissingProtection,
        Fault::DuplicateFixed,
        Fault::HeaderConflict,
        Fault::GroupsOverflow,
        Fault::PartialMiddle,
        Fault::HistoryBytes,
    ] {
        let mut fixture = Fixture::new(Purpose::Manual).await;
        assert!(fixture.run(105, 110, fault).await.0.is_err());
        fixture.no_writes();
    }
}

#[tokio::test]
async fn recruit71_equal_acquisitions_new_owner_same_role_reconnect_and_foreign_nonce_splice() {
    let mut fixture = Fixture::new(Purpose::Manual).await;
    let first = fixture.run(80, 80, Fault::None).await.0.unwrap();
    fixture
        .authority
        .retain_acquired_clock_for_next_binding(&first)
        .await
        .unwrap();
    let second = fixture.run(80, 80, Fault::None).await.0.unwrap();
    assert!(!first.same_owner(&second));
    assert!(fixture.authority.check(&first).await.is_err());
    fixture.authority.check(&second).await.unwrap();
    first.check_result_custody().unwrap();
    let foreign = Fixture::new(Purpose::Manual).await;
    foreign
        .authority
        .with_session(|session| {
            session.session_nonce = second.0.origin.nonce;
        })
        .await;
    assert!(foreign.authority.check(&second).await.is_err());
    let (new_session, _new_actor, _new_peer, _, _) =
        super::super::close_diagnostic_tests::seeded_actor().await;
    fixture.authority.replace_session(new_session).await;
    assert!(fixture.authority.check(&second).await.is_err());
    second.check_result_custody().unwrap();
}

fn replace_directory(path: &std::path::Path) {
    let retained = path.with_extension("original-directory71");
    let detached = path.with_extension("held-child-files84");
    let names = fs::read_dir(path)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            assert!(entry.file_type().unwrap().is_file());
            (entry.file_name(), fs::read(entry.path()).unwrap())
        })
        .collect::<Vec<_>>();
    // Windows allows moving each held child first, then its now-empty parent.
    // The original source/account handles stay held throughout this replacement.
    fs::create_dir(&detached).unwrap();
    for (name, _) in &names {
        fs::rename(path.join(name), detached.join(name)).unwrap();
    }
    fs::rename(path, &retained).unwrap();
    for (name, bytes) in &names {
        fs::rename(detached.join(name), retained.join(name)).unwrap();
        assert_eq!(
            fs::read(retained.join(name)).unwrap().as_slice(),
            bytes.as_slice()
        );
    }
    fs::create_dir(path).unwrap();
    for (name, bytes) in names {
        fs::write(path.join(name), bytes).unwrap();
    }
    assert!(retained.is_dir());
}

#[tokio::test]
async fn recruit71_original_selection_directory_replacement_refuses_before_bind_and_after_publication(
) {
    for account in [false, true] {
        let fixture = Fixture::new(Purpose::Manual).await;
        replace_directory(if account {
            fixture.accounts.parent().unwrap()
        } else {
            fixture.source.as_path()
        });
        let cancel = CancellationToken::new();
        let error = fixture.authority.read(&cancel).await.err().unwrap();
        assert_eq!(error.outcome, Outcome::NotSent);
        assert_eq!(fixture.actor.recruit_reads.serial, 0);
        fixture.no_writes();
        let mut fixture = Fixture::new(Purpose::Manual).await;
        let before = fixture.run(80, 80, Fault::None).await.0.unwrap();
        replace_directory(if account {
            fixture.accounts.parent().unwrap()
        } else {
            fixture.source.as_path()
        });
        assert!(fixture.authority.check(&before).await.is_err());
        before.check_result_custody().unwrap();
    }
}

#[tokio::test]
async fn recruit71_real_gui_settings_save_stops_original_read_and_keeps_historical_result() {
    for at in 0..plan(80, 80, Purpose::Manual).len() {
        let mut fixture = Fixture::new(Purpose::Manual).await;
        assert!(fixture.run(80, 80, Fault::GuiSave(at)).await.0.is_err());
        fixture.no_writes();
    }
    let mut fixture = Fixture::new(Purpose::Manual).await;
    let before = fixture.run(80, 80, Fault::None).await.0.unwrap();
    let snapshot = fixture.settings.snapshot().unwrap();
    fixture
        .settings
        .save_task(
            snapshot.revision.as_deref(),
            "recruit",
            json!({"normal_times":3}),
        )
        .unwrap();
    assert!(fixture.authority.check(&before).await.is_err());
    before.check_result_custody().unwrap();
}

#[tokio::test]
async fn recruit71_late_roster_unsolicited_early_close_and_original_sequence_schema_are_not_hidden()
{
    let mut fixture = Fixture::new(Purpose::Manual).await;
    let before = fixture.run(80, 80, Fault::None).await.0.unwrap();
    fixture
        .push(frame(11025, json!({"num":10,"partners":[]})))
        .await;
    assert!(fixture.authority.check(&before).await.is_err());
    before.check_result_custody().unwrap();
    let original = &before.0.frames[0].packet;
    let mut wrong = original.clone();
    wrong.data = Some(json!({"time":1}));
    assert!(state::native(&fixture.actor.codec, &wrong).is_err());
    let mut wrong = original.clone();
    wrong.tail = vec![1].into();
    assert!(state::native(&fixture.actor.codec, &wrong).is_err());
    let mut codec = Codec::new(crate::PROTOCOL).unwrap();
    codec.schema.recv.get_mut("1199").unwrap()[0].name = "foreign_time".into();
    assert!(state::native(&codec, original).is_err());
    let mut wrong = original.clone();
    wrong.sequence = fixture.actor.sequence + 2;
    fixture.actor.recruit_reads.remember(
        &fixture.actor.codec,
        &wrong,
        std::time::Instant::now(),
        Instant::now(),
        fixture.actor.native_clock.as_ref(),
    );
    assert!(fixture
        .actor
        .recruit_reads
        .collection
        .as_ref()
        .unwrap()
        .failure
        .is_some());
    let mut fixture = Fixture::new(Purpose::Manual).await;
    let before = fixture.run(80, 80, Fault::None).await.0.unwrap();
    let bytes = frame(10310, json!({"is_show":1,"msg":"synthetic server close"}));
    let input = fixture.actor.stonedun_reads.input_counter();
    let read = stonedun_native_read::read_observed_packet(
        &mut fixture.actor.stream,
        &mut fixture.actor.buffer,
        &fixture.actor.codec,
        &mut fixture.actor.sequence,
        &input,
    );
    let (sent, packet) = tokio::join!(fixture.peer.write_all(&bytes), read);
    sent.unwrap();
    assert!(fixture.actor.remember(packet.unwrap()).is_err());
    assert!(fixture.authority.check(&before).await.is_err());
    assert_eq!(
        fixture
            .actor
            .recruit_reads
            .collection
            .as_ref()
            .unwrap()
            .frames
            .last()
            .unwrap()
            .packet
            .command,
        10310
    );
}

#[tokio::test]
async fn recruit71_publication_rechecks_original_sources_and_operation_after_parsing() {
    for mode in 0..3 {
        let mut fixture = Fixture::new(Purpose::Manual).await;
        let hook: Box<dyn FnOnce()> = match mode {
            0 => {
                let path = fixture.source.join("task_params.json");
                Box::new(move || equal_replace(&path))
            }
            1 => {
                let path = fixture.accounts.clone();
                Box::new(move || equal_replace(&path))
            }
            _ => Box::new(fixture.authority.finish_hook()),
        };
        PUBLICATION_HOOK.with(|slot| assert!(slot.borrow_mut().replace(hook).is_none()));
        assert!(fixture.run(80, 80, Fault::None).await.0.is_err());
        assert!(PUBLICATION_HOOK.with(|slot| slot.borrow().is_none()));
        fixture.no_writes();
    }

    let mut fixture = Fixture::new(Purpose::Manual).await;
    let admission = fixture.authority.queued_original().await;
    equal_replace(&fixture.source.join("task_params.json"));
    fixture.actor.buffer.extend(codec::frame(1199, &[0]).unwrap());
    let cancel = CancellationToken::new();
    assert_eq!(
        fixture.actor.recruit_boundary(&admission, &cancel, false, true, false).err(),
        Some(Cause::ScopeChanged),
    );
    fixture.no_writes();
}

#[tokio::test]
async fn recruit71_dropped_queued_session_reply_during_acquisition_and_publication_stops_actor() {
    for at in [0, plan(80, 80, Purpose::Manual).len() - 1] {
        let mut fixture = Fixture::new(Purpose::Manual).await;
        let cancel = CancellationToken::new();
        let (signal, notified) = oneshot::channel();
        let queued = async {
            let reading = fixture.authority.read(&cancel);
            tokio::pin!(reading);
            tokio::select! {biased;
                _=notified=>None,
                result=&mut reading=>Some(result),
            }
        };
        let actor = async {
            let Some(Message::RecruitRead(message)) = fixture.actor.receiver.recv().await else {
                panic!("missing queued read")
            };
            fixture.actor.recruit_read_message(*message).await
        };
        let server = serve(
            &mut fixture.peer,
            &fixture.authority,
            &fixture.settings,
            fixture.source.clone(),
            fixture.accounts.clone(),
            fixture.native_started,
            fixture.purpose,
            80,
            80,
            Fault::None,
            Some((at, signal)),
        );
        let (received, fatal, _seen) = tokio::join!(queued, actor, server);
        assert!(received.is_none());
        assert!(fatal);
        assert!(fixture.actor.recruit_reads.serial > 0);
        fixture.no_writes();
    }
}

#[tokio::test]
async fn recruit71_actual_send_drains_ready_ack_or_partial_after_prepare_before_any_signature() {
    for partial in [false, true] {
        let mut fixture = Fixture::new(Purpose::Manual).await;
        let admission = fixture.authority.queued_original().await;
        let cancel = CancellationToken::new();
        let (call, _life) = call_life(&cancel);
        fixture
            .actor
            .recruit_reads
            .begin(&admission, fixture.actor.sequence, call)
            .unwrap();
        fixture
            .actor
            .recruit_reads
            .prepare(
                &fixture.actor.codec,
                &admission,
                Read::Clock,
                fixture.actor.sequence,
            )
            .unwrap();
        let bytes = if partial {
            vec![0, 0]
        } else {
            frame(11003, json!({"result":1,"msg":""}))
        };
        fixture.peer.write_all(&bytes).await.unwrap();
        tokio::time::timeout(WAIT, fixture.actor.stream.readable())
            .await
            .unwrap()
            .unwrap();
        //The original send method must invoke the Actor wrapper, not only state.before_send.
        assert!(fixture.actor.send(1199, &[]).await.is_err());
        assert_eq!(fixture.actor.index, 0);
        assert_eq!(fixture.actor.recruit_reads.serial, 0);
        let mut outgoing = [0; 16];
        assert_eq!(
            fixture.peer.try_read(&mut outgoing).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        fixture.no_writes();
    }
}

#[tokio::test]
async fn recruit71_actual_actor_run_dispatch_success_fatal_close_and_pending_drain() {
    for fault in [Fault::None, Fault::MalformedTail, Fault::PartialFinal] {
        let Fixture {
            actor,
            mut peer,
            authority,
            source,
            accounts,
            settings,
            root,
            native_started,
            purpose,
        } = Fixture::new(Purpose::Manual).await;
        let task = tokio::spawn(actor.run());
        let cancel = CancellationToken::new();
        let work = async {
            let result = authority.read(&cancel).await;
            if matches!(fault, Fault::None) {
                let before = result.as_ref().unwrap();
                authority.check(before).await.unwrap();
                assert!(authority.connected().await);
            } else {
                assert!(result.is_err());
            }
            authority.close().await;
            result
        };
        let server = serve(
            &mut peer,
            &authority,
            &settings,
            source,
            accounts,
            native_started,
            purpose,
            80,
            80,
            fault,
            None,
        );
        let (result, seen) = tokio::join!(work, server);
        task.await.unwrap();
        assert!(authority.diagnostic().await.is_some());
        assert!(!authority.connected().await);
        assert_eq!(result.is_ok(), matches!(fault, Fault::None));
        assert!(seen
            .iter()
            .all(|read| !matches!(read.command(), 23201 | 11075 | 11076 | 11015)));
        for name in ["diamond_spending.sqlite3", "free-rewards-v1.sqlite3"] {
            assert!(!root.path().join(name).exists());
        }
    }
}

#[tokio::test]
async fn recruit71_final_original_send_rechecks_actual_external_cancel_and_dropped_reply() {
    for dropped in [false, true] {
        let mut fixture = Fixture::new(Purpose::Manual).await;
        let admission = fixture.authority.queued_original().await;
        let cancel = CancellationToken::new();
        let (call, life) = call_life(&cancel);
        fixture
            .actor
            .recruit_reads
            .begin(&admission, fixture.actor.sequence, call)
            .unwrap();
        fixture
            .actor
            .recruit_reads
            .prepare(
                &fixture.actor.codec,
                &admission,
                Read::Clock,
                fixture.actor.sequence,
            )
            .unwrap();
        let hook: Box<dyn FnOnce()> = if dropped {
            Box::new(move || drop(life))
        } else {
            let cancel = cancel.clone();
            Box::new(move || {
                cancel.cancel();
                drop(life);
            })
        };
        SEND_LIFE_HOOK.with(|slot| assert!(slot.borrow_mut().replace(hook).is_none()));
        assert!(fixture.actor.send(1199, &[]).await.is_err());
        assert_eq!(fixture.actor.index, 0);
        assert_eq!(fixture.actor.recruit_reads.serial, 0);
        let mut bytes = [0; 16];
        assert_eq!(
            fixture.peer.try_read(&mut bytes).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert!(fixture.actor.recruit_reads.check(&admission).is_err());
        fixture.no_writes();
    }
}

#[tokio::test]
async fn recruit71_dormant_bad_clock_does_not_veto_original_actor_healing_but_recruit_stays_refused(
) {
    for command in [1199, 10102] {
        let Fixture {
            actor,
            mut peer,
            authority,
            source: _,
            accounts: _,
            settings: _,
            root,
            native_started,
            purpose: _,
        } = Fixture::new(Purpose::Manual).await;
        let task = tokio::spawn(actor.run());
        let work = async {
            let (response, clock_sequence, observed) =
                authority.original_ingestion_probe().await.unwrap();
            let malformed = observed
                .iter()
                .find(|packet| {
                    packet.command == command && packet.sequence + 1 == response.sequence
                })
                .expect("original malformed native clock must precede the solicited witness");
            assert_eq!(malformed.body.as_ref(), &[1]);
            assert_eq!(clock_sequence, malformed.sequence);
            let refused = authority.original_prepare().await.err().unwrap();
            assert_eq!(refused.outcome, Outcome::NotSent);
            assert_eq!(refused.cause, Cause::ScopeChanged);
            authority.original_clock().await.unwrap();
            authority.original_prepare().await.unwrap();
            let error = authority
                .read(&CancellationToken::new())
                .await
                .err()
                .unwrap();
            assert_eq!(error.outcome, Outcome::NotSent);
            authority.close().await;
        };
        let server = async {
            request(&mut peer, &Read::World).await;
            let mut witnessed = codec::frame(command, &[1]).unwrap();
            witnessed.extend(frame(10905, json!({"world_lev":80})));
            peer.write_all(&witnessed).await.unwrap();
            request(&mut peer, &Read::Clock).await;
            let mut bytes = frame(
                10301,
                json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80}),
            );
            bytes.extend(frame(
                1199,
                json!({"time":NOW+native_started.elapsed().as_secs() as u32}),
            ));
            peer.write_all(&bytes).await.unwrap();
        };
        tokio::join!(work, server);
        task.await.unwrap();
        assert!(!authority.connected().await);
        for name in ["diamond_spending.sqlite3", "free-rewards-v1.sqlite3"] {
            assert!(!root.path().join(name).exists());
        }
    }
}

#[tokio::test(start_paused = true)]
async fn recruit71_actual_acquired_pass_keeps_original_end_after_later_clock_and_checks_exact_age()
{
    let mut fixture = Fixture::new(Purpose::Manual).await;
    let before = fixture.run(80, 80, Fault::None).await.0.unwrap();
    let ends = [before.0.passes[0].ended, before.0.passes[1].ended];
    let oldest = *ends.iter().min().unwrap();
    assert!(before
        .check_collection_age(oldest + Duration::from_secs(15))
        .is_ok());
    assert_eq!(
        before.check_collection_age(oldest + Duration::from_millis(15001)),
        Err(Cause::ScopeChanged)
    );
    //A real later original clock packet cannot replace either stored collection endpoint.
    fixture
        .push(frame(
            1199,
            json!({"time":NOW+fixture.native_started.elapsed().as_secs() as u32}),
        ))
        .await;
    assert_eq!([before.0.passes[0].ended, before.0.passes[1].ended], ends);
    assert!(before
        .check_collection_age(oldest + Duration::from_millis(15001))
        .is_err());
    assert!(fixture.authority.check(&before).await.is_err());
    before.check_result_custody().unwrap();
}

#[tokio::test]
async fn recruit71_actual_actor_run_timeouts_respect_six_seconds_and_original_tighter_deadline() {
    {
        let fixture = Fixture::new(Purpose::Manual).await;
        let admission = fixture.authority.queued_original().await;
        let original = admission.deadline().unwrap();
        assert_eq!(
            actor::read_expiry_at(&admission, original - Duration::from_nanos(1)),
            Cause::Timeout
        );
        assert_eq!(
            actor::read_expiry_at(&admission, original),
            Cause::ScopeChanged
        );
        assert_eq!(
            actor::read_expiry_at(&admission, original + Duration::from_nanos(1)),
            Cause::ScopeChanged
        );
        let tighter = Instant::now() + Duration::from_millis(250);
        let mut constraints = fixture.authority.constraints().clone();
        constraints.bound_deadline(tighter);
        assert!(admission.deadline().unwrap() < original);
        assert_eq!(
            actor::read_expiry_at(&admission, tighter),
            Cause::ScopeChanged
        );
    }
    for tighter in [false, true] {
        let fixture = Fixture::new(Purpose::Manual).await;
        let admission = fixture.authority.queued_original().await;
        let send_boundary = Arc::new(std::sync::Mutex::new(None));
        if tighter {
            let mut constraints = fixture.authority.constraints().clone();
            let recorded = send_boundary.clone();
            SEND_LIFE_HOOK.with(|slot| {
                assert!(slot
                    .borrow_mut()
                    .replace(Box::new(move || {
                        let original_send_at = Instant::now();
                        constraints.bound_deadline(original_send_at + Duration::from_millis(250));
                        *recorded.lock().unwrap() = Some(original_send_at);
                    }))
                    .is_none());
            });
        }
        let Fixture {
            actor,
            mut peer,
            authority,
            source: _,
            accounts: _,
            settings: _,
            root,
            native_started: _,
            purpose: _,
        } = fixture;
        let task = tokio::spawn(actor.run());
        let started = Instant::now();
        let work = async {
            let error = authority
                .read_bound_original(admission, &CancellationToken::new())
                .await
                .err()
                .unwrap();
            assert_eq!(error.outcome, Outcome::UnconfirmedRead);
            assert_eq!(
                error.cause,
                if tighter {
                    Cause::ScopeChanged
                } else {
                    Cause::Timeout
                }
            );
            authority.close().await;
        };
        let server = async {
            request(&mut peer, &Read::Clock).await;
        };
        tokio::join!(work, server);
        task.await.unwrap();
        let elapsed = started.elapsed();
        if tighter {
            assert!(elapsed < Duration::from_secs(2));
            assert!(SEND_LIFE_HOOK.with(|slot| slot.borrow().is_none()));
            let sent_at = send_boundary
                .lock()
                .unwrap()
                .expect("original SEND boundary must be reached");
            assert!(sent_at.elapsed() >= Duration::from_millis(250));
        } else {
            assert!(elapsed >= Duration::from_secs(6));
            assert!(elapsed < Duration::from_secs(9));
        }
        assert!(!authority.connected().await);
        assert!(authority.diagnostic().await.is_some());
        assert!(root.path().is_dir());
        for name in ["diamond_spending.sqlite3", "free-rewards-v1.sqlite3"] {
            assert!(!root.path().join(name).exists());
        }
    }
}

#[tokio::test]
async fn recruit71_retained_history_and_group_limits_latch_without_first_arc_eviction() {
    for fault in [
        Fault::HistoryOverflow,
        Fault::HistoryBytes,
        Fault::GroupsOverflow,
    ] {
        let mut fixture = Fixture::new(Purpose::Manual).await;
        assert!(fixture.run(80, 80, fault).await.0.is_err());
        let collection = fixture.actor.recruit_reads.collection.as_ref().unwrap();
        assert!(collection.failure.is_some() || matches!(fault, Fault::GroupsOverflow));
        assert_eq!(collection.frames[0].packet.command, 1199);
        assert_eq!(collection.frames[0].packet.sequence, collection.first + 1);
        assert!(collection.frames.len() <= MAX_FRAMES);
        assert!(collection.bytes <= MAX_BYTES);
        match fault {
            Fault::HistoryOverflow => assert_eq!(collection.frames.len(), MAX_FRAMES),
            Fault::HistoryBytes => assert!(collection.bytes > MAX_BYTES - 100_000,
                "original history byte bound not reached: bytes={} frames={} cause={:?} actor_failure={:?}",
                collection.bytes, collection.frames.len(), collection.failure, fixture.actor.recruit_reads.failed),
            Fault::GroupsOverflow => assert_eq!(
                collection.active.as_ref().unwrap().replies.len(),
                MAX_GROUPS + 1
            ),
            _ => unreachable!(),
        }
        let first = collection.frames[0].packet.clone();
        assert!(state::original(&first, &collection.frames[0].packet));
        fixture.no_writes();
    }
}

#[tokio::test]
async fn recruit71_actual_actor_run_external_cancel_and_dropped_reply_close_original_connection() {
    for dropped in [false, true] {
        let Fixture {
            actor,
            mut peer,
            authority,
            source,
            accounts,
            settings,
            root,
            native_started,
            purpose,
        } = Fixture::new(Purpose::Manual).await;
        let task = tokio::spawn(actor.run());
        let cancel = CancellationToken::new();
        let (signal, notified) = oneshot::channel();
        let work = async {
            let result = {
                let reading = authority.read(&cancel);
                tokio::pin!(reading);
                tokio::select! {biased;
                    result=notified=>{
                        result.unwrap();
                        if dropped {None} else {cancel.cancel();Some(reading.await)}
                    },
                    result=&mut reading=>Some(result),
                }
            };
            if dropped {
                assert!(result.is_none());
            } else {
                assert_eq!(result.unwrap().err().unwrap().cause, Cause::Cancelled);
            }
            authority.close().await;
        };
        let server = serve(
            &mut peer,
            &authority,
            &settings,
            source,
            accounts,
            native_started,
            purpose,
            80,
            80,
            Fault::None,
            Some((0, signal)),
        );
        tokio::join!(work, server);
        task.await.unwrap();
        assert!(!authority.connected().await);
        assert!(authority.diagnostic().await.is_some());
        assert!(root.path().is_dir());
    }
}

#[tokio::test]
async fn recruit71_final_clock_late_native_partner_or_new_pool_notification_requires_new_acquisition(
) {
    for command in [11095, 23212] {
        let mut fixture = Fixture::new(Purpose::Manual).await;
        assert!(fixture
            .run(80, 80, Fault::LateNotification(command))
            .await
            .0
            .is_err());
        let collection = fixture.actor.recruit_reads.collection.as_ref().unwrap();
        assert!(collection.failure.is_some());
        assert!(collection
            .frames
            .iter()
            .any(|row| row.packet.command == command));
        fixture.no_writes();
    }
}

#[tokio::test]
async fn recruit71_actual_queued_oneshot_dropped_inside_post_parse_publication_hook_refuses() {
    let mut fixture = Fixture::new(Purpose::Manual).await;
    let admission = fixture.authority.queued_original().await;
    let cancel = CancellationToken::new();
    let (call, _life) = call_life(&cancel);
    let (reply, receive) = oneshot::channel();
    PUBLICATION_HOOK.with(|slot| {
        assert!(slot
            .borrow_mut()
            .replace(Box::new(move || drop(receive)))
            .is_none())
    });
    let message = Message::RecruitRead(Box::new(ReadMessage {
        admission,
        cancel,
        reply,
        call,
    }));
    fixture
        .authority
        .with_session(|session| session.messages.try_send(message).unwrap())
        .await;
    let actor = async {
        let Some(Message::RecruitRead(message)) = fixture.actor.receiver.recv().await else {
            panic!("queued read missing")
        };
        fixture.actor.recruit_read_message(*message).await
    };
    let server = serve(
        &mut fixture.peer,
        &fixture.authority,
        &fixture.settings,
        fixture.source.clone(),
        fixture.accounts.clone(),
        fixture.native_started,
        fixture.purpose,
        80,
        80,
        Fault::None,
        None,
    );
    let (fatal, _seen) = tokio::join!(actor, server);
    assert!(fatal);
    assert!(PUBLICATION_HOOK.with(|slot| slot.borrow().is_none()));
    assert_eq!(
        fixture
            .actor
            .recruit_reads
            .collection
            .as_ref()
            .unwrap()
            .failure,
        Some(Cause::Cancelled)
    );
    fixture.no_writes();
}

#[tokio::test]
async fn recruit71_actual_actor_run_fatal_reader_drains_next_original_queued_read() {
    let Fixture {
        actor,
        mut peer,
        authority,
        source: _,
        accounts: _,
        settings: _,
        root,
        native_started: _,
        purpose: _,
    } = Fixture::new(Purpose::Manual).await;
    let admission = authority.queued_original().await;
    let cancel = CancellationToken::new();
    let (first_call, _first_life) = call_life(&cancel);
    let (second_call, _second_life) = call_life(&cancel);
    let (first_reply, first_receive) = oneshot::channel();
    let (second_reply, second_receive) = oneshot::channel();
    authority
        .with_session(|session| {
            session
                .messages
                .try_send(Message::RecruitRead(Box::new(ReadMessage {
                    admission: admission.clone(),
                    cancel: cancel.clone(),
                    reply: first_reply,
                    call: first_call,
                })))
                .unwrap();
            session
                .messages
                .try_send(Message::RecruitRead(Box::new(ReadMessage {
                    admission,
                    cancel,
                    reply: second_reply,
                    call: second_call,
                })))
                .unwrap();
        })
        .await;
    let task = tokio::spawn(actor.run());
    let server = async {
        request(&mut peer, &Read::Clock).await;
        peer.write_all(&codec::frame(1199, &[1]).unwrap())
            .await
            .unwrap();
    };
    let work = async {
        let first = first_receive.await.unwrap().err().unwrap();
        let second = second_receive.await.unwrap().err().unwrap();
        assert_eq!(first.outcome, Outcome::UnconfirmedRead);
        assert_eq!(second, Error::before(Cause::Disconnected));
    };
    tokio::join!(work, server);
    task.await.unwrap();
    assert!(!authority.connected().await);
    assert!(authority.diagnostic().await.is_some());
    assert!(root.path().is_dir());
}

async fn coalesced_read(fixture: &mut Fixture, read: Read, bytes: Vec<u8>) -> Error {
    let admission = fixture.authority.queued_original().await;
    let cancel = CancellationToken::new();
    let (call, _life) = call_life(&cancel);
    let (mut reply, _receive) = oneshot::channel();
    fixture
        .actor
        .recruit_reads
        .begin(&admission, fixture.actor.sequence, call)
        .unwrap();
    fixture
        .actor
        .recruit_reads
        .prepare(
            &fixture.actor.codec,
            &admission,
            read.clone(),
            fixture.actor.sequence,
        )
        .unwrap();
    fixture
        .actor
        .send(
            read.command(),
            &fixture
                .actor
                .codec
                .encode(read.command(), &read.body())
                .unwrap(),
        )
        .await
        .unwrap();
    request(&mut fixture.peer, &read).await;
    fixture.peer.write_all(&bytes).await.unwrap();
    // Establish the buffered-branch precondition from actual loopback bytes.
    // No Packet is fabricated and the production decoder still owns sequencing.
    let mut received = vec![0_u8; bytes.len()];
    fixture
        .actor
        .stream
        .read_exact(&mut received)
        .await
        .unwrap();
    fixture.actor.stonedun_reads.input_seen();
    assert_eq!(received, bytes);
    assert!(fixture.actor.buffer.is_empty());
    fixture.actor.buffer.extend(received);
    fixture
        .actor
        .recruit_receive(
            &admission,
            &read,
            &cancel,
            &mut reply,
            Instant::now() + Duration::from_secs(6),
        )
        .await
        .err()
        .expect("coalesced invalid frame must refuse")
}

#[tokio::test]
async fn recruit93_coalesced_base_stops_at_group_sixty_five_without_consuming_sixty_six() {
    let mut fixture = Fixture::new(Purpose::Manual).await;
    let mut bytes = Vec::new();
    for _ in 0..MAX_GROUPS + 2 {
        bytes.extend(frame(
            11025,
            json!({"sort_type":0,"num":100,"buy_num":0,"partners":[]}),
        ));
    }
    assert_eq!(
        coalesced_read(&mut fixture, Read::Base, bytes).await.cause,
        Cause::InvalidPacket
    );
    let collection = fixture.actor.recruit_reads.collection.as_ref().unwrap();
    assert_eq!(collection.frames.len(), MAX_GROUPS + 1);
    assert_eq!(
        collection.active.as_ref().unwrap().replies.len(),
        MAX_GROUPS + 1
    );
    assert_eq!(
        collection.frames.last().unwrap().packet.sequence,
        collection.first + MAX_GROUPS as u64 + 1
    );
    assert!(!fixture.actor.buffer.is_empty());
    fixture.no_writes();
}

#[tokio::test]
async fn recruit93_coalesced_base_header_and_duplicate_id_fail_before_later_ack() {
    for duplicate in [false, true] {
        let mut fixture = Fixture::new(Purpose::Manual).await;
        let first = frame(
            11025,
            json!({"sort_type":0,"num":100,"buy_num":0,"partners":[owned_row(11025,1)]}),
        );
        let second = frame(
            11025,
            json!({"sort_type":0,"num":if duplicate {100} else {101},"buy_num":0,
            "partners":[owned_row(11025,if duplicate {1} else {2})]}),
        );
        let mut bytes = first;
        bytes.extend(second);
        bytes.extend(frame(10306, json!({"power":1,"max_power":1})));
        bytes.extend(frame(11003, json!({"result":1,"msg":""})));
        assert_eq!(
            coalesced_read(&mut fixture, Read::Base, bytes).await.cause,
            Cause::InvalidPacket
        );
        let collection = fixture.actor.recruit_reads.collection.as_ref().unwrap();
        assert_eq!(collection.frames.len(), 2);
        assert_eq!(collection.failure, Some(Cause::InvalidPacket));
        assert!(collection
            .frames
            .iter()
            .all(|row| row.packet.command == 11025));
        assert!(!fixture.actor.buffer.is_empty());
        fixture.no_writes();
    }
}

#[tokio::test]
async fn recruit93_coalesced_wrong_role_and_day_do_not_heal_through_later_good_frames() {
    for (wrong_day, buffered) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut fixture = Fixture::new(Purpose::Manual).await;
        let (read, bytes) = if wrong_day {
            let mut bytes = frame(1199, json!({"time":NOW+86400}));
            bytes.extend(frame(1199, json!({"time":NOW})));
            if buffered {
                let mut prefix = frame(10306, json!({"power":1,"max_power":1}));
                prefix.extend(bytes);
                bytes = prefix;
            }
            (Read::Clock, bytes)
        } else {
            let mut bytes = frame(
                10301,
                json!({"rid":8,"srv_id":"ns_300","name":"Fixture","lev":80}),
            );
            bytes.extend(frame(
                10301,
                json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80}),
            ));
            if buffered {
                let mut prefix = frame(
                    10302,
                    json!({"lev":80,"gold":1000,"red_gold":0,"friend_point":300}),
                );
                prefix.extend(bytes);
                bytes = prefix;
            }
            bytes.extend(frame(
                10302,
                json!({"lev":80,"gold":1000,"red_gold":0,"friend_point":300}),
            ));
            (Read::Initial, bytes)
        };
        assert_eq!(
            coalesced_read(&mut fixture, read, bytes).await.cause,
            Cause::ScopeChanged
        );
        let collection = fixture.actor.recruit_reads.collection.as_ref().unwrap();
        assert_eq!(collection.frames.len(), if buffered { 2 } else { 1 });
        assert!(!fixture.actor.buffer.is_empty());
        fixture.no_writes();
    }
}

#[tokio::test]
async fn recruit93_shared_reader_scratch_bounds_order_partial_eof_and_original_buffer_cap() {
    for length in [0, 1, 16 * 1024, 256 * 1024, 256 * 1024 + 1] {
        let mut fixture = Fixture::new(Purpose::Manual).await;
        let input = fixture.actor.stonedun_reads.input_counter();
        let start = fixture.actor.sequence;
        let mut scratch = vec![0_u8; length];
        if length == 0 || length > 256 * 1024 {
            let previous = input.load(Ordering::SeqCst);
            let error = stonedun_native_read::read_observed_packet_with_buffer(
                &mut fixture.actor.stream,
                &mut fixture.actor.buffer,
                &fixture.actor.codec,
                &mut fixture.actor.sequence,
                &input,
                &mut scratch,
            )
            .await
            .err()
            .unwrap();
            assert_eq!(error.cause, Cause::InvalidPacket);
            assert_eq!(fixture.actor.sequence, start);
            assert_eq!(input.load(Ordering::SeqCst), previous);
            continue;
        }
        let first = frame(10306, json!({"power":1,"max_power":2}));
        let second = frame(10306, json!({"power":3,"max_power":4}));
        let mut bytes = first;
        bytes.extend(second);
        fixture.peer.write_all(&bytes).await.unwrap();
        for (offset, power) in [(1, 1), (2, 3)] {
            let packet = stonedun_native_read::read_observed_packet_with_buffer(
                &mut fixture.actor.stream,
                &mut fixture.actor.buffer,
                &fixture.actor.codec,
                &mut fixture.actor.sequence,
                &input,
                &mut scratch,
            )
            .await
            .unwrap();
            assert_eq!(packet.sequence, start + offset);
            assert_eq!(packet.data.as_ref().unwrap()["power"], power);
            assert!(packet.tail.is_empty());
            assert!(state::original(&packet, &packet.clone()));
        }
        fixture.peer.write_all(&[0, 0]).await.unwrap();
        fixture.peer.shutdown().await.unwrap();
        let before_input = input.load(Ordering::SeqCst);
        let error = stonedun_native_read::read_observed_packet_with_buffer(
            &mut fixture.actor.stream,
            &mut fixture.actor.buffer,
            &fixture.actor.codec,
            &mut fixture.actor.sequence,
            &input,
            &mut scratch,
        )
        .await
        .err()
        .unwrap();
        assert_eq!(error.cause, Cause::Disconnected);
        assert_eq!(fixture.actor.buffer, [0, 0]);
        assert_eq!(fixture.actor.sequence, start + 2);
        assert!(input.load(Ordering::SeqCst) > before_input);
    }
    for length in [16 * 1024, 256 * 1024] {
        let mut fixture = Fixture::new(Purpose::Manual).await;
        let input = fixture.actor.stonedun_reads.input_counter();
        let start = fixture.actor.sequence;
        let body = vec![0_u8; MAX_BODY];
        let mut bytes = codec::frame(10306, &body).unwrap();
        bytes.extend(frame(10306, json!({"power":5,"max_power":6})));
        let mut scratch = vec![0_u8; length];
        let server = fixture.peer.write_all(&bytes);
        let reader = stonedun_native_read::read_observed_packet_with_buffer(
            &mut fixture.actor.stream,
            &mut fixture.actor.buffer,
            &fixture.actor.codec,
            &mut fixture.actor.sequence,
            &input,
            &mut scratch,
        );
        let (sent, packet) = tokio::join!(server, reader);
        sent.unwrap();
        let packet = packet.unwrap();
        assert_eq!(packet.body.len(), MAX_BODY);
        assert_eq!(packet.sequence, start + 1);
        assert!(fixture.actor.buffer.len() <= MAX_BODY + 4 + 16 * 1024);
        assert!(!packet.tail.is_empty());
        assert!(state::native(&fixture.actor.codec, &packet).is_err());
        let next = stonedun_native_read::read_observed_packet_with_buffer(
            &mut fixture.actor.stream,
            &mut fixture.actor.buffer,
            &fixture.actor.codec,
            &mut fixture.actor.sequence,
            &input,
            &mut scratch,
        )
        .await
        .unwrap();
        assert_eq!(next.sequence, start + 2);
        assert_eq!(next.data.as_ref().unwrap()["power"], 5);
    }
}

#[tokio::test]
async fn recruit71_raw_startup_world_queued_byte_burst_reports_original_actor_terminal_before_next_request() {
    let mut fixture=Fixture::new(Purpose::Manual).await;
    let (result,seen)=fixture.run(80,80,Fault::StartupHistoryBurst).await;
    assert!(matches!(result,Err(Error {cause:Cause::ScopeChanged,outcome:Outcome::UnconfirmedRead})));
    assert_eq!(seen,vec![Read::Clock,Read::Initial,Read::World]);
    let collection=fixture.actor.recruit_reads.collection.as_ref().unwrap();
    assert_eq!(collection.failure,Some(Cause::ScopeChanged));
    assert_eq!(collection.sends.last().unwrap().read,Read::World);
    assert_eq!(collection.frames[0].packet.command,1199);
    assert_eq!(collection.frames[0].packet.sequence,collection.first+1);
    assert!(collection.bytes<MAX_BYTES/4,"raw input budget must refuse before aggregate byte ceiling");
    let active=collection.active.as_ref().unwrap();
    assert_eq!(active.send.read,Read::World);assert_eq!(active.replies.len(),1);
    assert_eq!(active.replies[0].command,10905);
    fixture.no_writes();
}
