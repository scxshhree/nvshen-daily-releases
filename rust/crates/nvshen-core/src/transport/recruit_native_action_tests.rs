//! Actual queued Actor/loopback/Store/SQLite tests. Authored, not executed.
#[path="history146_draw_tests.rs"]
pub(super) mod history146;
#[path="recruit127_native_tests.rs"]
pub(super) mod edges127;
use super::*;
#[path="recruit_configured180_tests.rs"]
pub(crate) mod configured180_tests;
#[path="arena235_tests.rs"]
pub(crate) mod arena235_tests;
#[path="guildboss_native_tests.rs"]
pub(crate) mod guildboss_native_tests;
use crate::{
    accounts::{Binding, NewAccount, Store as AccountStore},
    codec::{self, Field},
    economic_callers::ExecutionAdmission,
    login::{service::recruit_read_admission::{fixture::Authority, Purpose}, Channel},
    settings::Store,
};
use rusqlite::{Connection, OpenFlags};
use std::{cell::Cell, fs, path::{Path, PathBuf}};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const NOW: u32 = 1_793_621_877;
const PEER_WAIT: Duration = Duration::from_secs(12);
thread_local! { static PARTIAL_DRAW: Cell<bool> = const { Cell::new(false) }; }

pub(super) fn take_partial_prefix(command: u16, bytes: &[u8]) -> Option<usize> {
    if command != 23201 || !PARTIAL_DRAW.with(|flag| flag.replace(false)) { return None; }
    let first = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
    let first_command = u16::from_be_bytes(bytes[4..6].try_into().unwrap());
    let offset = if first_command == 1197 { first + 4 } else { 0 };
    assert_eq!(u16::from_be_bytes(bytes[offset+4..offset+6].try_into().unwrap()),23201);
    let prefix = offset + 7;
    assert!(prefix < bytes.len());
    Some(prefix)
}

struct PartialReset;
impl Drop for PartialReset { fn drop(&mut self) { PARTIAL_DRAW.with(|flag| flag.set(false)); } }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route { Free, HighTicket, NormalLastTicket, Friendship, Paid }
impl Route {
    fn pool(self) -> u16 { match self {Self::NormalLastTicket=>100,Self::Friendship=>200,_=>300} }
    fn kind(self) -> u8 { match self {Self::Free=>1,Self::Paid=>3,_=>4} }
    fn options(self) -> Value {
        json!({"high_times":u8::from(matches!(self,Self::Free|Self::HighTicket|Self::Paid)),
            "normal_times":u8::from(self==Self::NormalLastTicket),
            "friend_times":u8::from(self==Self::Friendship),"allow_gold":self==Self::Paid,"dry_run":false})
    }
    fn request(self) -> Value { json!({"group_id":self.pool(),"times":1,"recruit_type":self.kind()}) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    None, ChipsOnly, Collision, Flag, Tip, MissingAck, EofAfterDraw, CancelAfterDraw,
    PartialOutbound, NewIdMismatch, SourceAfterAck, PolicyAfterAck, MissingNewDetail,
    DefinitelyFull, FullWallet, FullWalletSpend,
    WalletDecreaseBefore,WalletIncreaseBefore,DailyNoProgress,DailyChangedTarget,DailyChangedAccept,DailyInvalidFinish,ForeignPostRole,
}

fn defaults(fields: &[Field]) -> Value {
    fields.iter().map(|field| (field.name.clone(),match field.kind.as_str() {
        "array"=>json!([]),"string"=>json!(""),_=>json!(0),
    })).collect()
}
fn data(command:u16,patch:Value)->Value {
    let codec=Codec::bundled().unwrap();
    let mut value=defaults(&codec.schema.recv[&command.to_string()]);
    value.as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());value
}
fn frame(command:u16,patch:Value)->Vec<u8> {
    let codec=Codec::bundled().unwrap();let data=data(command,patch);
    let body=codec::encode_fields(&codec.schema.recv[&command.to_string()],&data,0).unwrap();
    assert_eq!(codec.decode(command,&body).unwrap().data,data);
    codec::frame(command,&body).unwrap()
}
fn ordinary(id:u32,bid:u32,quantity:u32)->Value {
    let codec=Codec::bundled().unwrap();
    let fields=&codec.schema.recv["10500"].iter().find(|field|field.name=="item_list").unwrap().fields;
    let mut row=defaults(fields);row["id"]=json!(id);row["base_id"]=json!(bid);
    row["quantity"]=json!(quantity);row["pos"]=json!(id);row["bind"]=json!(1);row
}
fn ordinary_update(row:Value)->Value {
    let mut row=row.as_object().unwrap().clone();row.insert("storage".into(),json!(1));
    row.insert("gemstones".into(),json!([]));row.insert("holy_eqm_attr".into(),json!([]));Value::Object(row)
}
fn owned(command:u16,id:u32)->Value {
    let codec=Codec::bundled().unwrap();
    let fields=&codec.schema.recv[&command.to_string()].iter().find(|field|field.name=="partners").unwrap().fields;
    let mut row=defaults(fields);row["partner_id"]=json!(id);
    if command!=11026 {row["bid"]=json!(10101);row["star"]=json!(1);row["lev"]=json!(1);}
    row
}
fn explicit_care(other:u32)->Value {
    let mut care=crate::care::defaults();care["spending"]["day_limit"]=json!(440);
    care["spending"]["reserve"]=json!(0);care["spending"]["categories"]["other"]=json!(other);care
}
fn save_care(store:&Store,other:u32) {
    let snapshot=store.snapshot().unwrap();
    store.save_care(snapshot.revision.as_deref(),None,explicit_care(other)).unwrap();
}
fn external_care_edit(store:&Store,other:u32){
    let before=store.snapshot().unwrap();
    let mut care=explicit_care(other);care["roles"]=before.care["roles"].clone();
    store.inject_external_care_for_test(before.revision.as_deref(),care).unwrap();
    let after=store.snapshot().unwrap();assert_ne!(after.revision,before.revision);
    assert_eq!(after.care["spending"]["categories"]["other"],other);
}
fn equal_replace(path:&Path) {
    let bytes=fs::read(path).unwrap();let retained=path.with_extension("recruit111-original");
    assert!(!retained.exists());fs::rename(path,&retained).unwrap();fs::write(path,bytes).unwrap();
    assert!(retained.exists());assert_eq!(fs::read(path).unwrap(),fs::read(retained).unwrap());
}

