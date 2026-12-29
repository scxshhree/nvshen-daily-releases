//! Actual queued Actor/TCP/SQLite fixtures, authored but not run by the author.
use super::*;
#[path="recruit_efficiency213_tests.rs"]
mod efficiency213;
#[path="cleanup195_source_parent.rs"]
mod source_parent195;
#[path="cleanup145_tests.rs"]
pub(super) mod edges145;
#[path="cleanup_intent130_tests.rs"]
pub(super) mod intent130;
use intent130::Route130;
use crate::{accounts::{Binding,NewAccount,Store as AccountStore},codec::{self,Field},
    economic_callers::ExecutionAdmission,login::{Channel,service::recruit_read_admission::{fixture::Authority,Purpose}},
    settings::Store};
use rusqlite::{Connection,OpenFlags};
use std::{cell::Cell,fs,path::{Path,PathBuf}};
use tokio::io::{AsyncReadExt,AsyncWriteExt};

const NOW:u32=1_793_621_877;
thread_local! {
    static PARTIAL:Cell<bool>=const {Cell::new(false)};
    pub(super) static EXPIRED_SELECTION:Cell<bool>=const {Cell::new(false)};
    static PREVIEW_HOOK:std::cell::RefCell<Option<Box<dyn FnOnce()>>>=const {std::cell::RefCell::new(None)};
}
pub(super) fn take_partial_prefix(command:u16,bytes:&[u8])->Option<usize> {
    if command!=11076 || !PARTIAL.with(|flag|flag.replace(false)) {return None;}
    let length=u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    let offset=length.checked_add(4)?;
    assert_eq!(u16::from_be_bytes(bytes.get(4..6)?.try_into().ok()?),1197);
    assert_eq!(u16::from_be_bytes(bytes.get(offset+4..offset+6)?.try_into().ok()?),11076);
    Some(offset+7)
}
struct Reset;
impl Drop for Reset {fn drop(&mut self){PARTIAL.with(|flag|flag.set(false));SQL_HOOKS.with(|hooks|hooks.borrow_mut().clear());
    EXPIRED_SELECTION.with(|flag|flag.set(false));
    let _=CREDIT_HOOK.with(|slot|slot.borrow_mut().take());let _=PREVIEW_HOOK.with(|slot|slot.borrow_mut().take());}}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Fault {None,PreviewDenied,ExtraAck,WrongAck,MissingAck,Eof,Partial,Cancel,
    ProtectedAfterPreview,ChangedRowAfterPreview,UnselectedAfterDelete,WrongGross,
    SourceAfterPreview,SourceAfterAck,ForeignReady,ForeignPostRole,ClockRegression,DayChanged,StaleSelection,CancelPreview,ForeignRecheckRole}
fn defaults(fields:&[Field])->Value {fields.iter().map(|field|(field.name.clone(),match field.kind.as_str(){
    "array"=>json!([]),"string"=>json!(""),_=>json!(0)})).collect()}
fn data(command:u16,patch:Value)->Value {let codec=Codec::bundled().unwrap();
    let mut value=defaults(&codec.schema.recv[&command.to_string()]);
    value.as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());value}
fn frame(command:u16,patch:Value)->Vec<u8> {let codec=Codec::bundled().unwrap();let value=data(command,patch);
    let body=codec::encode_fields(&codec.schema.recv[&command.to_string()],&value,0).unwrap();
    assert_eq!(codec.decode(command,&body).unwrap().data,value);codec::frame(command,&body).unwrap()}
fn item(id:u32,bid:u32,quantity:u32)->Value {let codec=Codec::bundled().unwrap();
    let mut row=defaults(&codec.schema.recv["10500"].iter().find(|field|field.name=="item_list").unwrap().fields);
    row["id"]=json!(id);row["base_id"]=json!(bid);row["quantity"]=json!(quantity);row["pos"]=json!(id);row["bind"]=json!(1);row}
fn update(row:Value)->Value {let mut row=row.as_object().unwrap().clone();row.insert("storage".into(),json!(1));
    row.insert("gemstones".into(),json!([]));row.insert("holy_eqm_attr".into(),json!([]));Value::Object(row)}
fn partner(command:u16,id:u32,bid:u32,star:u8,locked:bool,changed:bool)->Value {
    let codec=Codec::bundled().unwrap();
    let mut row=defaults(&codec.schema.recv[&command.to_string()].iter().find(|field|field.name=="partners").unwrap().fields);
    row["partner_id"]=json!(id);
    if command!=11026 {row["bid"]=json!(bid);row["star"]=json!(star);row["lev"]=json!(if changed {2}else{1});}
    if row.get("is_lock").is_some() {row["is_lock"]=if locked {json!([{"lock_type":1,"is_lock":1}])}else{json!([])};}
    row
}
fn equal_replace(path:&Path) {let bytes=fs::read(path).unwrap();let old=path.with_extension("cleanup117-original");
    fs::rename(path,&old).unwrap();fs::write(path,&bytes).unwrap();assert_eq!(fs::read(path).unwrap(),fs::read(old).unwrap());}

