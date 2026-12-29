//! Actual Store/Authority/Actor/TCP/SQLite fixtures; all authored UNRUN.
use super::*;
#[path = "arena297_foreign_tests.rs"]
mod arena297_foreign_tests;
#[path = "arena274_pass_tests.rs"]
mod arena274_pass_tests;
use crate::transport::arena235::Report235;
use std::cell::RefCell;
#[path = "arena274_initial_journal_tests.rs"]
mod arena274_initial_journal_tests;
#[path="arena_goal_finish_tests.rs"]
mod goal_finish_tests;

#[path="arena295_foreign_tests.rs"]
mod arena295_foreign_tests;
#[path="arena315_public_tests.rs"]
mod arena315_public_tests;
#[path="arena_completion_tests.rs"]
mod arena_completion_tests;
#[path="usegift_native_tests.rs"]
pub(crate) mod usegift_native_tests;
#[path="story_sweep_native_tests.rs"]
pub(crate) mod story_sweep_native_tests;
#[path="pyramid_native_tests.rs"]
pub(crate) mod pyramid_native_tests;
#[path="festivalclaim_native_tests.rs"]
pub(in crate::transport) mod festivalclaim_native_tests;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum ArenaFault235 {None,Partial,MissingResult,CancelAck,SourceAfterAck,ForeignRole,Season,FullAward,FullDip,
    WrongLog,DiamondDip,DuplicateAck,LongReal,Denied,DuplicateDaily315,InvalidDailyFinish315,SavedReal315,ControlCancelCompletion,BuyNoResourceCompletion,BuyHiddenDebitCompletion,RefreshNoChangeCompletion,TicketDoubleCompletion}
thread_local! {
    static ARENA_FAULT235:Cell<Option<ArenaFault235>>=const {Cell::new(None)};
    static POINT235:RefCell<Option<Box<dyn FnOnce()>>>=const {RefCell::new(None)};
}
struct Reset235;
impl Drop for Reset235 {fn drop(&mut self){ARENA_FAULT235.with(|v|v.set(None));let _=POINT235.with(|v|v.borrow_mut().take());}}
pub(crate) fn test_point235(point:&'static str) {
    arena274_initial_journal_tests::test_point274(point);
    goal_finish_tests::point(point);
    if point=="wire-sql" {if let Some(hook)=POINT235.with(|v|v.borrow_mut().take()) {hook();}}
}
pub(crate) fn take_partial235(command:u16,bytes:&[u8])->Option<usize> {
    if command!=20203||ARENA_FAULT235.with(Cell::get)!=Some(ArenaFault235::Partial) {return None;}
    ARENA_FAULT235.with(|value|value.set(None));
    let signature=u32::from_be_bytes(bytes.get(..4).unwrap().try_into().unwrap()) as usize;
    let prefix=signature+4+7;assert!(prefix<bytes.len());Some(prefix)
}
async fn fixture235(options:Value)->Fixture {
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();
    fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"arena":options})).unwrap()).unwrap();
    let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();
    let directory=root.path().join("accounts");fs::create_dir(&directory).unwrap();let accounts=directory.join("accounts.protected");
    let store=AccountStore::new(accounts.clone());let mut row=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);
    row.binding=Some(Binding {rid:7,server_id:"ns_300".into(),name:"Fixture".into()});store.add(None,row).unwrap();
    Fixture::bind(root,source,accounts,settings,Purpose::Manual).await
}
fn options235(times:u32)->Value {json!({"times":times,"pick":"weakest","is_auto":true,"daily_only":false,"max_buy":0})}

const LOCAL_ARENA_ACCOUNTS: [&str; 2] = ["arena-local-primary", "arena-local-alias"];

fn create_arena_workspace(task: &str, options: Value) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let settings = Store::new(root.path().join("settings-v1.protected"));
    let initial = settings.create_local_workspace(None).unwrap();
    settings.save_task(initial.revision.as_deref(), task, options).unwrap();
    let accounts = AccountStore::new(root.path().join("accounts-v1.json"));
    let mut revision = None;
    for account in LOCAL_ARENA_ACCOUNTS {
        let mut row = NewAccount::temporary(account.into(), "synthetic-password".into(), Channel::Gjx);
        row.binding = Some(Binding { rid: 7, server_id: "ns_300".into(), name: "Fixture".into() });
        revision = accounts.add(revision.as_deref(), row).unwrap().revision;
    }
    root
}