fn restore_equal_replaced_source(path: &Path) {
    let retained = path.with_extension("recruit111-original");
    assert_eq!(fs::read(path).unwrap(), fs::read(&retained).unwrap());
    fs::rename(path, path.with_extension("recruit111-replaced")).unwrap();
    fs::rename(retained, path).unwrap();
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DrawRow {
    id:String,state:String,before:String,handoff:Option<String>,wire:Option<String>,
    ack:Option<String>,known:Option<String>,terminal:Option<String>,debit:Option<String>,version:u32,
}
fn draw_rows(path:&Path)->Vec<DrawRow> {
    if !path.exists() {return Vec::new();}
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists:u32=db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='recruit_draw_attempts_v1'",[],|row|row.get(0)).unwrap();
    if exists==0 {return Vec::new();}
    let mut query=db.prepare("SELECT id,state,before_json,handoff_json,wire_json,ack_json,known_json,terminal_json,debit_id,version
        FROM recruit_draw_attempts_v1 ORDER BY id").unwrap();
    let rows=query.query_map([],|row|Ok(DrawRow {id:row.get(0)?,state:row.get(1)?,before:row.get(2)?,
        handoff:row.get(3)?,wire:row.get(4)?,ack:row.get(5)?,known:row.get(6)?,terminal:row.get(7)?,
        debit:row.get(8)?,version:row.get(9)?})).unwrap().collect::<std::result::Result<Vec<_>,_>>().unwrap();
    rows
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Ledger {id:String,category:String,reserved:u32,spent:Option<u32>,income:i64,state:String}
fn ledger(path:&Path)->Vec<Ledger> {
    if !path.exists() {return Vec::new();}
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists:u32=db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='entries'",[],|row|row.get(0)).unwrap();
    if exists==0 {return Vec::new();}
    let mut query=db.prepare("SELECT id,category,reserved,spent,income,state FROM entries ORDER BY id").unwrap();
    let rows=query.query_map([],|row|Ok(Ledger {id:row.get(0)?,category:row.get(1)?,reserved:row.get(2)?,
        spent:row.get(3)?,income:row.get(4)?,state:row.get(5)?})).unwrap()
        .collect::<std::result::Result<Vec<_>,_>>().unwrap();
    rows
}

struct Fixture {
    root:tempfile::TempDir,source:PathBuf,accounts:PathBuf,settings:Store,
    authority:Authority,actor:Option<Actor>,peer:Option<TcpStream>,native_started:Instant,
}
impl Fixture {
    async fn new(route:Route,purpose:Purpose)->Self {
        Self::new_with_reserve(route,purpose,0).await
    }
    async fn new_with_reserve(route:Route,purpose:Purpose,reserve:u32)->Self {
        Self::new_with_source_lock(route,purpose,reserve,false).await
    }
    async fn new_with_imported_lock(route:Route,purpose:Purpose)->Self {
        Self::new_with_source_lock(route,purpose,0,true).await
    }
    #[inline(never)]
    fn new_with_source_lock(route: Route, purpose: Purpose, reserve: u32, existing_lock: bool)
        -> std::pin::Pin<Box<dyn std::future::Future<Output = Self> + Send>> {
        Box::pin(Self::new_with_source_lock_inner(route, purpose, reserve, existing_lock))
    }
    async fn new_with_source_lock_inner(route:Route,purpose:Purpose,reserve:u32,existing_lock:bool)->Self {
        let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();
        fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"recruit":route.options()})).unwrap()).unwrap();
        // These opt-in history fixtures reuse an existing original legacy
        // source lock. Import records its actual ID before any sender runs.
        if existing_lock{fs::write(source.join("unattended.lock"),b"").unwrap();}
        history146::fixture_before_import(&source);
        let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();
        // This is the actual GUI Store entry point, not a fabricated PolicyOrigin.
        if !history146::skip_gui_default() {
            let mut care=explicit_care(if route==Route::Paid {440}else{0});care["spending"]["reserve"]=json!(reserve);
            let snapshot=settings.snapshot().unwrap();
            settings.save_care(snapshot.revision.as_deref(),None,care).unwrap();
        }
        history146::fixture_after_care(&settings);
        let accounts_dir=root.path().join("accounts");fs::create_dir(&accounts_dir).unwrap();
        let accounts=accounts_dir.join("accounts.protected");
        let store=AccountStore::new(accounts.clone());
        let mut new=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);
        new.binding=Some(Binding {rid:7,server_id:"ns_300".into(),name:"Fixture".into()});store.add(None,new).unwrap();
        Self::bind(root,source,accounts,settings,purpose).await
    }
    #[inline(never)]
    fn bind(root: tempfile::TempDir, source: PathBuf, accounts: PathBuf, settings: Store, purpose: Purpose)
        -> std::pin::Pin<Box<dyn std::future::Future<Output = Self> + Send>> {
        Box::pin(Self::bind_inner(root, source, accounts, settings, purpose))
    }
    async fn bind_inner(root:tempfile::TempDir,source:PathBuf,accounts:PathBuf,settings:Store,purpose:Purpose)->Self {
        let snapshot=settings.snapshot().unwrap();
        let execution=ExecutionAdmission::load(&settings,snapshot.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
        let store=AccountStore::new(accounts.clone());let accounts_snapshot=store.snapshot().unwrap();
        let id=accounts_snapshot.accounts[0].id.clone();
        let guard=store.select_batch(accounts_snapshot.revision.as_deref(),std::slice::from_ref(&id)).unwrap()
            .guard_for(&id).unwrap().unwrap();
        let (session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor().await;
        actor.heartbeat_interval=Duration::from_secs(600);
        let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();
        let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
        let authority=Authority::selected(&root.path().join("leases"),session,scope,clock,
            Constraints::role_day(),execution,guard,purpose).await;
        Self {root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
    }
    // Opt-in only: the encoded initial1199 and later peer replies share one
    // scenario epoch/origin. Existing bind() above is deliberately unchanged.
    async fn bind_server_origin315(root:tempfile::TempDir,source:PathBuf,accounts:PathBuf,settings:Store,
        purpose:Purpose,epoch:u32,origin:Instant)->Self {
        let snapshot=settings.snapshot().unwrap();
        let execution=ExecutionAdmission::load(&settings,snapshot.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
        let store=AccountStore::new(accounts.clone());let accounts_snapshot=store.snapshot().unwrap();
        let id=accounts_snapshot.accounts[0].id.clone();
        let guard=store.select_batch(accounts_snapshot.revision.as_deref(),std::slice::from_ref(&id)).unwrap()
            .guard_for(&id).unwrap().unwrap();
        let now=epoch.checked_add(u32::try_from(origin.elapsed().as_secs()).unwrap()).unwrap();
        let (session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(7,now).await;
        actor.heartbeat_interval=Duration::from_secs(600);
        let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
        let authority=Authority::selected(&root.path().join("leases"),session,scope,clock,
            Constraints::role_day(),execution,guard,purpose).await;
        Self {root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started:origin}
    }
    fn journal(&self)->PathBuf {self.source.join("diamond_spending.sqlite3")}
    async fn run(&mut self,route:Route,fault:Fault,original:Option<ReadAdmission>)->Run {
        let actor=self.actor.take().expect("one real Actor::run per fixture binding");
        let mut peer=self.peer.take().unwrap();let cancel=CancellationToken::new();
        let journal=self.journal();
        let _reset=PartialReset;
        PARTIAL_DRAW.with(|flag|flag.set(fault==Fault::PartialOutbound));
        let queued=async {
            let result=self.authority.recruit111_single(original,&cancel).await;
            self.authority.close().await;result
        };
        let server=serve(&mut peer,route,fault,&cancel,self.native_started,
            &self.source,&self.settings,&journal);
        // This is the normal actual Actor event loop, not direct invocation of
        // recruit_single_message or an authority fixture factory.
        let (result,(),trace)=tokio::join!(queued,actor.run(),server);
        Run {result,trace,rows:draw_rows(&self.journal()),entries:ledger(&self.journal())}
    }
    async fn restart(self,purpose:Purpose)->Self {
        let Self {root,source,accounts,settings,authority,actor,peer,..}=self;
        assert!(actor.is_none()&&peer.is_none());drop(authority);
        Self::bind(root,source,accounts,settings,purpose).await
    }
}

struct Run {result:std::result::Result<SingleReport,Error>,trace:Trace111,rows:Vec<DrawRow>,entries:Vec<Ledger>}
impl Run {
    fn settled(&self)->&SingleReport {
        let report=self.result.as_ref().unwrap_or_else(|error|panic!("actual queued draw failed: {error:?}"));
        assert!(report.settled,"{}",report.detail);assert!(!report.pending);assert!(!report.before_wire);report
    }
    fn pending(&self) {
        match &self.result {Ok(report)=>{assert!(!report.settled);assert!(report.pending,"{}",report.detail);},
            Err(error)=>assert_eq!(error.outcome,Outcome::UnknownWrite)}
        assert_eq!(self.rows.len(),1);let row=&self.rows[0];
        assert!(row.handoff.is_some()&&row.wire.is_some());assert!(row.terminal.is_none());
        assert!(!matches!(row.state.as_str(),"not_sent"|"complete"));
    }
}

#[derive(Clone,Debug)]
struct Request111 {command:u16,body:Vec<u8>,complete:bool,signature:bool}
#[derive(Default)]
struct Trace111 {requests:Vec<Request111>,at_wire:Vec<DrawRow>,entries_at_wire:Vec<Ledger>,ack_before_edit:Vec<DrawRow>}
impl Trace111 {
    fn draws(&self)->Vec<&Request111> {self.requests.iter().filter(|request|request.command==23201).collect()}
    fn commands(&self)->Vec<u16> {self.requests.iter().map(|r|r.command).collect()}
}
async fn fill(peer:&mut TcpStream,bytes:&mut [u8])->usize {
    let mut filled=0;
    while filled<bytes.len() {
        match tokio::time::timeout(edges127::peer_wait(),peer.read(&mut bytes[filled..])).await.expect("actual native peer deadline") {
            Ok(0)=>break,Ok(count)=>filled+=count,
            Err(error) if matches!(error.kind(),std::io::ErrorKind::ConnectionReset|std::io::ErrorKind::ConnectionAborted|std::io::ErrorKind::BrokenPipe)=>break,
            Err(error)=>panic!("native peer receive: {error}"),
        }
    }
    filled
}
async fn next(peer:&mut TcpStream)->Option<Request111> {
    let codec=Codec::bundled().unwrap();let mut signature=false;let mut original_signature=None;
    loop {
        let mut header=[0;4];let received=fill(peer,&mut header).await;
        if received==0 {return None;}assert_eq!(received,4,"partial frame header");
        let size=u32::from_be_bytes(header) as usize;assert!((2..=1024*1024).contains(&size));
        let mut command=[0;2];assert_eq!(fill(peer,&mut command).await,2);
        let command=u16::from_be_bytes(command);let mut body=vec![0;size-2];
        let received=fill(peer,&mut body).await;let complete=received==body.len();body.truncate(received);
        if command==1197 {
            assert!(complete);assert!(!signature);signature=true;
            let mut used=0;let value=codec::decode_fields(&codec.schema.send["1197"],&body,&mut used,0).unwrap();
            assert_eq!(used,body.len());
            assert!(value["code"].as_u64().and_then(|value|u16::try_from(value).ok()).is_some());
            original_signature=Some(value);continue;
        }
        assert_eq!(signature,needs_signature(command));
        if signature {
            let original=original_signature.as_ref().unwrap();
            let index=original["idx"].as_u64().and_then(|value|u32::try_from(value).ok()).unwrap();
            let time=original["time"].as_u64().and_then(|value|u32::try_from(value).ok()).unwrap();
            assert_eq!(original,&signing_fields(command,index,time));
        }
        return Some(Request111 {command,body,complete,signature});
    }
}
fn decoded(request:&Request111)->Value {
    assert!(request.complete);let codec=Codec::bundled().unwrap();let mut used=0;
    let value=codec::decode_fields(&codec.schema.send[&request.command.to_string()],&request.body,&mut used,0).unwrap();
    assert_eq!(used,request.body.len());assert_eq!(codec.encode(request.command,&value).unwrap(),request.body);value
}

struct NativeWorld {route:Route,fault:Fault,after:bool,wallet:Value,items:Vec<Value>,new_id:u32,mixed:Option<mixed_payment::Payment>}
impl NativeWorld {
    fn new(route:Route,fault:Fault)->Self {
        let mut items=vec![ordinary(100,10401,1),ordinary(102,10409,5)];
        if route!=Route::Paid {items.push(ordinary(101,10403,2));}
        let mixed=if route==Route::Paid {mixed_payment::scenario()}else{None};
        Self {route,fault,after:false,wallet:data(10302,json!({"lev":80,
            "gold":mixed.map_or(10_000,|pay|pay.gold),"red_gold":mixed.map_or(0,|pay|pay.red),
            "coin":5000,"activity":1,"friend_point":200,"hero_exp":100,"recruit_hero":999,"recruithigh_hero":888})),
            items,new_id:9001,mixed}
    }
    fn pools(&self)->Value {
        json!({"recruit_list":([100,200,300].iter().map(|id|json!({"group_id":id,
            "draw_list":[{"times":1,"kv_list":[{"key":4,"val":u8::from(self.route==Route::Free&&*id==300&&!self.after),"str_val":""},
                {"key":5,"val":if self.route==Route::Free&&*id==300&&self.after {NOW+3600}else{0},"str_val":""}]}]})).collect::<Vec<_>>())})
    }
    fn roster_ids(&self)->Vec<u32> {
        let mut ids=vec![1,2];if self.after&&self.fault!=Fault::ChipsOnly {ids.push(self.new_id);}ids
    }
    fn mutate(&mut self)->Vec<u8> {
        let mut bytes=Vec::new();let collision=self.fault==Fault::Collision;
        let mut rewards=vec![json!({"base_id":20101,"num":3})];
        match self.route {
            Route::Free=>{}
            Route::HighTicket=>{
                let row=self.items.iter_mut().find(|row|row["id"]==101).unwrap();row["quantity"]=json!(1);
                bytes.extend(frame(10512,json!({"item_list":[ordinary_update(row.clone())]})));
                if collision {row["quantity"]=json!(2);bytes.extend(frame(10512,json!({"item_list":[ordinary_update(row.clone())]})));
                    rewards.push(json!({"base_id":10403,"num":1}));}
            }
            Route::NormalLastTicket=>{
                self.items.retain(|row|row["id"]!=100);
                bytes.extend(frame(10511,json!({"item_list":[{"storage":1,"id":100,"pos":100}]})));
            }
            Route::Friendship=>{
                self.wallet["friend_point"]=json!(100);bytes.extend(frame(10305,json!({"assets":[{"label":14,"val":100}]})));
                if collision {self.wallet["friend_point"]=json!(200);bytes.extend(frame(10305,json!({"assets":[{"label":14,"val":200}]})));
                    rewards.push(json!({"base_id":14,"num":100}));}
            }
            Route::Paid=>{
                if let Some(pay)=self.mixed {
                    for (id,key,before,debit) in [(3,"gold",pay.gold,pay.gold_debit),(4,"red_gold",pay.red,pay.red_debit)] {
                        if debit==0 {continue;}
                        self.wallet[key]=json!(before.checked_sub(debit).unwrap());
                        bytes.extend(frame(10305,json!({"assets":[{"label":id,"val":self.wallet[key]}]})));
                        if collision {
                            self.wallet[key]=json!(before);
                            bytes.extend(frame(10305,json!({"assets":[{"label":id,"val":before}]})));
                            rewards.push(json!({"base_id":id,"num":debit}));
                        }
                    }
                } else {
                    self.wallet["gold"]=json!(9780);bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":9780}]})));
                    if collision {self.wallet["gold"]=json!(10_000);bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":10_000}]})));
                        rewards.push(json!({"base_id":3,"num":220}));}
                }
            }
        }
        let (gain,score)=match self.route.pool(){100=>(1000,1),200=>(2000,2),_=>(5000,20)};
        self.wallet["hero_exp"]=json!(100+gain);self.wallet["recruit_hero"]=json!(999+score);
        if !matches!(self.fault,Fault::FullWallet|Fault::FullWalletSpend) {
            bytes.extend(frame(10305,json!({"assets":[{"label":22,"val":100+gain},{"label":23,"val":999+score}]})));
        }
        let reward=ordinary(201,20101,3);self.items.push(reward.clone());
        let mut added=vec![ordinary_update(reward)];let chips=self.fault==Fault::ChipsOnly;
        if chips {
            let reward=ordinary(202,24500,5);self.items.push(reward.clone());added.push(ordinary_update(reward));
            rewards.push(json!({"base_id":24500,"num":5}));
        } else {rewards.push(json!({"base_id":24000,"num":1}));}
        bytes.extend(frame(10510,json!({"item_list":added})));
        if !chips {
            let mut row=owned(11001,self.new_id);
            if self.fault==Fault::NewIdMismatch {row["bid"]=json!(10201);}
            bytes.extend(frame(11001,json!({"partners":[row]})));
        }
        if matches!(self.fault,Fault::FullWallet|Fault::FullWalletSpend) {
            if self.fault==Fault::FullWalletSpend {self.wallet["gold"]=json!(9780);}
            self.wallet["hero_exp"]=json!(100);
            bytes.extend(frame(10302,self.wallet.clone()));
        }
        if self.route==Route::Free {bytes.extend(frame(23202,json!({"group_id":300,"free_times":0,"free_cd_end":NOW+3600})));}
        bytes.extend(frame(23201,json!({"group_id":self.route.pool(),"times":1,
            "flag":if self.fault==Fault::Flag {4294967295u32}else{0},"rewards":rewards,
            "partner_bids":if chips{json!([])}else{json!([{"partner_bid":10101,"init_star":1}])},
            "partner_chips":if chips{json!([{"partner_bid":10101,"chip_bid":24500,"chip_num":5}])}else{json!([])},
            "must_five_num":0})));
        if matches!(self.fault,Fault::FullWallet|Fault::FullWalletSpend) {
            let mut change=defaults(&Codec::bundled().unwrap().schema.recv["11007"][0].fields);
            change["partner_id"]=json!(self.new_id);
            bytes.extend(frame(11007,json!({"ref_partners":[change]})));
            bytes.extend(frame(26400,json!({})));
            bytes.extend(frame(26420,json!({})));
            bytes.extend(codec::frame(30600,&[0,0,1]).unwrap());
        }
        self.after=true;bytes
    }
    fn response(&self,request:&Request111,started:Instant)->Vec<u8> {
        let values=decoded(request);
        match request.command {
            1199=>frame(1199,json!({"time":NOW+started.elapsed().as_secs() as u32})),
            10300=>{let mut bytes=frame(10301,json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80}));
                bytes.extend(frame(10302,self.wallet.clone()));bytes},
            10905=>frame(10905,json!({"world_lev":80})),
            13000=>frame(13000,json!({"max_dun_id":10020})),
            23200=>frame(23200,self.pools()),
            23204=>frame(23204,json!({"recruit_group":[]})),
            10500=>{
                let normal:Vec<_>=self.items.iter().filter(|row|row["base_id"]!=10409).cloned().collect();
                let special:Vec<_>=self.items.iter().filter(|row|row["base_id"]==10409).cloned().collect();
                let mut bytes=frame(10500,json!({"volume":100,"item_list":normal}));
                bytes.extend(frame(10504,json!({"item_list":special})));bytes
            }
            11025=>{
                let ids=self.roster_ids();let capacity=if self.fault==Fault::DefinitelyFull {2}else{10};
                let mut bytes=frame(11025,json!({"sort_type":0,"num":capacity,"partners":[owned(11025,ids[0])]}));
                bytes.extend(frame(11025,json!({"sort_type":1,"num":capacity,
                    "partners":ids[1..].iter().map(|id|owned(11025,*id)).collect::<Vec<_>>()})));bytes
            }
            11026=>{
                let ids=values["partner_ids"].as_array().unwrap();assert!(!ids.is_empty()&&ids.len()<=151);
                let rows=ids.iter().map(|row|row["partner_id"].as_u64().unwrap() as u32)
                    .filter(|id|!(self.after&&self.fault==Fault::MissingNewDetail&&*id==self.new_id))
                    .map(|id|{assert!(self.roster_ids().contains(&id));owned(11026,id)}).collect::<Vec<_>>();
                frame(11026,json!({"partners":rows}))
            }
            11213=>{assert_eq!(values,json!({"type_list":[{"type":0},{"type":1},{"type":28}]}));
                frame(11213,json!({"info":([0,1,28].iter().map(|mode|json!({"type":mode,
                    "formation_type":1,"pos_info":[{"pos":6,"id":1}],"hallows_id":0})).collect::<Vec<_>>())}))},
            26425=>frame(26425,json!({"con_list":[],"res_list":[]})),
            10353=>frame(10353,json!({"partnerlist":[]})),
            10400=>frame(10400,json!({"quest_list":[{"id":90003,"finish":u8::from(self.after),"accept_time":NOW,
                "progress":[{"id":1,"finish":u8::from(self.after),"target":0,"target_val":3,
                    "value":if self.after{3}else{2},"ext_data":[]}]}]})),
            command=>panic!("unexpected native query {command}; no purchases/cleanup/alternate draw allowed"),
        }
    }
}

async fn serve(peer:&mut TcpStream,route:Route,fault:Fault,cancel:&CancellationToken,started:Instant,
    source:&Path,settings:&Store,journal:&Path)->Trace111 {
    let mut world=NativeWorld::new(route,fault);let mut trace=Trace111::default();let mut edited=false;
    if fault==Fault::WalletIncreaseBefore {world.wallet["gold"]=json!(100);}
    while let Some(request)=next(peer).await {
        let command=request.command;trace.requests.push(request.clone());
        if command==23201 {
            assert!(!world.after,"a second write may not retry the original attempt");
            trace.at_wire=draw_rows(journal);trace.entries_at_wire=ledger(journal);
            assert_eq!(trace.at_wire.len(),1);let row=&trace.at_wire[0];
            assert_eq!(row.state,"wire_entered");assert!(row.handoff.is_some()&&row.wire.is_some());
            assert!(row.ack.is_none()&&row.known.is_none()&&row.terminal.is_none());
            if !request.complete {
                assert_eq!(fault,Fault::PartialOutbound);assert!(request.signature);
                let exact=Codec::bundled().unwrap().encode(23201,&route.request()).unwrap();
                assert_eq!(request.body.len(),1);assert_eq!(request.body,exact[..1]);return trace;
            }
            assert_eq!(decoded(&request),route.request());
            if route==Route::Paid {
                assert_eq!(trace.entries_at_wire.len(),1);let debit=&trace.entries_at_wire[0];
                assert_eq!(debit.category,"other");assert_eq!(debit.reserved,220);assert_eq!(debit.spent,None);
                assert_eq!(debit.state,"pending");assert_eq!(row.debit.as_ref(),Some(&debit.id));
            } else {assert!(trace.entries_at_wire.is_empty());assert!(row.debit.is_none());}
            match fault {
                Fault::Tip=>{peer.write_all(&frame(12741,json!({"msg":"native uncorrelated capacity tip"}))).await.unwrap();continue;}
                Fault::MissingAck=>continue,
                Fault::EofAfterDraw=>{peer.shutdown().await.unwrap();return trace;}
                Fault::CancelAfterDraw=>{cancel.cancel();continue;}
                _=>{}
            }
            peer.write_all(&world.mutate()).await.unwrap();continue;
        }
        assert!(request.complete);
        assert!(!matches!(command,11075|11076|11015|11008|23212),"unexpected mutation");
        if world.after&&!edited&&command==1199&&matches!(fault,Fault::SourceAfterAck|Fault::PolicyAfterAck) {
            trace.ack_before_edit=draw_rows(journal);assert_eq!(trace.ack_before_edit.len(),1);
            assert!(trace.ack_before_edit[0].ack.is_some(),"actual original ACK must be journaled before new postread");
            if fault==Fault::SourceAfterAck {equal_replace(&source.join("task_params.json"));}
            else {external_care_edit(settings,0);}
            edited=true;
        }
        edges127::before_response(&request,&mut world).await;
        let mut bytes=edges127::extra_response(&request,&world,started).unwrap_or_else(||world.response(&request,started));
        if !world.after && command==10300 {
            match fault {
                Fault::WalletDecreaseBefore=>{world.wallet["gold"]=json!(300);
                    bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":300}]})));},
                Fault::WalletIncreaseBefore=>{world.wallet["gold"]=json!(10_000);
                    bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":10_000}]})));},
                _=>{}
            }
        }
        if world.after && command==10400 {
            if fault==Fault::DailyNoProgress {bytes=frame(10400,json!({"quest_list":[{"id":90003,"finish":0,"accept_time":NOW,
                "progress":[{"id":1,"finish":0,"target":0,"target_val":3,"value":2,"ext_data":[]}]}]}));}
            if fault==Fault::DailyChangedTarget {bytes=frame(10400,json!({"quest_list":[{"id":90003,"finish":0,"accept_time":NOW,
                "progress":[{"id":1,"finish":0,"target":0,"target_val":4,"value":3,"ext_data":[]}]}]}));}
            if matches!(fault,Fault::DailyChangedAccept|Fault::DailyInvalidFinish) {
                bytes=frame(10400,json!({"quest_list":[{"id":90003,"finish":if fault==Fault::DailyInvalidFinish {255}else{1},
                    "accept_time":if fault==Fault::DailyChangedAccept {NOW+1}else{NOW},
                    "progress":[{"id":1,"finish":1,"target":0,"target_val":3,"value":3,"ext_data":[]}]}]}));
            }
        }
        if world.after && command==10300 && fault==Fault::ForeignPostRole {
            bytes=frame(10301,json!({"rid":8,"srv_id":"ns_300","name":"Fixture","lev":80}));
            bytes.extend(frame(10302,world.wallet.clone()));
        }
        match peer.write_all(&bytes).await {Ok(())=>{},Err(error) if matches!(error.kind(),
            std::io::ErrorKind::BrokenPipe|std::io::ErrorKind::ConnectionReset|std::io::ErrorKind::ConnectionAborted)=>break,
            Err(error)=>panic!("native response write: {error}")}
    }
    trace
}

fn assert_complete(run:&Run,route:Route,income:u32) {
    let report=run.settled();assert_eq!(run.trace.draws().len(),1);assert_eq!(run.rows.len(),1);
    let row=&run.rows[0];assert_eq!(report.attempt.as_deref(),Some(row.id.as_str()));assert_eq!(row.state,"complete");
    assert!(row.handoff.is_some()&&row.wire.is_some()&&row.ack.is_some()&&row.known.is_some()&&row.terminal.is_some());
    assert_eq!(row.version,5);
    let before:Value=serde_json::from_str(&row.before).unwrap();assert_eq!(before["request"],route.request());
    assert!(before["proposal"]["slotAdmission"].get("BoundedSingleAttempt").is_some());
    let commands=run.trace.commands();let draw=commands.iter().position(|command|*command==23201).unwrap();
    assert!(!commands.contains(&23204));
    assert!(commands[..draw].contains(&10300));
    assert!(!commands[draw+1..].contains(&10300));
    for command in [1199,23200,10500,11025,11026] {
        assert!(commands[..draw].contains(&command),"missing original before {command}");
        assert!(commands[draw+1..].contains(&command),"missing independent after {command}");
    }
    assert_eq!(commands.last(),Some(&1199));
    if route==Route::Paid {assert_eq!(run.entries.len(),1);let debit=&run.entries[0];
        assert_eq!((debit.reserved,debit.spent,debit.income,debit.state.as_str()),(220,Some(220),i64::from(income),"confirmed"));}
    else {assert!(run.entries.is_empty());assert!(row.debit.is_none());}
}

#[tokio::test]
async fn recruit_daily_full_wallet_before_ack_requires_exact_no_spend() {
    let mut fixture=Fixture::new(Route::Free,Purpose::Daily).await;
    let run=fixture.run(Route::Free,Fault::FullWallet,None).await;
    assert_complete(&run,Route::Free,0);
    assert!(run.settled().facts.as_ref().unwrap()["facts"]["gross"]["grossRewards"].get("22").is_none());
    let mut fixture=Fixture::new(Route::Free,Purpose::Daily).await;
    let run=fixture.run(Route::Free,Fault::FullWalletSpend,None).await;
    run.pending();
}
#[tokio::test]
async fn recruit111_queued_free_single_has_actual_positive_new_id_and_durable_zero_debit_attempt() {
    let mut fixture=Fixture::new(Route::Free,Purpose::Manual).await;
    let run=fixture.run(Route::Free,Fault::None,None).await;assert_complete(&run,Route::Free,0);
    let facts=run.settled().facts.as_ref().unwrap();
    assert_eq!(facts["facts"]["gross"]["newOwnedIds"],json!([9001]));
    assert_eq!(facts["facts"]["gross"]["freeQuotaUsed"],1);
    assert!(!fixture.root.path().join("free-rewards-v1.sqlite3").exists());
}

#[tokio::test]
async fn recruit111_queued_ticket_update_and_original_last_stack_removal_use_type4() {
    for route in [Route::HighTicket,Route::NormalLastTicket] {
        let mut fixture=Fixture::new(route,Purpose::Manual).await;
        let run=fixture.run(route,Fault::None,None).await;assert_complete(&run,route,0);
        assert!(run.entries.is_empty());assert_eq!(run.trace.draws()[0].body,Codec::bundled().unwrap().encode(23201,&route.request()).unwrap());
    }
}

#[tokio::test]
async fn recruit111_queued_friendship_is_exact100_and_not_a_diamond_receipt() {
    let mut fixture=Fixture::new(Route::Friendship,Purpose::Manual).await;
    let run=fixture.run(Route::Friendship,Fault::None,None).await;assert_complete(&run,Route::Friendship,0);
}

#[tokio::test]
async fn recruit111_queued_paid_is_exact_type3_220_under_actual_saved_gui_policy_other440() {
    let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;
    let run=fixture.run(Route::Paid,Fault::None,None).await;assert_complete(&run,Route::Paid,0);
    assert_eq!(run.trace.entries_at_wire.len(),1);assert_eq!(run.trace.entries_at_wire[0].state,"pending");
}

#[tokio::test]
async fn recruit111_queued_chips_only_has_no_fabricated_owned_instance_and_one_chip_gain() {
    let mut fixture=Fixture::new(Route::HighTicket,Purpose::Manual).await;
    let run=fixture.run(Route::HighTicket,Fault::ChipsOnly,None).await;assert_complete(&run,Route::HighTicket,0);
    let known:Value=serde_json::from_str(run.rows[0].known.as_ref().unwrap()).unwrap();
    assert_eq!(known["facts"]["gross"]["newOwnedIds"],json!([]));
    assert_eq!(known["facts"]["gross"]["grossRewards"]["24500"],5);
}

#[tokio::test]
async fn recruit111_queued_same_resource_reward_requires_gross_ticket_friendship_and_gold_chains() {
    for route in [Route::HighTicket,Route::Friendship,Route::Paid] {
        let mut fixture=Fixture::new(route,Purpose::Manual).await;
        let run=fixture.run(route,Fault::Collision,None).await;
        assert_complete(&run,route,if route==Route::Paid{220}else{0});
    }
}

#[tokio::test]
async fn recruit111_queued_native_flag_is_not_interpreted_as_rejection_or_retry() {
    let mut fixture=Fixture::new(Route::HighTicket,Purpose::Manual).await;
    let run=fixture.run(Route::HighTicket,Fault::Flag,None).await;assert_complete(&run,Route::HighTicket,0);
}

#[tokio::test]
async fn recruit111_queued_tip_missing_ack_cancel_and_eof_keep_the_same_wire_attempt_pending() {
    for fault in [Fault::Tip,Fault::MissingAck,Fault::CancelAfterDraw,Fault::EofAfterDraw] {
        let mut fixture=Fixture::new(Route::HighTicket,Purpose::Manual).await;
        let run=fixture.run(Route::HighTicket,fault,None).await;run.pending();
        assert_eq!(run.trace.draws().len(),1);assert!(run.rows[0].known.is_none());assert!(run.rows[0].ack.is_none());
    }
}

#[tokio::test]
async fn recruit111_queued_actual_partial_outbound_prefix_remains_entered_pending_not_not_sent() {
    let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;
    let run=fixture.run(Route::Paid,Fault::PartialOutbound,None).await;run.pending();
    assert_eq!(run.trace.draws().len(),1);assert!(!run.trace.draws()[0].complete);
    assert_eq!(run.trace.draws()[0].body.len(),1);assert!(run.rows[0].ack.is_none());
    assert_eq!(run.entries.len(),1);assert_eq!(run.entries[0].state,"pending");assert_eq!(run.entries[0].spent,None);
}

#[tokio::test]
async fn recruit111_queued_template_mismatch_and_missing_solicited_new_detail_never_settle() {
    for fault in [Fault::NewIdMismatch,Fault::MissingNewDetail] {
        let mut fixture=Fixture::new(Route::HighTicket,Purpose::Manual).await;
        let run=fixture.run(Route::HighTicket,fault,None).await;run.pending();
        assert!(run.rows[0].ack.is_some());assert!(run.rows[0].known.is_none());assert_eq!(run.trace.draws().len(),1);
    }
}

#[tokio::test]
async fn recruit111_queued_current_source_and_policy_edits_preserve_old_ack_but_block_postreads() {
    for fault in [Fault::SourceAfterAck,Fault::PolicyAfterAck] {
        let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;
        let run=fixture.run(Route::Paid,fault,None).await;run.pending();
        assert_eq!(run.trace.ack_before_edit.len(),1);assert!(run.rows[0].ack.is_some());
        assert_eq!(run.rows[0].ack,run.trace.ack_before_edit[0].ack);assert_eq!(run.trace.draws().len(),1);
        assert!(run.rows[0].known.is_none());
        if fault==Fault::SourceAfterAck {assert!(fixture.source.join("task_params.recruit111-original").exists());}
    }
}

#[tokio::test]
async fn recruit111_queued_original_admission_cannot_adopt_later_gui_policy_or_equal_byte_source() {
    for edit_source in [false,true] {
        let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;
        let original=fixture.authority.queued_original().await;
        if edit_source {equal_replace(&fixture.source.join("task_params.json"));}else{save_care(&fixture.settings,0);}
        let run=fixture.run(Route::Paid,Fault::None,Some(original)).await;
        assert!(run.result.is_err());assert_eq!(run.result.as_ref().err().unwrap().outcome,Outcome::NotSent);
        assert!(run.trace.requests.is_empty());assert!(run.rows.is_empty());assert!(run.entries.is_empty());
    }
}

#[tokio::test]
async fn recruit111_queued_restart_observes_original_pending_and_emits_no_second_draw() {
    let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;
    let first=fixture.run(Route::Paid,Fault::MissingAck,None).await;first.pending();
    let original_rows=first.rows.clone();let original_entries=first.entries.clone();
    let mut restarted=fixture.restart(Purpose::Manual).await;
    let second=restarted.run(Route::Paid,Fault::None,None).await;
    assert!(second.trace.draws().is_empty());assert_eq!(second.rows,original_rows);assert_eq!(second.entries,original_entries);
    match second.result {Ok(report)=>{assert!(!report.settled);assert!(report.pending);},Err(_)=>{}}
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let journal=Journal::for_role(&restarted.journal(),&identity,7,"ns_300").unwrap();
    let pending=journal.recruit_pending().unwrap();assert_eq!(pending.len(),1);
    assert_eq!(pending[0]["id"],original_rows[0].id);assert_eq!(pending[0]["replayAuthorized"],false);
}

#[tokio::test]
async fn recruit111_queued_daily_90003_advances_only_after_actual_single_settlement() {
    let mut fixture=Fixture::new(Route::HighTicket,Purpose::Daily).await;
    let run=fixture.run(Route::HighTicket,Fault::None,None).await;assert_complete(&run,Route::HighTicket,0);
    let commands=run.trace.commands();assert_eq!(commands.iter().filter(|command|**command==10400).count(),2);
    let known:Value=serde_json::from_str(run.rows[0].known.as_ref().unwrap()).unwrap();
    assert_eq!(known["facts"]["dailyProgress"]["before"],2);
    assert_eq!(known["facts"]["dailyProgress"]["after"],3);
    assert_eq!(known["facts"]["dailyProgress"]["target"],3);
}

#[tokio::test]
async fn recruit111_queued_paid_reservation_uses_actual_final_wallet_updates_not_baseline() {
    let mut fixture=Fixture::new_with_reserve(Route::Paid,Purpose::Manual,100).await;
    let run=fixture.run(Route::Paid,Fault::WalletDecreaseBefore,None).await;
    assert!(run.trace.draws().is_empty());assert!(run.rows.is_empty());assert!(run.entries.is_empty());
    assert!(run.result.is_err());
    let mut increased=Fixture::new(Route::Paid,Purpose::Manual).await;
    let run=increased.run(Route::Paid,Fault::WalletIncreaseBefore,None).await;
    assert_complete(&run,Route::Paid,0);
}

#[tokio::test]
async fn recruit111_queued_wrong_daily_progress_and_foreign_post_role_stay_original_pending() {
    for fault in [Fault::DailyNoProgress,Fault::DailyChangedTarget,Fault::DailyChangedAccept,Fault::DailyInvalidFinish] {
        let mut fixture=Fixture::new(Route::HighTicket,Purpose::Daily).await;
        let run=fixture.run(Route::HighTicket,fault,None).await;run.pending();
        assert_eq!(run.trace.draws().len(),1);assert!(run.rows[0].known.is_none());
    }
    let mut fixture=Fixture::new(Route::HighTicket,Purpose::Manual).await;
    let run=fixture.run(Route::HighTicket,Fault::ForeignPostRole,None).await;run.pending();
    assert_eq!(run.trace.draws().len(),1);assert!(run.rows[0].known.is_none());
}

#[tokio::test]
async fn recruit111_queued_definitely_full_returns_cleanup_required_without_buying_or_drawing() {
    let mut fixture=Fixture::new(Route::HighTicket,Purpose::Manual).await;
    let run=fixture.run(Route::HighTicket,Fault::DefinitelyFull,None).await;
    assert!(run.trace.draws().is_empty());assert!(run.rows.is_empty());assert!(run.entries.is_empty());
    let report=run.result.as_ref().unwrap();assert!(!report.settled);assert!(!report.pending);
    assert!(report.detail.contains("Cleanup")||report.detail.contains("cleanup"));
    let requirement=report.cleanup_required.as_ref().expect("typed native cleanup requirement");
    assert_eq!(requirement.required_free_slots,1);assert_eq!(requirement.observed_capacity,Some(2));
    assert_eq!(requirement.observed_occupancy,Some(2));
}

fn original_journal(fixture:&Fixture,row:&DrawRow)->Journal {
    let before:Value=serde_json::from_str(&row.before).unwrap();
    let identity=crate::spending::identity(before["account"].as_str().unwrap(),before["channel"].as_str().unwrap(),
        before["rid"].as_u64().and_then(|rid|u32::try_from(rid).ok()).unwrap(),before["server"].as_str().unwrap()).unwrap();
    Journal::for_role(&fixture.journal(),&identity,7,"ns_300").unwrap()
}
fn replace_value(raw:&str,old:&Value,new:&Value)->String {
    let old=serde_json::to_string(old).unwrap();let new=serde_json::to_string(new).unwrap();
    assert_eq!(raw.matches(&old).count(),1,"tamper must target one exact interior value");
    raw.replacen(&old,&new,1)
}
fn restore_draw(db:&Connection,row:&DrawRow) {
    db.execute("UPDATE recruit_draw_attempts_v1 SET before_json=?,handoff_json=?,wire_json=?,ack_json=?,known_json=?,terminal_json=? WHERE id=?",
        rusqlite::params![row.before,row.handoff,row.wire,row.ack,row.known,row.terminal,row.id]).unwrap();
}
fn rejected_without_panic(journal:&Journal,path:&Path) {
    let mutated=draw_rows(path);
    let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||journal.recruit_pending()))
        .expect("malformed original SQLite row must return Storage without panicking");
    assert!(matches!(result,Err(crate::economic::Error::Storage)));
    let before:Value=serde_json::from_str(&mutated[0].before).unwrap();
    let gate=crate::spending::Gate::new(path,before["account"].as_str().unwrap(),before["channel"].as_str().unwrap(),
        u32::try_from(before["rid"].as_u64().unwrap()).unwrap(),before["server"].as_str().unwrap(),crate::spending::Policy::default()).unwrap();
    let original_entries=ledger(path);
    let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||gate.begin("other",1,1_000_000,
        before["timestamp"].as_i64().unwrap(),crate::spending::Options::default())))
        .expect("old spending entry point must return Storage without panicking");
    assert!(matches!(result,Err(crate::spending::Error::Storage)));
    assert_eq!(ledger(path),original_entries,"a malformed recruit row cannot create an old-feature debit");
    assert_eq!(draw_rows(path),mutated,"rejected evidence must remain untouched");
}