#[derive(Clone,Debug)]
struct Stored {id:String,state:String,before:String,handoff:Option<String>,wire:Option<String>,ack:Option<String>,
    known:Option<String>,terminal:Option<String>,debit:Option<String>}
fn rows(path:&Path,table:&str)->Vec<Stored> {
    assert!(["recruit_cleanup_attempts_v1","recruit_draw_attempts_v1"].contains(&table));
    if !path.exists(){return vec![];}
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name=?)",[table],|row|row.get(0)).unwrap();
    if !exists{return vec![];}
    let mut statement=db.prepare(&format!("SELECT id,state,before_json,handoff_json,wire_json,ack_json,known_json,terminal_json,debit_id FROM {table}")).unwrap();
    statement.query_map([],|row|Ok(Stored {id:row.get(0)?,state:row.get(1)?,before:row.get(2)?,handoff:row.get(3)?,
        wire:row.get(4)?,ack:row.get(5)?,known:row.get(6)?,terminal:row.get(7)?,debit:row.get(8)?})).unwrap()
        .collect::<std::result::Result<Vec<_>,_>>().unwrap()
}
fn entries(path:&Path)->u32 {let db=Connection::open(path).unwrap();
    db.query_row("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap()}
fn entry_snapshot216(path:&Path)->Vec<Vec<rusqlite::types::Value>> {
    if !path.exists() {return vec![];}
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut namespace=db.prepare("SELECT name,type FROM sqlite_master WHERE name='entries' COLLATE NOCASE").unwrap();
    let objects=namespace.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?))).unwrap()
        .collect::<rusqlite::Result<Vec<_>>>().unwrap();
    if objects.is_empty() {return vec![];}
    assert_eq!(objects,vec![("entries".to_string(),"table".to_string())]);
    let mut query=db.prepare("SELECT id,identity,day,category,reserved,spent,income,state,created,updated FROM entries ORDER BY id").unwrap();
    query.query_map([],|row|(0..10).map(|index|row.get(index)).collect::<rusqlite::Result<Vec<_>>>()).unwrap()
        .collect::<rusqlite::Result<Vec<_>>>().unwrap()
}
struct Fixture {root:tempfile::TempDir,source:PathBuf,accounts:PathBuf,settings:Store,
    authority:Authority,actor:Option<Actor>,peer:Option<TcpStream>,started:Instant}