async fn bind_arena_workspace(root: &Path, account: &str, now: u32) -> (Authority, Actor, TcpStream, Instant) {
    let settings = Store::new(root.join("settings-v1.protected"));
    let revision = settings.snapshot().unwrap().revision;
    let execution = ExecutionAdmission::load(&settings, revision.as_deref(), &root.join("free-rewards-v1.sqlite3")).unwrap();
    let store = AccountStore::new(root.join("accounts-v1.json"));
    let saved = store.snapshot().unwrap();
    let id = saved.accounts.iter().find(|row| row.account == account).unwrap().id.clone();
    let selected = store.select_batch(saved.revision.as_deref(), std::slice::from_ref(&id)).unwrap();
    let guard = selected.guard_for(&id).unwrap().unwrap();
    let (session, mut actor, peer, scope, _) = crate::transport::close_diagnostic_tests::seeded_actor274(7, now).await;
    actor.heartbeat_interval = Duration::from_secs(600);
    let native_started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
    let clock = actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role = crate::login::gateway::Role { rid: 7, server_id: "ns_300".into(), name: "Fixture".into(), level: 80 };
    let authority = Authority::selected_account274(&root.join("leases"), session, scope, clock,
        Constraints::role_day(), execution, guard, Purpose::Manual, role, account).await;
    (authority, actor, peer, native_started)
}

struct ArenaWorld235 {free:u32,had:u32,score:u32,replay:u32,finished:u32,result:u32,level:u32,
    post:bool,logs:Vec<Value>,wallet:Value,skip_values:Vec<u64>,rid:u32,server:String,now:u32,
    tickets:u32,full_absence:bool,bought:u32,refresh_fixture:bool,refreshes:u32,ref_time:u32,
    results:std::collections::VecDeque<u32>,ticket_empty_fixture:bool,sign_preview:bool,
    read_fault:Option<arena_completion_tests::assembly::FaultState>,assembly_faulted:bool,
    lobby_bag:Option<Vec<Value>>,opponents_empty:bool}