#[tokio::test]
async fn recruit111_actual_sqlite_historical_packet_exact_key_set_never_panics() {
    let mut fixture=Fixture::new(Route::HighTicket,Purpose::Manual).await;
    let run=fixture.run(Route::HighTicket,Fault::None,None).await;assert_complete(&run,Route::HighTicket,0);
    let row=&run.rows[0];let journal=original_journal(&fixture,row);
    assert!(journal.recruit_pending().unwrap().is_empty());
    let db=Connection::open(fixture.journal()).unwrap();let before:Value=serde_json::from_str(&row.before).unwrap();
    let packet=&before["original_before"]["walletBase"];
    for key in ["sequence","command","body","tail","data"] {
        restore_draw(&db,row);let mut changed=packet.as_object().unwrap().clone();
        let value=changed.remove(key).unwrap();changed.insert("unexpected".into(),value);assert_eq!(changed.len(),5);
        let raw=replace_value(&row.before,packet,&Value::Object(changed));
        let original_hash=hash(row.before.as_bytes());let changed_hash=hash(raw.as_bytes());
        db.execute("UPDATE recruit_draw_attempts_v1 SET before_json=?,handoff_json=?,wire_json=?,ack_json=?,known_json=?,terminal_json=? WHERE id=?",
            rusqlite::params![raw,row.handoff.as_ref().unwrap().replace(&original_hash,&changed_hash),
                row.wire.as_ref().unwrap().replace(&original_hash,&changed_hash),row.ack.as_ref().unwrap().replace(&original_hash,&changed_hash),
                row.known.as_ref().unwrap().replace(&original_hash,&changed_hash),row.terminal.as_ref().unwrap().replace(&original_hash,&changed_hash),row.id]).unwrap();
        rejected_without_panic(&journal,&fixture.journal());
    }
    restore_draw(&db,row);assert!(journal.recruit_pending().unwrap().is_empty());
}