impl Fixture {
    async fn new()->Self {
        let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();
        fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"recruit":{"high_times":1,
            "normal_times":0,"friend_times":0,"allow_gold":false,"dry_run":false}})).unwrap()).unwrap();
        let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();
        let accounts_dir=root.path().join("accounts");fs::create_dir(&accounts_dir).unwrap();
        let accounts=accounts_dir.join("accounts.protected");let store=AccountStore::new(accounts.clone());
        let mut new=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);
        new.binding=Some(Binding {rid:7,server_id:"ns_300".into(),name:"Fixture".into()});store.add(None,new).unwrap();
        Self::bind(root,source,accounts,settings).await
    }
    async fn bind(root:tempfile::TempDir,source:PathBuf,accounts:PathBuf,settings:Store)->Self {
        let snapshot=settings.snapshot().unwrap();
        let execution=ExecutionAdmission::load(&settings,snapshot.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
        let store=AccountStore::new(accounts.clone());let snapshot=store.snapshot().unwrap();let id=&snapshot.accounts[0].id;
        let guard=store.select_batch(snapshot.revision.as_deref(),std::slice::from_ref(id)).unwrap().guard_for(id).unwrap().unwrap();
        let (session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor().await;
        actor.heartbeat_interval=Duration::from_secs(600);
        let started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();
        let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
        let authority=Authority::selected(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual).await;
        Self {root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),started}
    }
    fn journal(&self)->PathBuf {self.source.join("diamond_spending.sqlite3")}
    async fn run(&mut self,world:World,fault:Fault)->Run {
        let _reset=Reset;PARTIAL.with(|flag|flag.set(fault==Fault::Partial));
        let actor=self.actor.take().unwrap();let mut peer=self.peer.take().unwrap();let cancel=CancellationToken::new();
        edges145::bind_cancel(&cancel);
        let queued=async {let result=self.authority.recruit111_single(None,&cancel).await;self.authority.close().await;result};
        let journal=self.journal();let server=serve(&mut peer,world,fault,&cancel,self.started,&self.source,&journal);
        let (result,(),trace)=tokio::join!(queued,actor.run(),server);
        Run {result,trace,cleanup:rows(&self.journal(),"recruit_cleanup_attempts_v1"),draw:rows(&self.journal(),"recruit_draw_attempts_v1")}
    }
    async fn read(&mut self,world:World)->RecruitBefore {
        let actor=self.actor.take().unwrap();let mut peer=self.peer.take().unwrap();let cancel=CancellationToken::new();
        let queued=async {let result=self.authority.read(&cancel).await;self.authority.close().await;result};
        let journal=self.journal();let server=serve(&mut peer,world,Fault::None,&cancel,self.started,&self.source,&journal);
        let (result,(),_)=tokio::join!(queued,actor.run(),server);result.unwrap()
    }
    async fn restart(self)->Self {let Self {root,source,accounts,settings,authority,actor,peer,..}=self;
        assert!(actor.is_none()&&peer.is_none());drop(authority);Self::bind(root,source,accounts,settings).await}
}
struct Run {result:Result<action::SingleReport,Error>,trace:Trace,cleanup:Vec<Stored>,draw:Vec<Stored>}
impl Run {
    fn pending(&self) {assert_eq!(self.cleanup.len(),1);let row=&self.cleanup[0];assert!(row.handoff.is_some()&&row.wire.is_some());
        assert!(row.terminal.is_none());assert!(row.debit.is_none());assert!(self.draw.is_empty());
        assert_eq!(self.trace.commands.iter().filter(|command|**command==11076).count(),1);}
}
#[derive(Default)]
struct Trace {commands:Vec<u16>,bodies:Vec<(u16,Value)>,at_delete:Vec<Stored>,ack_before_edit:Vec<Stored>}
struct Request {command:u16,body:Vec<u8>,complete:bool}
async fn next(peer:&mut TcpStream)->Option<Request> {
    loop {
        let mut header=[0u8;4];match tokio::time::timeout(Duration::from_secs(12),peer.read_exact(&mut header)).await {
            Ok(Ok(_))=>{},Ok(Err(_))=>return None,Err(_)=>panic!("cleanup117 real peer timeout")}
        let length=u32::from_be_bytes(header) as usize;assert!(length>=2&&length<16*1024*1024);
        let mut bytes=vec![0u8;length];let mut used=0;
        while used<length {match peer.read(&mut bytes[used..]).await {Ok(0)|Err(_)=>break,Ok(n)=>used+=n}}
        if used<2 {return None;}
        let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());
        if command==1197 {assert_eq!(used,length);continue;}
        bytes.truncate(used);return Some(Request {command,body:bytes[2..].to_vec(),complete:used==length});
    }
}
fn decode(request:&Request)->Value {let codec=Codec::bundled().unwrap();let mut used=0;
    let value=codec::decode_fields(&codec.schema.send[&request.command.to_string()],&request.body,&mut used,0).unwrap();
    assert_eq!(used,request.body.len());assert_eq!(codec.encode(request.command,&value).unwrap(),request.body);value}
struct World {owned:Vec<(u32,u32,u8,bool)>,capacity:u32,protected:u32,deleted:bool,drawn:bool,
    previewed:bool,items:Vec<Value>,wallet:Value,route:Route130}