impl ArenaWorld235 {
    fn new(had:u32)->Self {Self {free:5,had,score:1000,replay:9000,finished:0,result:1,level:80,
        post:false,logs:Vec::new(),wallet:data(10302,json!({"lev":80,"gold":10000,"red_gold":0,"coin":5000})),
        skip_values:Vec::new(),rid:7,server:"ns_300".into(),now:NOW,
        tickets:0,full_absence:false,bought:0,refresh_fixture:false,refreshes:0,ref_time:0,
        results:std::collections::VecDeque::new(),ticket_empty_fixture:false,sign_preview:false,
        read_fault:None,assembly_faulted:false,lobby_bag:None,opponents_empty:false}}
    fn target_id(&self)->u32 {8+if self.refresh_fixture {self.refreshes}else{self.finished}}
    fn target(&self)->Value {let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["20201"].iter().find(|f|f.name=="f_list").unwrap().fields;
        let mut row=defaults(fields);row["idx"]=json!(1);row["rid"]=json!(self.target_id());row["srv_id"]=json!("ns_301");row["name"]=json!("Target");
        row["lev"]=json!(80);row["power"]=json!(1);row["score"]=json!(1000);row["status"]=json!(0);row}
    fn response(&self,command:u16,started:Instant,fault:ArenaFault235)->Vec<u8> {match command {
        1199=>frame(1199,json!({"time":self.now+started.elapsed().as_secs() as u32})),
        10300=>{let mut bytes=frame(10301,json!({"rid":if self.post&&fault==ArenaFault235::ForeignRole{99}else{self.rid},"srv_id":self.server,"name":"Fixture","lev":self.level}));
            bytes.extend(frame(10302,self.wallet.clone()));bytes},
        20030=>frame(20030,json!({"is_in_combat":0})),
        14100 if self.sign_preview=>frame(14100,json!({"day":7,"status":0})),
        20200=>frame(20200,json!({"rank":100,"score":self.score,"can_combat_num":self.free,"buy_combat_num":self.bought,"ref_time":self.ref_time,
            "start_time":self.now-86400,"end_time":if self.post&&fault==ArenaFault235::Season{self.now+172800}else{self.now+86400},"cont_win":self.finished})),
        20208=>frame(20208,json!({"had_combat_num":self.had,"num_list":[]})),
        20201=>frame(20201,json!({"f_list":if self.opponents_empty {vec![]}else{vec![self.target()]},"type":0})),
        20222=>frame(20222,json!({"log_list":self.logs})),
        10400=>{let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["10400"].iter().find(|f|f.name=="quest_list").unwrap().fields;
            let mut row=defaults(fields);row["id"]=json!(90005);row["finish"]=json!(u8::from(self.finished>=3));
            if self.post&&fault==ArenaFault235::InvalidDailyFinish315 {row["finish"]=json!(3);}
            let mut rows=vec![row.clone()];
            if self.post&&fault==ArenaFault235::DuplicateDaily315 {row["finish"]=json!(0);rows.push(row);}
            frame(10400,json!({"quest_list":rows}))},
        10500=>{if let Some(bag)=&self.lobby_bag {
                let mut bytes=frame(10500,json!({"volume":1000,"item_list":bag}));
                bytes.extend(frame(10504,json!({"item_list":[]})));return bytes;
            }
            if let Some(bytes)=arena_completion_tests::bag_completion(self) {return bytes;}
            let mut bytes=frame(10500,json!({"volume":100,"item_list":[]}));bytes.extend(frame(10504,json!({"item_list":[]})));bytes},
        _=>panic!("unexpected arena235 read {command}"),
    }}
    fn result235(&mut self,started:Instant,fault:ArenaFault235,real:bool)->Vec<u8> {
        if let Some(result)=self.results.pop_front() {assert!(matches!(result,1|2));self.result=result;}
        let selected=self.target_id();let ticket_updates=arena_completion_tests::ticket_debit_completion(self,fault);
        if let Some(bag) = &mut self.lobby_bag {
            let ticket = bag.iter_mut().find(|row| row["id"] == 42).unwrap();
            ticket["quantity"] = json!(self.tickets);
        }
        if self.free>0 {self.free-=1;}self.had+=1;self.finished+=1;self.replay+=1;self.score+=10;self.post=true;
        let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["20222"].iter().find(|f|f.name=="log_list").unwrap().fields;
        let mut row=defaults(fields);row["rid"]=json!(if fault==ArenaFault235::WrongLog{88}else{selected});row["srv_id"]=json!("ns_301");
        row["name"]=json!("Target");row["type"]=json!(1);row["ret"]=json!(u8::from(self.result==1));row["replay_id"]=json!(self.replay);
        row["time"]=json!(self.now+started.elapsed().as_secs() as u32);row["score"]=json!(10);self.logs.insert(0,row);
        let mut bytes=ticket_updates;
        if matches!(fault,ArenaFault235::FullAward|ArenaFault235::FullDip) {
            if fault==ArenaFault235::FullDip {
                let mut low=self.wallet.clone();
                low["gold"]=json!(9990);
                bytes.extend(frame(10302,low));
            }
            self.wallet["arena_cent"]=json!(10);
            bytes.extend(frame(10302,self.wallet.clone()));
        }
        if fault==ArenaFault235::DiamondDip {
            bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":9950}]})));
            bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":10000}]})));
        }
        if real {bytes.extend(frame(20006,json!({"result":self.result,"combat_type":2,"target_role_name":"Target","item_rewards":[]})));}
        bytes.extend(frame(20210,json!({"result":self.result,"score":self.score,"get_score":10,"items":[],"tar_name":"Target",
            "target_role_name":"Target","replay_id":self.replay})));bytes
    }
    fn initialization235(&self)->Vec<u8> {let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["20027"].iter().find(|f|f.name=="objects").unwrap().fields;
        let mut own=defaults(fields);own["group"]=json!(1);own["owner_id"]=json!(self.rid);own["owner_srv_id"]=json!(self.server);own["object_id"]=json!(1001);
        let mut target=defaults(fields);target["group"]=json!(2);target["owner_id"]=json!(self.target_id());target["owner_srv_id"]=json!("ns_301");target["object_id"]=json!(1002);
        frame(20027,json!({"combat_type":2,"objects":[own,target],"actor_role_name":"Fixture","target_role_name":"Target"}))}
}
#[derive(Default)]
struct ArenaTrace235 {commands:Vec<u16>,draws:Vec<Value>,clock_reads:u32,clock_replies:Vec<u32>}
async fn serve235(peer:&mut TcpStream,world:&mut ArenaWorld235,fault:ArenaFault235,cancel:&CancellationToken,started:Instant,source:&Path)->ArenaTrace235 {
    serve235_until(peer,world,fault,cancel,started,source,None).await
}
async fn serve235_until(peer:&mut TcpStream,world:&mut ArenaWorld235,fault:ArenaFault235,cancel:&CancellationToken,started:Instant,source:&Path,lobby_rounds:Option<u32>)->ArenaTrace235 {
    let mut trace=ArenaTrace235::default();let mut pending_real=false;
    let mut delayed_until=None;
    let mut final_bag_read = false;
    loop {
        let mut header=[0u8;4];
        if let Some(at)=delayed_until {
            tokio::select! {biased;
                _=tokio::time::sleep_until(at)=>{peer.write_all(&world.result235(started,fault,true)).await.unwrap();delayed_until=None;pending_real=false;continue;},
                ready=peer.readable()=>{if ready.is_err(){break;}},
            }
        }
        let read=tokio::time::timeout(Duration::from_secs(95),peer.read_exact(&mut header)).await.expect("arena235 peer watchdog after original90s invocation");
        if read.is_err(){break;}
        let length=u32::from_be_bytes(header) as usize;assert!((2..16*1024*1024).contains(&length));
        let mut bytes=vec![0;length];let mut count=0;
        while count<length {match peer.read(&mut bytes[count..]).await {Ok(0)|Err(_)=>break,Ok(n)=>count+=n}}
        if count<2 {break;}let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());
        if command==1197 {assert_eq!(count,length);continue;}
        trace.commands.push(command);
        if count<length {assert_eq!(fault,ArenaFault235::Partial);assert_eq!(command,20203);break;}
        let request=Request111 {command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)};
        let value=decoded(&request);
        if arena_completion_tests::control_completion(peer,world,command,&value,fault,cancel,started).await {continue;}
        if command==1199 {trace.clock_reads+=1;}
        if arena_completion_tests::assembly::interpose(peer,world,command,fault,started,source).await {continue;}
        if command==20203 {
            trace.draws.push(value.clone());let real=value["is_auto"]==0;world.skip_values.push(value["is_auto"].as_u64().unwrap());
            assert_eq!(value["rid"],world.target_id());assert_eq!(value["srv_id"],"ns_301");
            assert_eq!(real,world.had==0||fault==ArenaFault235::SavedReal315);
            peer.write_all(&frame(20203,json!({"code":if fault==ArenaFault235::Denied{0}else{1},"msg":"reply"}))).await.unwrap();
            if fault==ArenaFault235::Denied {continue;}
            if fault==ArenaFault235::CancelAck {cancel.cancel();continue;}
            if fault==ArenaFault235::SourceAfterAck {equal_replace(&source.join("task_params.json"));}
            if fault==ArenaFault235::MissingResult {continue;}
            if fault==ArenaFault235::DuplicateAck {peer.write_all(&frame(20203,json!({"code":1,"msg":"duplicate"}))).await.unwrap();continue;}
            if real {pending_real=true;peer.write_all(&world.initialization235()).await.unwrap();}
            else {peer.write_all(&world.result235(started,fault,false)).await.unwrap();}
            continue;
        }
        if command==20001&&pending_real {
            if fault==ArenaFault235::LongReal {delayed_until=Some(Instant::now()+Duration::from_secs(11));}
            else {peer.write_all(&world.result235(started,fault,true)).await.unwrap();pending_real=false;}
            continue;
        }
        if [20005,20019,20028,10958].contains(&command) {continue;}
        assert!(![20206,20207,20209].contains(&command));
        let reply=world.response(command,started,fault);
        let written=peer.write_all(&reply).await;
        if command==1199 && written.is_ok(){
            assert_eq!(&reply[4..6],&1199u16.to_be_bytes());
            let clock=Codec::bundled().unwrap().decode(1199,&reply[6..]).unwrap();
            assert!(clock.tail.is_empty());
            trace.clock_replies.push(u32::try_from(clock.data["time"].as_u64().unwrap()).unwrap());
        }
        if world.assembly_faulted&&written.is_err() {break;}written.unwrap();
        if lobby_rounds == Some(world.finished) {
            // The clock after the final settlement's bag closes the original read assembly.
            if command == 1199 && final_bag_read {break;}
            final_bag_read |= command == 10500;
        }
    }trace
}