#[tokio::test]
async fn recruit111_actual_sqlite_historical_short_signature_lengths_never_panic() {
    let mut fixture=Fixture::new(Route::HighTicket,Purpose::Manual).await;
    let run=fixture.run(Route::HighTicket,Fault::None,None).await;assert_complete(&run,Route::HighTicket,0);
    let row=&run.rows[0];let journal=original_journal(&fixture,row);let db=Connection::open(fixture.journal()).unwrap();
    let original:Value=serde_json::from_str(row.wire.as_ref().unwrap()).unwrap();
    let wire:Vec<u8>=serde_json::from_value(original["facts"]["wire"].clone()).unwrap();
    let mut variants=Vec::new();
    for length in [0u32,1,2,u32::MAX] {let mut bytes=wire.clone();bytes[..4].copy_from_slice(&length.to_be_bytes());variants.push(bytes);}
    variants.push(wire[..5].to_vec());
    for bytes in variants {
        restore_draw(&db,row);let raw=replace_value(row.wire.as_ref().unwrap(),&original["facts"]["wire"],&json!(bytes));
        db.execute("UPDATE recruit_draw_attempts_v1 SET wire_json=? WHERE id=?",rusqlite::params![raw,row.id]).unwrap();
        rejected_without_panic(&journal,&fixture.journal());
    }
    restore_draw(&db,row);assert!(journal.recruit_pending().unwrap().is_empty());
}