impl World {
    fn full(count:u32)->Self {Self {owned:(1..=count).map(|id|(id,10101,1,false)).collect(),capacity:count,
        route:Route130::Free,
        protected:count,deleted:false,drawn:false,previewed:false,items:vec![item(102,10409,5)],
        wallet:data(10302,json!({"lev":80,"gold":10000,"red_gold":0,"coin":5000,"activity":1,
            "friend_point":200,"hero_exp":100,"recruit_hero":999,"recruithigh_hero":888}))}}
    fn owned_row(&self,command:u16,id:u32,fault:Fault)->Value {
        let (_,bid,star,locked)=self.owned.iter().find(|row|row.0==id).copied().unwrap();
        partner(command,id,bid,star,locked||(self.previewed&&id==1&&fault==Fault::ProtectedAfterPreview),
            self.previewed&&id==1&&fault==Fault::ChangedRowAfterPreview
                ||self.deleted&&id==2&&fault==Fault::UnselectedAfterDelete)
    }
    fn response(&self,request:&Request,fault:Fault,started:Instant)->Vec<u8> {
        let value=decode(request);match request.command {
            1199=>frame(1199,json!({"time":if self.previewed&&fault==Fault::ClockRegression {NOW-1}
                else if self.previewed&&fault==Fault::DayChanged {NOW+86400}
                else {NOW+started.elapsed().as_secs() as u32}})),
            10300=>{let mut bytes=frame(10301,json!({"rid":if self.deleted&&fault==Fault::ForeignPostRole
                ||self.previewed&&!self.deleted&&fault==Fault::ForeignRecheckRole {8}else{7},
                "srv_id":"ns_300","name":"Fixture","lev":80}));bytes.extend(frame(10302,self.wallet.clone()));bytes},
            10905=>frame(10905,json!({"world_lev":80})),13000=>frame(13000,json!({"max_dun_id":10020})),
            23200=>frame(23200,json!({"recruit_list":([100,200,300].iter().map(|id|json!({"group_id":id,
                "draw_list":[{"times":1,"kv_list":[{"key":4,"val":u8::from(self.route==Route130::Free&&*id==300&&!self.drawn
                    &&!(self.previewed&&intent130::route_blocked())),"str_val":""},
                    {"key":5,"val":if self.route==Route130::Free&&*id==300&&self.drawn{NOW+3600}else{0},"str_val":""}]}]})).collect::<Vec<_>>())})),
            23204=>frame(23204,json!({"recruit_group":[]})),
            10500=>{let mut bytes=frame(10500,json!({"volume":100,"item_list":self.items.iter().filter(|row|row["base_id"]!=10409).collect::<Vec<_>>()}));
                bytes.extend(frame(10504,json!({"item_list":self.items.iter().filter(|row|row["base_id"]==10409).collect::<Vec<_>>()})));bytes},
            11025=>frame(11025,json!({"num":self.capacity,"partners":self.owned.iter().map(|row|self.owned_row(11025,row.0,fault)).collect::<Vec<_>>()})),
            11026=>frame(11026,json!({"partners":value["partner_ids"].as_array().unwrap().iter()
                .map(|row|self.owned_row(11026,row["partner_id"].as_u64().unwrap() as u32,fault)).collect::<Vec<_>>()})),
            11213=>frame(11213,json!({"info":([0,1,28].iter().map(|mode|json!({"type":mode,"formation_type":1,
                "pos_info":[{"pos":6,"id":self.protected}],"hallows_id":0})).collect::<Vec<_>>())})),
            26425=>frame(26425,json!({"con_list":[],"res_list":[]})),10353=>frame(10353,json!({"partnerlist":[]})),
            command=>panic!("unexpected native command{command}; no capacity purchase or alternate writes"),
        }
    }
    fn draw(&mut self)->Vec<u8> {
        assert!(self.deleted&&!self.drawn);self.drawn=true;
        let mut cost=self.cost130();
        let row=self.items.iter_mut().find(|row|row["id"]==501).unwrap();row["quantity"]=json!(8);
        let mut bytes=frame(10512,json!({"item_list":[update(row.clone())]}));
        let (gain,score)=self.route.gains();
        self.wallet["hero_exp"]=json!(100+gain);self.wallet["recruit_hero"]=json!(999+score);
        bytes.extend(frame(10305,json!({"assets":[{"label":22,"val":100+gain},{"label":23,"val":999+score}]})));
        self.owned.push((9001,10101,1,false));
        bytes.extend(frame(11001,json!({"partners":[partner(11001,9001,10101,1,false,false)]})));
        if self.route==Route130::Free {bytes.extend(frame(23202,json!({"group_id":300,"free_times":0,"free_cd_end":NOW+3600})));}
        bytes.extend(frame(23201,json!({"group_id":self.route.pool(),"times":1,"flag":0,
            "rewards":[{"base_id":20101,"num":3},{"base_id":24000,"num":1}],
            "partner_bids":[{"partner_bid":10101,"init_star":1}],"partner_chips":[],"must_five_num":0})));
        cost.extend(bytes);cost
    }
}
async fn serve(peer:&mut TcpStream,mut world:World,fault:Fault,cancel:&CancellationToken,started:Instant,
    source:&Path,journal:&Path)->Trace {
    let mut trace=Trace::default();let mut edited=false;
    let original_entries=entry_snapshot216(journal);
    while let Some(request)=next(peer).await {
        let command=request.command;trace.commands.push(command);
        if !request.complete {assert_eq!(fault,Fault::Partial);assert_eq!(command,11076);assert_eq!(request.body.len(),1);break;}
        let value=decode(&request);trace.bodies.push((command,value.clone()));
        if command==11075 {
            intent130::before_preview_audit(journal);
            assert!(!world.previewed);assert_eq!(value,json!({"list":[{"partner_id":1}]}));world.previewed=true;
            let route_change=intent130::after_preview_native_change(&mut world);
            if let Some(hook)=PREVIEW_HOOK.with(|slot|slot.borrow_mut().take()) {hook();}
            if fault==Fault::StaleSelection {EXPIRED_SELECTION.with(|flag|flag.set(true));} if fault==Fault::CancelPreview {cancel.cancel();}
            if fault==Fault::SourceAfterPreview {equal_replace(&source.join("task_params.json"));}
            let mut bytes=frame(11075,json!({"code":if fault==Fault::PreviewDenied{0}else{1},"msg":"preview",
                "list":[{"id":20101,"num":5}]}));
            bytes.extend(route_change);
            if intent130::take_wallet_drop() {world.wallet["gold"]=json!(300);
                bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":300}]})));}
            if fault==Fault::ForeignReady {bytes.extend(frame(11002,json!({"partner_id":2})));}
            peer.write_all(&bytes).await.unwrap();continue;
        }
        if command==11076 {
            edges145::delayed_delete_reply(&cancel).await;
            assert!(!world.deleted);assert_eq!(value,json!({"list":[{"partner_id":1}]}));
            trace.at_delete=rows(journal,"recruit_cleanup_attempts_v1");assert_eq!(trace.at_delete.len(),1);
            let row=&trace.at_delete[0];assert_eq!(row.state,"wire_entered");assert!(row.handoff.is_some()&&row.wire.is_some());
            assert!(row.ack.is_none()&&row.known.is_none()&&row.terminal.is_none()&&row.debit.is_none());
            assert_eq!(entries(journal)-u32::try_from(original_entries.len()).unwrap(),0);
            assert_eq!(entry_snapshot216(journal),original_entries);
            if fault==Fault::Eof {peer.shutdown().await.unwrap();break;}
            if fault==Fault::MissingAck {continue;}
            if fault==Fault::Cancel {cancel.cancel();continue;}
            world.deleted=true;world.owned.retain(|row|row.0!=1);
            let reward=item(501,20101,if fault==Fault::WrongGross{6}else{5});world.items.push(reward.clone());
            let mut bytes=frame(10510,json!({"item_list":[update(reward)]}));
            let ids=match fault {Fault::ExtraAck=>json!([{"partner_id":1},{"partner_id":2}]),
                Fault::WrongAck=>json!([{"partner_id":20101}]),_=>json!([{"partner_id":1}])};
            bytes.extend(frame(11076,json!({"code":1,"msg":"removed","list":ids})));
            if fault==Fault::ForeignPostRole {bytes.extend(frame(10301,json!({"rid":8,"srv_id":"ns_300","name":"Fixture","lev":80})));}
            peer.write_all(&bytes).await.unwrap();continue;
        }
        if command==23201 {assert_eq!(value,world.route.request());
            assert_eq!(rows(journal,"recruit_cleanup_attempts_v1")[0].state,"complete");
            peer.write_all(&world.draw()).await.unwrap();continue;}
        assert!(!matches!(command,16607|11015|11008|11087|23212));

        if world.deleted&&!edited&&command==1199&&fault==Fault::SourceAfterAck {
            trace.ack_before_edit=rows(journal,"recruit_cleanup_attempts_v1");assert!(trace.ack_before_edit[0].ack.is_some());
            equal_replace(&source.join("task_params.json"));edited=true;
        }
        let bytes=edges145::native_response(&request,&mut world,fault,started,&cancel)
            .unwrap_or_else(||world.response(&request,fault,started));
        if peer.write_all(&bytes).await.is_err(){break;}
    }
    trace
}

#[tokio::test]
async fn recruit117_queued_full_bag_exact_preview_delete_gross_and_following_draw_share_run() {
    let mut fixture=Fixture::new().await;let run=fixture.run(World::full(21),Fault::None).await;
    let report=run.result.as_ref().unwrap();assert!(report.settled,"{}",report.detail);assert!(!report.pending);
    assert_eq!(run.cleanup.len(),1);assert_eq!(run.draw.len(),1);assert_eq!(run.cleanup[0].state,"complete");
    assert_eq!(run.draw[0].state,"complete");assert_eq!(entries(&fixture.journal()),0);
    let cleanup:Value=serde_json::from_str(&run.cleanup[0].before).unwrap();
    let draw:Value=serde_json::from_str(&run.draw[0].before).unwrap();assert_eq!(cleanup["run"],draw["run"]);
    assert_eq!(cleanup["proposal"]["selected"][0]["id"],1);
    assert_eq!(cleanup["original_before"]["preview"]["packet"]["data"]["list"][0]["id"],20101);
    assert!(draw["proposal"]["slotAdmission"].get("ReleasedCleanupSlot").is_some());
    let writes=run.trace.commands.iter().copied().filter(|command|matches!(command,11075|11076|23201)).collect::<Vec<_>>();
    assert_eq!(writes,vec![11075,11076,23201]);
}
#[tokio::test]
async fn recruit117_actual_two_pass_selection_retains_ten_eligible_each_camp_and_max15() {
    let mut fixture=Fixture::new().await;let mut world=World::full(37);
    world.owned=(1..=25).map(|id|(id,10101,1,id<=5)).chain((101..=112).map(|id|(id,20201,2,false))).collect();
    world.protected=1;
    let before=fixture.read(world).await;
    let selected=facts::Selection::select(&before.0.passes[0].snapshot,&before.0.passes[1].snapshot,12).unwrap();
    assert_eq!(selected.ids,(6..=15).chain(101..=102).collect::<Vec<_>>());
    assert_eq!(selected.retained,BTreeMap::from([(1,10),(2,10)]));
    let mut fixture=Fixture::new().await;let before=fixture.read(World::full(40)).await;
    let selected=facts::Selection::select(&before.0.passes[0].snapshot,&before.0.passes[1].snapshot,20).unwrap();
    assert_eq!(selected.ids,(1..=15).collect::<Vec<_>>());assert!(selected.ids.len()<=selected.deficit as usize);
}
#[tokio::test]
async fn recruit117_underfilled_camp_keeps_all_when_another_has_spares() {
    let mut fixture=Fixture::new().await;let mut world=World::full(21);
    world.owned=(1..=9).map(|id|(id,10101,1,false)).chain((101..=112).map(|id|(id,20201,2,false))).collect();
    world.protected=1;
    let before=fixture.read(world).await;
    let select=|n| facts::Selection::select(&before.0.passes[0].snapshot,&before.0.passes[1].snapshot,n);
    let selected=select(2).unwrap();
    assert_eq!(selected.ids,vec![101,102]);
    assert_eq!(selected.retained[&2],10);
    assert!(select(3).is_err());
}
#[tokio::test]
async fn recruit117_bounded_below_capacity_never_creates_destructive_need() {
    let mut fixture=Fixture::new().await;let mut world=World::full(21);world.capacity=22;
    let before=fixture.read(world).await;
    assert_eq!(facts::Selection::select(&before.0.passes[0].snapshot,&before.0.passes[1].snapshot,1).unwrap_err(),facts::Fault::Need);
}
#[tokio::test]
async fn recruit117_preview_denial_changed_rows_protection_ready_input_and_source_stop_before_delete() {
    for fault in [Fault::PreviewDenied,Fault::ProtectedAfterPreview,Fault::ChangedRowAfterPreview,
        Fault::ForeignReady,Fault::SourceAfterPreview] {
        let mut fixture=Fixture::new().await;let run=fixture.run(World::full(21),fault).await;
        assert!(!run.trace.commands.contains(&11076),"{fault:?}");assert!(!run.trace.commands.contains(&23201));
        assert!(run.cleanup.is_empty());
    }
}
#[tokio::test]
async fn recruit117_wrong_extra_ack_material_id_and_gross_or_unselected_change_stay_same_pending() {
    for fault in [Fault::ExtraAck,Fault::WrongAck,Fault::WrongGross,Fault::UnselectedAfterDelete,Fault::ForeignPostRole] {
        let mut fixture=Fixture::new().await;let run=fixture.run(World::full(21),fault).await;run.pending();
        assert!(run.cleanup[0].ack.is_some());
    }
}
#[tokio::test]
async fn recruit117_eof_cancel_partial_and_missing_ack_never_retry_across_restart() {
    for fault in [Fault::Eof,Fault::Cancel,Fault::Partial,Fault::MissingAck] {
        let mut fixture=Fixture::new().await;let run=fixture.run(World::full(21),fault).await;run.pending();
        let id=run.cleanup[0].id.clone();let mut restarted=fixture.restart().await;
        let retry=restarted.run(World::full(21),Fault::None).await;
        assert!(!retry.trace.commands.iter().any(|command|matches!(command,11075|11076|23201)));
        assert_eq!(retry.cleanup.len(),1);assert_eq!(retry.cleanup[0].id,id);assert!(retry.cleanup[0].terminal.is_none());
    }
}
#[tokio::test]
async fn recruit117_original_ack_keeps_attribution_after_equal_byte_source_replacement() {
    let mut fixture=Fixture::new().await;let run=fixture.run(World::full(21),Fault::SourceAfterAck).await;run.pending();
    assert_eq!(run.cleanup[0].ack,run.trace.ack_before_edit[0].ack);assert!(run.cleanup[0].known.is_none());
}
#[tokio::test]
async fn recruit117_real_credit_clone_can_be_consumed_once_and_not_from_json() {
    CREDIT_HOOK.with(|slot|*slot.borrow_mut()=Some(Box::new(|credit,admission,before|{
        let used=credit.clone().consume(admission,before).unwrap();assert!(used.recheck(admission,before).is_ok());
        assert!(credit.clone().consume(admission,before).is_err());
        assert_eq!(used.evidence()["releasedSlots"],1);
    })));
    let mut fixture=Fixture::new().await;let run=fixture.run(World::full(21),Fault::None).await;
    assert_eq!(run.cleanup[0].state,"complete");assert!(run.draw.is_empty());assert!(!run.trace.commands.contains(&23201));
}

fn sql_wait(point:SqlPoint,path:PathBuf,before_wait:Duration,hold:Duration,mutation:impl FnOnce()+Send+'static)
    ->Arc<Mutex<Option<std::thread::JoinHandle<()>>>> {
    let worker=Arc::new(Mutex::new(None));let retained=worker.clone();
    let _=SQL_HOOKS.with(|hooks|hooks.borrow_mut().insert(point,Box::new(move||{
        std::thread::sleep(before_wait);
        let (ready,received)=std::sync::mpsc::channel();
        let handle=std::thread::spawn(move||{
            let db=Connection::open(path).unwrap();db.busy_timeout(Duration::from_secs(5)).unwrap();
            db.execute_batch("BEGIN EXCLUSIVE").unwrap();ready.send(()).unwrap();
            std::thread::sleep(hold);mutation();db.execute_batch("ROLLBACK").unwrap();
        });
        received.recv_timeout(Duration::from_secs(5)).unwrap();*retained.lock().unwrap()=Some(handle);
    })));
    worker
}
fn join(worker:Arc<Mutex<Option<std::thread::JoinHandle<()>>>>) {worker.lock().unwrap().take().unwrap().join().unwrap();}

#[tokio::test]
async fn recruit117_actual_wire_sql_wait_rechecks_original_six_second_query_before_bytes() {
    let mut fixture=Fixture::new().await;
    let worker=sql_wait(SqlPoint::Wire,fixture.journal(),Duration::from_millis(1500),Duration::from_millis(4700),||{});
    let run=fixture.run(World::full(21),Fault::None).await;join(worker);
    assert!(!run.trace.commands.contains(&11076));assert!(!run.trace.commands.contains(&23201));
    assert_eq!(run.cleanup.len(),1);assert_eq!(run.cleanup[0].state,"wire_entered");
    assert!(run.cleanup[0].wire.is_some()&&run.cleanup[0].terminal.is_none());assert_eq!(entries(&fixture.journal()),0);
}
#[tokio::test]
async fn recruit117_actual_reserve_and_handoff_sql_waits_recheck_original_source_without_recapture() {
    for point in [SqlPoint::Reserve,SqlPoint::Handoff] {
        let mut fixture=Fixture::new().await;let source=fixture.source.join("task_params.json");
        let worker=sql_wait(point,fixture.journal(),Duration::ZERO,Duration::from_millis(250),move||equal_replace(&source));
        let run=fixture.run(World::full(21),Fault::None).await;join(worker);
        assert!(!run.trace.commands.contains(&11076));assert!(!run.trace.commands.contains(&23201));
        if point==SqlPoint::Reserve {assert!(run.cleanup.is_empty());}
        else {assert_eq!(run.cleanup.len(),1);assert_eq!(run.cleanup[0].state,"not_sent");
            assert!(run.cleanup[0].terminal.is_some()&&run.cleanup[0].wire.is_none());}
    }
}
#[tokio::test]
async fn recruit117_actual_final_exclusive_sql_wait_stops_publication_after_current_source_change() {
    let mut fixture=Fixture::new().await;let source=fixture.source.join("task_params.json");
    let worker=sql_wait(SqlPoint::Final,fixture.journal(),Duration::ZERO,Duration::from_millis(250),move||equal_replace(&source));
    let run=fixture.run(World::full(21),Fault::None).await;join(worker);run.pending();
    assert_eq!(run.cleanup[0].state,"known");assert!(run.cleanup[0].known.is_some()&&run.cleanup[0].terminal.is_none());
}
#[tokio::test]
async fn recruit117_actual_cleanup_pending_blocks_old_spending_across_account_alias_and_day() {
    let mut fixture=Fixture::new().await;let run=fixture.run(World::full(21),Fault::Eof).await;run.pending();
    for (account,time) in [("recruit71",i64::from(NOW)),("different-alias",i64::from(NOW)+86400)] {
        let mut policy=crate::spending::Policy::default();policy.day_limit=1000;policy.reserve=0;
        policy.categories.insert("other".into(),1000);
        let gate=crate::spending::Gate::new(&fixture.journal(),account,"gjx",7,"ns_300",policy).unwrap();
        assert!(matches!(gate.begin("other",50,10000,time,crate::spending::Options::default()),Err(crate::spending::Error::Pending)));
        assert_eq!(entries(&fixture.journal()),0);
    }
}
#[tokio::test]
async fn recruit117_actual_complete_history_corruptions_fail_common_old_journal_admission() {
    let mut fixture=Fixture::new().await;let run=fixture.run(World::full(21),Fault::None).await;
    assert_eq!(run.cleanup[0].state,"complete");
    let original=fs::read(fixture.journal()).unwrap();
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    for field in ["wire_json","ack_json","known_json","terminal_json"] {
        let root=tempfile::tempdir().unwrap();let path=root.path().join("diamond_spending.sqlite3");fs::write(&path,&original).unwrap();
        let db=Connection::open(&path).unwrap();
        let raw:String=db.query_row(&format!("SELECT {field} FROM recruit_cleanup_attempts_v1"),[],|row|row.get(0)).unwrap();
        let mut phase:Value=serde_json::from_str(&raw).unwrap();
        match field {
            "wire_json"=>phase["facts"]["body"]=json!([0]),
            "ack_json"=>phase["facts"]["packet"]["data"]["list"]=json!([{"partner_id":20101}]),
            "known_json"=>phase["facts"]["gross"]["releasedSlots"]=json!(2),
            "terminal_json"=>phase["facts"]["after"]["wallet"]["gold"]=json!(10001),
            _=>unreachable!(),
        }
        db.execute(&format!("UPDATE recruit_cleanup_attempts_v1 SET {field}=?"),[serde_json::to_string(&phase).unwrap()]).unwrap();drop(db);
        let journal=Journal::new(&path,&identity).unwrap();
        let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||journal.pending()));
        assert!(matches!(result,Ok(Err(crate::economic::Error::Storage))),"{field}");
    }
}
#[tokio::test]
async fn recruit117_actual_cleanup_schema_case_index_and_trigger_impostors_fail_old_admission() {
    for sql in ["CREATE TABLE Entries(id TEXT)","CREATE VIEW entries AS SELECT 1 AS id"] {
        let root=tempfile::tempdir().unwrap();let path=root.path().join("diamond_spending.sqlite3");
        let db=Connection::open(&path).unwrap();db.execute_batch(sql).unwrap();drop(db);
        assert!(std::panic::catch_unwind(||entry_snapshot216(&path)).is_err());
    }
    let mut fixture=Fixture::new().await;let run=fixture.run(World::full(21),Fault::None).await;
    assert_eq!(run.cleanup[0].state,"complete");let original=fs::read(fixture.journal()).unwrap();
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    for sql in [
        "ALTER TABLE recruit_cleanup_attempts_v1 RENAME TO temporary_cleanup; ALTER TABLE temporary_cleanup RENAME TO Recruit_Cleanup_Attempts_v1;",
        "CREATE INDEX cleanup117_extra ON recruit_cleanup_attempts_v1(day)",
        "CREATE TRIGGER cleanup117_trigger AFTER UPDATE ON recruit_cleanup_attempts_v1 BEGIN SELECT 1; END",
    ] {
        let root=tempfile::tempdir().unwrap();let path=root.path().join("diamond_spending.sqlite3");fs::write(&path,&original).unwrap();
        let db=Connection::open(&path).unwrap();db.execute_batch(sql).unwrap();drop(db);
        let journal=Journal::new(&path,&identity).unwrap();assert!(matches!(journal.pending(),Err(crate::economic::Error::Storage)));
    }
}
#[test]
fn recruit117_malformed_persisted_wire_lengths_and_phase_data_return_error_without_panic() {
    for bytes in [vec![],vec![0,0,0,0],vec![0,0,0,1,0],vec![255,255,255,255,4,173],vec![0,0,0,2,4,173]] {
        let result=std::panic::catch_unwind(||persisted::validate_wire(11076,&json!(bytes),&[]));
        assert!(matches!(result,Ok(Err(_))));
    }
    for before in [Value::Null,json!({}),json!({"original_before":{"schema":1}})] {
        let result=std::panic::catch_unwind(||validate_persisted_cleanup(&before,None,None,None,None,None));
        assert!(matches!(result,Ok(Err(_))));
    }
}
#[tokio::test]
async fn recruit117_actual_clock_day_cancel_and_original_selection_age_stop_before_delete() {
    for fault in [Fault::ClockRegression,Fault::DayChanged,Fault::CancelPreview,Fault::StaleSelection] {
        let mut fixture=Fixture::new().await;let run=fixture.run(World::full(21),fault).await;
        assert!(!run.trace.commands.contains(&11076),"{fault:?}");assert!(run.cleanup.is_empty());
        assert!(!run.trace.commands.contains(&23201));
    }
}
#[tokio::test]
async fn recruit117_actual_equal_byte_account_settings_and_parent_replacement_invalidate_original_selection() {
    for kind in ["account","settings","source-parent"] {
        let mut fixture=Fixture::new().await;
        let path=match kind {"account"=>fixture.accounts.clone(),"settings"=>fixture.root.path().join("settings.protected"),
            _=>fixture.source.clone()};
        PREVIEW_HOOK.with(|slot|*slot.borrow_mut()=Some(Box::new(move||{
            if kind=="source-parent" {
                source_parent195::replace(&path);
            } else {equal_replace(&path);}
        })));
        let run=fixture.run(World::full(21),Fault::None).await;
        assert!(!run.trace.commands.contains(&11076),"{kind}");assert!(!run.trace.commands.contains(&23201));
        assert!(run.cleanup.is_empty());
    }
}

#[path="bossrealm_r2_cleanup_post_lock_tests.rs"]mod bossrealm_r2_post_lock;