pub(in crate::transport) fn lobby_arena_options() -> Value {
    options235(2)
}

pub(in crate::transport) async fn lobby_arena_peer(
    peer: &mut TcpStream, started: Instant, source: &Path, rid: u32, now: u32,
    wallet: Value, bag: Vec<Value>,
) -> (Value, Vec<Value>) {
    let mut world = ArenaWorld235::new(0);
    world.rid = rid;
    world.now = now;
    world.level = u32::try_from(wallet["lev"].as_u64().unwrap()).unwrap();
    world.wallet = wallet.clone();
    world.free = 1;
    world.tickets = 4;
    let mut seeded_bag = bag;
    assert!(!seeded_bag.iter().any(|row| row["id"] == 42 || row["base_id"] == 10103));
    let mut ticket = ordinary(42, 10103, world.tickets);
    // Match the existing arena peer's 10512 update for this instance.
    ticket["bind"] = json!(0);
    ticket["pos"] = json!(1);
    seeded_bag.push(ticket);
    world.lobby_bag = Some(seeded_bag.clone());
    let cancel = CancellationToken::new();
    let trace = serve235_until(
        peer, &mut world, ArenaFault235::None, &cancel, started, source, Some(2),
    ).await;
    assert_eq!(trace.draws, [
        json!({"rid":8,"srv_id":"ns_301","is_auto":0}),
        json!({"rid":9,"srv_id":"ns_301","is_auto":1}),
    ]);
    assert!(!trace.commands.iter().any(|&command| matches!(command, 20206 | 20207 | 20209)));
    assert_eq!((world.finished, world.free, world.tickets), (2, 0, 3));
    assert_eq!(world.wallet, wallet);
    seeded_bag.last_mut().unwrap()["quantity"] = json!(3);
    assert_eq!(world.lobby_bag.as_ref().unwrap(), &seeded_bag);
    (world.wallet, world.lobby_bag.unwrap())
}