#[tokio::test]
async fn recruit111_actual_sqlite_original_wire_ack_and_publication_chain_are_exact() {
    let mut fixture=Fixture::new(Route::HighTicket,Purpose::Manual).await;
    let run=fixture.run(Route::HighTicket,Fault::None,None).await;assert_complete(&run,Route::HighTicket,0);
    let row=&run.rows[0];let journal=original_journal(&fixture,row);let db=Connection::open(fixture.journal()).unwrap();
    for (column,raw,path,replacement) in [
        ("handoff_json",row.handoff.as_ref().unwrap(),vec!["facts"],json!({"before1197":false})),
        ("wire_json",row.wire.as_ref().unwrap(),vec!["facts"],json!({"command":23201,"body":[],"floor":0,"serial":2,"wire":[]})),
        ("ack_json",row.ack.as_ref().unwrap(),vec!["facts","packet"],json!({"sequence":1,"command":23201,"body":[],"tail":[],"data":{}})),
        ("terminal_json",row.terminal.as_ref().unwrap(),vec!["facts"],json!({"changedPublication":true})),
    ] {
        restore_draw(&db,row);let parsed:Value=serde_json::from_str(raw).unwrap();
        let mut old=&parsed;for part in path {old=&old[part];}
        let changed=replace_value(raw,old,&replacement);
        db.execute(&format!("UPDATE recruit_draw_attempts_v1 SET {column}=? WHERE id=?"),rusqlite::params![changed,row.id]).unwrap();
        rejected_without_panic(&journal,&fixture.journal());
    }
    restore_draw(&db,row);assert!(journal.recruit_pending().unwrap().is_empty());
}