pub(in crate::transport) fn assert_lobby_arena_receipts(journal: &Path) {
    let rows = states235(journal);
    assert_eq!(rows.len(), 2);
    for ((_, raw), free_used) in rows.iter().zip([1, 0]) {
        let row: Value = serde_json::from_str(raw).unwrap();
        assert_eq!(row["state"], "complete");
        assert_eq!(row["known"]["facts"]["freeAttemptsUsed"], free_used);
    }
}

struct ArenaRun235 {report:Result<Report235,Error>,trace:ArenaTrace235,root:tempfile::TempDir,source:PathBuf,accounts:PathBuf,settings:Store}
async fn run235(mut fixture:Fixture,mut world:ArenaWorld235,fault:ArenaFault235)->ArenaRun235 {
    let _reset=Reset235;ARENA_FAULT235.with(|value|value.set(Some(fault)));
    let actor=fixture.actor.take().unwrap();let mut peer=fixture.peer.take().unwrap();let cancel=CancellationToken::new();
    let queued=async {let result=fixture.authority.arena235(&cancel).await;fixture.authority.close().await;result};
    let server=serve235(&mut peer,&mut world,fault,&cancel,fixture.native_started,&fixture.source);
    let (report,(),trace)=tokio::join!(queued,actor.run(),server);
    ArenaRun235 {report,trace,root:fixture.root,source:fixture.source,accounts:fixture.accounts,settings:fixture.settings}
}
fn states235(path:&Path)->Vec<(String,String)> {let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='arena_attempts235_v1')",[],|row|row.get(0)).unwrap();
    if !exists{return Vec::new();}
    let mut statement=db.prepare("SELECT id,record_json FROM arena_attempts235_v1 ORDER BY rowid").unwrap();
    let rows=statement.query_map([],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();
    rows.collect::<rusqlite::Result<Vec<_>>>().unwrap()}