#[tokio::test]
async fn recruit111_actual_sqlite_matching_edited_income_or_overflow_cannot_override_gross_proof() {
    let mut fixture=Fixture::new(Route::Paid,Purpose::Manual).await;
    let run=fixture.run(Route::Paid,Fault::Collision,None).await;assert_complete(&run,Route::Paid,220);
    let row=&run.rows[0];let journal=original_journal(&fixture,row);let db=Connection::open(fixture.journal()).unwrap();
    for income in [221u64,u64::from(u32::MAX)+1] {
        restore_draw(&db,row);let mut changed=Vec::new();
        for raw in [row.known.as_ref().unwrap(),row.terminal.as_ref().unwrap()] {
            let parsed:Value=serde_json::from_str(raw).unwrap();let mut facts=parsed["facts"].clone();
            facts["grossGoldIncome"]=json!(income);changed.push(replace_value(raw,&parsed["facts"],&facts));
        }
        db.execute("UPDATE recruit_draw_attempts_v1 SET known_json=?,terminal_json=? WHERE id=?",
            rusqlite::params![changed[0],changed[1],row.id]).unwrap();
        db.execute("UPDATE entries SET income=? WHERE id=?",rusqlite::params![i64::try_from(income).unwrap(),row.debit.as_ref().unwrap()]).unwrap();
        rejected_without_panic(&journal,&fixture.journal());
    }
    restore_draw(&db,row);db.execute("UPDATE entries SET income=220 WHERE id=?",[row.debit.as_ref().unwrap()]).unwrap();
    assert!(journal.recruit_pending().unwrap().is_empty());
}

#[tokio::test]
async fn recruit111_actual_sqlite_postqueries_keep_exact_wire_cursors_and_response_windows() {
    let mut fixture=Fixture::new(Route::HighTicket,Purpose::Manual).await;
    let run=fixture.run(Route::HighTicket,Fault::None,None).await;assert_complete(&run,Route::HighTicket,0);
    let row=&run.rows[0];let journal=original_journal(&fixture,row);let db=Connection::open(fixture.journal()).unwrap();
    for (key,replacement) in [("floor",json!(0)),("serial",json!(900)),("body",json!([1])),
        ("wire",json!([0,0,0,0,4,175])),("written",json!(false)),("command",json!(23201))] {
        restore_draw(&db,row);let mut changed=Vec::new();
        for raw in [row.known.as_ref().unwrap(),row.terminal.as_ref().unwrap()] {
            let parsed:Value=serde_json::from_str(raw).unwrap();let mut facts=parsed["facts"].clone();
            facts["queries"][2][key]=replacement.clone();changed.push(replace_value(raw,&parsed["facts"],&facts));
        }
        db.execute("UPDATE recruit_draw_attempts_v1 SET known_json=?,terminal_json=? WHERE id=?",
            rusqlite::params![changed[0],changed[1],row.id]).unwrap();
        rejected_without_panic(&journal,&fixture.journal());
    }
    restore_draw(&db,row);assert!(journal.recruit_pending().unwrap().is_empty());
}