#[tokio::test]
async fn arena_daily_full_wallet_push_confirms_reward_but_rejects_a_dip() {
    for fault in [ArenaFault235::FullAward,ArenaFault235::FullDip] {
        let run=run235(fixture235(options235(1)).await,ArenaWorld235::new(1),fault).await;
        let report=run.report.unwrap();
        if fault==ArenaFault235::FullAward {
            assert_eq!(report.settled,1,"{:?}",report.stopped);
            assert_eq!(report.facts[0]["resources"]["walletNet"]["arena_cent"],10);
        } else {assert!(report.pending);assert_eq!(report.settled,0);}
    }
}
#[tokio::test]
async fn arena235_actual_first_real_then_proven_skip_settle_same_free_budget_and_run() {
    let run=run235(fixture235(options235(2)).await,ArenaWorld235::new(0),ArenaFault235::None).await;
    let report=run.report.unwrap();assert_eq!(report.settled,2);assert!(!report.pending);assert_eq!(report.wins,2);
    assert_eq!(run.trace.draws.iter().map(|row|row["is_auto"].clone()).collect::<Vec<_>>(),vec![json!(0),json!(1)]);
    assert!(!run.trace.commands.iter().any(|command|[20206,20207,20209].contains(command)));
    let rows=states235(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),2);
    crate::economic::arena235::check_arena_reconnect_fixture(&rows[1].1);
    let parsed=rows.iter().map(|(_,raw)|serde_json::from_str::<Value>(raw).unwrap()).collect::<Vec<_>>();
    assert!(parsed.iter().all(|row|row["state"]=="complete"));assert_eq!(parsed[0]["before"]["run"],parsed[1]["before"]["run"]);
    let db=Connection::open(run.source.join("diamond_spending.sqlite3")).unwrap();assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap(),0);
}
#[tokio::test]
async fn arena235_actual_long_first_battle_uses_native1199_without_renewing_scope() {
    let run=run235(fixture235(options235(1)).await,ArenaWorld235::new(0),ArenaFault235::LongReal).await;
    assert_eq!(run.report.unwrap().settled,1);assert!(run.trace.clock_reads>=4);assert_eq!(run.trace.draws.len(),1);
}
#[tokio::test]
async fn arena235_actual_no_free_locked_and_completed_daily_are_noop_without_buy_claim_refresh() {
    for mode in 0..3 {let mut world=ArenaWorld235::new(1);let mut options=options235(3);
        if mode==0 {world.free=0;}if mode==1 {world.level=1;}if mode==2 {world.finished=3;options["daily_only"]=json!(true);}
        let run=run235(fixture235(options).await,world,ArenaFault235::None).await;
        assert_eq!(run.report.unwrap().settled,0);assert!(run.trace.draws.is_empty());
        assert!(!run.trace.commands.iter().any(|command|[20203,20206,20207,20209].contains(command)));
    }
}
#[tokio::test]
async fn arena235_actual_partial_missing_result_cancel_and_duplicate_ack_retain_same_pending_restart() {
    for fault in [ArenaFault235::Partial,ArenaFault235::MissingResult,ArenaFault235::CancelAck,ArenaFault235::DuplicateAck,ArenaFault235::Denied] {
        let run=run235(fixture235(options235(1)).await,ArenaWorld235::new(1),fault).await;
        assert!(run.report.unwrap().pending);let before=states235(&run.source.join("diamond_spending.sqlite3"));assert_eq!(before.len(),1);
        let mut policy=crate::spending::Policy::default();policy.day_limit=1000;policy.reserve=0;policy.categories.insert("other".into(),1000);
        for account in ["recruit71","same-role-alias235"] {for day in [NOW,NOW+86400] {
            let gate=crate::spending::Gate::new(&run.source.join("diamond_spending.sqlite3"),account,"gjx",7,"ns_300",policy.clone()).unwrap();
            assert!(matches!(gate.begin("other",50,10000,i64::from(day),crate::spending::Options::default()),Err(crate::spending::Error::Pending)));
        }}
        let id=before[0].0.clone();let restart=Fixture::bind(run.root,run.source,run.accounts,run.settings,Purpose::Manual).await;
        let retry=run235(restart,ArenaWorld235::new(1),ArenaFault235::None).await;
        assert!(retry.report.unwrap().pending);assert!(retry.trace.draws.is_empty());
        let rows=states235(&retry.source.join("diamond_spending.sqlite3"));assert_eq!(rows[0].0,id);assert_eq!(rows,before);
    }
}
#[tokio::test]
async fn arena235_actual_role_season_exact_target_log_and_hidden_diamond_debit_never_complete() {
    for fault in [ArenaFault235::ForeignRole,ArenaFault235::Season,ArenaFault235::WrongLog,ArenaFault235::DiamondDip,ArenaFault235::SourceAfterAck] {
        let run=run235(fixture235(options235(1)).await,ArenaWorld235::new(1),fault).await;
        let report=run.report.unwrap();assert_eq!(report.settled,0);assert!(report.pending);assert_eq!(run.trace.draws.len(),1);
        let rows=states235(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);
        let row:Value=serde_json::from_str(&rows[0].1).unwrap();assert_ne!(row["state"],"complete");
    }
}
#[tokio::test]
async fn arena235_actual_legacy_dailywins_pending_and_confirmed_goal_are_preserved() {
    for pending in [0,1] {
        let fixture=fixture235(json!({"times":3,"target_wins":5,"daily_five":true,"daily_only":false,"max_fights":6})).await;
        let db=Connection::open(fixture.source.join("arena_daily_wins.sqlite3")).unwrap();
        db.execute_batch("CREATE TABLE daily_wins (rid INTEGER NOT NULL, server TEXT NOT NULL, day INTEGER NOT NULL,wins INTEGER NOT NULL,pending INTEGER NOT NULL,PRIMARY KEY (rid, server, day))").unwrap();
        db.execute("INSERT INTO daily_wins VALUES (7,'ns_300',?,5,?)",rusqlite::params![(i64::from(NOW)+28800)/86400,pending]).unwrap();drop(db);
        // The first capture correctly fences appearance after selection; rebind from that SAME saved source input.
        let Fixture {root,source,accounts,settings,authority,actor,peer,..}=fixture;drop((authority,actor,peer));
        let baseline=fs::read(source.join("arena_daily_wins.sqlite3")).unwrap();
        let fixture=Fixture::bind(root,source,accounts,settings,Purpose::Manual).await;
        let run=run235(fixture,ArenaWorld235::new(1),ArenaFault235::None).await;
        assert!(run.trace.draws.is_empty());assert_eq!(fs::read(run.source.join("arena_daily_wins.sqlite3")).unwrap(),baseline);
        let report=run.report.unwrap();assert_eq!(report.pending,pending==1);assert_eq!(report.goal_reached,pending==0);
    }
}
#[tokio::test]
async fn arena235_actual_win_goal_precedes_times_and_losses_obey_original_max_fights() {
    let options=json!({"times":1,"target_wins":5,"target_fights":1,"max_fights":6,"daily_only":false,"is_auto":true});
    let run=run235(fixture235(options).await,ArenaWorld235::new(1),ArenaFault235::None).await;
    let report=run.report.unwrap();assert_eq!(report.wins,5);assert_eq!(report.settled,5);assert!(report.goal_reached);
    assert_eq!(run.trace.draws.len(),5);
    let options=json!({"times":1,"target_wins":2,"max_fights":2,"daily_only":false,"is_auto":true});
    let mut world=ArenaWorld235::new(1);world.result=2;
    let run=run235(fixture235(options).await,world,ArenaFault235::None).await;
    let report=run.report.unwrap();assert_eq!(report.wins,0);assert_eq!(report.settled,2);assert!(!report.goal_reached);
    assert_eq!(run.trace.draws.len(),2);
}
#[tokio::test]
async fn arena235_actual_old_spending_pending_refuses_before_any_battle_attempt() {
    let fixture=fixture235(options235(1)).await;let path=fixture.journal();
    let mut policy=crate::spending::Policy::default();policy.day_limit=1000;policy.reserve=0;policy.categories.insert("other".into(),1000);
    let gate=crate::spending::Gate::new(&path,"recruit71","gjx",7,"ns_300",policy).unwrap();
    let _pending=gate.begin("other",50,10000,i64::from(NOW),crate::spending::Options::default()).unwrap();
    let run=run235(fixture,ArenaWorld235::new(1),ArenaFault235::None).await;
    assert_eq!(run.report.unwrap().settled,0);assert!(run.trace.draws.is_empty());assert!(states235(&path).is_empty());
    assert_eq!(Connection::open(&path).unwrap().query_row::<u32,_,_>("SELECT COUNT(*) FROM entries WHERE state='pending'",[],|row|row.get(0)).unwrap(),1);
}
#[tokio::test]
async fn arena235_actual_source_changed_during_real_wire_sql_wait_never_sends_and_stays_pending() {
    let fixture=fixture235(options235(1)).await;let path=fixture.journal();let source=fixture.source.join("task_params.json");
    let worker=Arc::new(Mutex::new(None));let keep=worker.clone();
    POINT235.with(|slot|*slot.borrow_mut()=Some(Box::new(move||{
        let (held,received)=std::sync::mpsc::channel();
        let join=std::thread::spawn(move||{
            let db=Connection::open(&path).unwrap();db.execute_batch("BEGIN IMMEDIATE").unwrap();held.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(120));equal_replace(&source);db.execute_batch("ROLLBACK").unwrap();
        });
        received.recv().unwrap();*keep.lock().unwrap()=Some(join);
    })));
    let run=run235(fixture,ArenaWorld235::new(1),ArenaFault235::None).await;
    worker.lock().unwrap().take().unwrap().join().unwrap();
    let report=run.report.unwrap();assert_eq!(report.settled,0);assert!(report.pending);assert!(run.trace.draws.is_empty());
    let rows=states235(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);
    let row:Value=serde_json::from_str(&rows[0].1).unwrap();assert_eq!(row["state"],"wire_entered");
}
#[tokio::test]
async fn arena235_actual_os_ready_native_state_after_wire_sql_is_not_sent_or_retried() {
    use std::io::Write;
    use std::os::windows::io::AsSocket;
    let fixture=fixture235(options235(1)).await;
    let mut native=std::net::TcpStream::from(fixture.peer.as_ref().unwrap().as_socket().try_clone_to_owned().unwrap());
    POINT235.with(|slot|*slot.borrow_mut()=Some(Box::new(move||{
        native.write_all(&frame(20208,json!({"had_combat_num":999,"num_list":[]}))).unwrap();
    })));
    let run=run235(fixture,ArenaWorld235::new(1),ArenaFault235::None).await;
    let report=run.report.unwrap();assert!(report.pending);assert_eq!(report.settled,0);assert!(run.trace.draws.is_empty());
    let rows=states235(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);
    let row:Value=serde_json::from_str(&rows[0].1).unwrap();assert_eq!(row["state"],"wire_entered");
}
#[tokio::test]
async fn arena235_actual_complete_history_corruption_is_rejected_by_old_gate_without_new_debit() {
    let run=run235(fixture235(options235(1)).await,ArenaWorld235::new(1),ArenaFault235::None).await;
    assert_eq!(run.report.unwrap().settled,1);let path=run.source.join("diamond_spending.sqlite3");
    let db=Connection::open(&path).unwrap();let (id,raw)=states235(&path).pop().unwrap();
    let mut record:Value=serde_json::from_str(&raw).unwrap();record["known"]["facts"]["freeAttemptsUsed"]=json!(0);
    db.execute("UPDATE arena_attempts235_v1 SET record_json=? WHERE id=?",rusqlite::params![serde_json::to_string(&record).unwrap(),id]).unwrap();drop(db);
    let mut policy=crate::spending::Policy::default();policy.day_limit=1000;policy.reserve=0;policy.categories.insert("other".into(),1000);
    let gate=crate::spending::Gate::new(&path,"same-role-alias235","gjx",7,"ns_300",policy).unwrap();
    assert!(matches!(gate.begin("other",50,10000,i64::from(NOW),crate::spending::Options::default()),Err(crate::spending::Error::Storage)));
    assert_eq!(Connection::open(&path).unwrap().query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap(),0);
}

#[path="guildbox_native_tests.rs"]
mod guildbox_native_tests;

#[path="element_native_tests.rs"]
mod element_native_tests;

#[path="heaven_native_tests.rs"]
pub(in crate::transport) mod heaven_native_tests;

#[path="arena_late_pending_tests.rs"]
mod late_pending;

#[path="arena_timing_native_tests90.rs"]mod timing90;

#[path="bossrealm_native_tests.rs"]
pub(crate) mod bossrealm_native_tests;

#[path="endless2_native_tests.rs"]
pub(crate) mod endless2_native_tests;

#[path="helper_native_tests.rs"]
mod helper_native_tests;

#[path="blackshop_native_tests.rs"]
pub(crate) mod blackshop_native_tests;
#[path="guildsecret_native_tests.rs"]
pub(crate) mod guildsecret_native_tests;

#[path="interstellar_native_tests.rs"]pub(crate) mod interstellar_native_tests;

#[path="labyrinth_native_tests.rs"]pub(crate) mod labyrinth_native_tests;

#[path="pvp_complete_native_tests.rs"]
mod pvp_complete_native_tests;