#[tokio::test]
async fn recruit111_actual_sqlite_original_and_final_times_are_bound_to_actual1199_packets() {
    let mut fixture=Fixture::new(Route::HighTicket,Purpose::Manual).await;
    let run=fixture.run(Route::HighTicket,Fault::None,None).await;assert_complete(&run,Route::HighTicket,0);
    let row=&run.rows[0];let journal=original_journal(&fixture,row);let db=Connection::open(fixture.journal()).unwrap();
    let parsed:Value=serde_json::from_str(&row.before).unwrap();let mut original=parsed["original_before"].clone();
    original["serverBefore"]=json!(original["serverBefore"].as_u64().unwrap()+1);
    let raw=replace_value(&row.before,&parsed["original_before"],&original);
    let old_hash=hash(row.before.as_bytes());let new_hash=hash(raw.as_bytes());
    db.execute("UPDATE recruit_draw_attempts_v1 SET before_json=?,handoff_json=?,wire_json=?,ack_json=?,known_json=?,terminal_json=? WHERE id=?",
        rusqlite::params![raw,row.handoff.as_ref().unwrap().replace(&old_hash,&new_hash),row.wire.as_ref().unwrap().replace(&old_hash,&new_hash),
            row.ack.as_ref().unwrap().replace(&old_hash,&new_hash),row.known.as_ref().unwrap().replace(&old_hash,&new_hash),
            row.terminal.as_ref().unwrap().replace(&old_hash,&new_hash),row.id]).unwrap();
    rejected_without_panic(&journal,&fixture.journal());
    for changed_clock_cursor in [false,true] {
        restore_draw(&db,row);let mut changed=Vec::new();
        for raw in [row.known.as_ref().unwrap(),row.terminal.as_ref().unwrap()] {
            let parsed:Value=serde_json::from_str(raw).unwrap();let mut facts=parsed["facts"].clone();
            if changed_clock_cursor {facts["after"]["clock"]["sequence"]=json!(facts["after"]["clock"]["sequence"].as_u64().unwrap()+1);}
            else {facts["serverAfter"]=json!(facts["serverAfter"].as_u64().unwrap()+1);}
            changed.push(replace_value(raw,&parsed["facts"],&facts));
        }
        db.execute("UPDATE recruit_draw_attempts_v1 SET known_json=?,terminal_json=? WHERE id=?",
            rusqlite::params![changed[0],changed[1],row.id]).unwrap();
        rejected_without_panic(&journal,&fixture.journal());
    }
    restore_draw(&db,row);assert!(journal.recruit_pending().unwrap().is_empty());
}

#[path="bossrealm_r2_recruit_post_lock_tests.rs"]mod bossrealm_r2_post_lock;


#[path="recruit_mixed_payment_tests.rs"]
mod mixed_payment;
