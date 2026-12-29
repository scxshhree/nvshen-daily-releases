//! Actual service/AccountStore/Store/Actor/TCP/same SQLite definitions; UNRUN.
use super::*;
use crate::free_rewards::Kind;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Fault{PreflightRoleSilent,PushReward,PushForeignRole,PushLevelChange,Handshake,TwoWaves,ManyActions,ForeignBattleTeam,None,MissingAck,SecondMissingAck,Rejected,NoSettlement,WrongCombat,WrongCount,WrongHp,NoReward,GoldDip,Refund,DuplicateAck,DuplicateSettlement,
    PartialRead,MalformedRead,ForeignRole,ChangedFormation,PrimarySilent,PrimaryPartial,PrimaryMalformed,ReadCancel,ReadLate,Idle,SlowSnapshot,SlowSnapshotSource,SourceAfterAck,TimedTwo,TimedSecondUnknown,TimedBefore180,TimedAt180,FragmentedProgress}
struct World{login_push:bool,turn:u16,wave:u8,rid:u32,now:u32,state:Value,wallet:Value,heroes:Vec<Value>,formation:Value,items:Vec<Value>,fights:u32,claims:u32,target:u32,battle_started:Option<Instant>}
impl World{
    fn new(rid:u32)->Self{
        let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["11025"].iter().find(|field|field.name=="partners").unwrap().fields;
        let heroes=(1..=5).map(|id|{let mut row=defaults(fields);row["partner_id"]=json!(id);row["bid"]=json!(10100+id);row["power"]=json!(1000-id);row["lev"]=json!(120);row["star"]=json!(5);row}).collect();
        let mut wallet=ArenaWorld235::new(1).wallet;wallet["lev"]=json!(120);wallet["gold"]=json!(10000);wallet["red_gold"]=json!(400);wallet["coin"]=json!(50000);
        Self{login_push:false,turn:0,wave:0,rid,now:NOW,state:json!({"day":1,"num":2,"buy_num":0,"list":(1..=3).map(|id|json!({"id":id,"group":id,"boss_id":88800+id,"hp":100,"max_hp":100,"status":1,"endtime":3600})).collect::<Vec<_>>()}),wallet,heroes,
            formation:json!({"type":0,"formation_type":1,"pos_info":(1..=5).map(|pos|json!({"pos":pos,"id":pos})).collect::<Vec<_>>(),"hallows_id":4}),
            items:vec![],fights:0,claims:0,target:1,battle_started:None}
    }
    fn role(&self,fault:Fault)->Value{json!({"rid":if fault==Fault::ForeignRole{self.rid+1}else{self.rid},"srv_id":"ns_300","name":"Fixture","lev":120})}
    fn info(&self,started:Instant)->Value{let mut state=self.state.clone();for row in state["list"].as_array_mut().unwrap(){row["endtime"]=json!(row["endtime"].as_u64().unwrap().saturating_sub(started.elapsed().as_secs()));}state}
}
#[derive(Default)]struct Trace{commands:Vec<u16>,writes:Vec<(u16,Value)>,controls:Vec<u16>,accepted_at:Vec<Instant>,settled_at:Vec<Instant>}
async fn peer_loop(peer:&mut TcpStream,w:&mut World,fault:Fault,started:Instant,source:&Path)->Trace{
    peer_loop_until(peer,w,fault,started,source,false).await
}
async fn peer_loop_until(peer:&mut TcpStream,w:&mut World,fault:Fault,started:Instant,source:&Path,handoff_after_claim:bool)->Trace{
    let mut trace=Trace::default();
    loop{
        let mut head=[0;4];if tokio::time::timeout(Duration::from_secs(185),peer.read_exact(&mut head)).await.expect("original180s watchdog").is_err(){break;}
        let size=u32::from_be_bytes(head)as usize;assert!((2..16*1024*1024).contains(&size));let mut raw=vec![0;size];if peer.read_exact(&mut raw).await.is_err(){break;}
        let command=u16::from_be_bytes(raw[..2].try_into().unwrap());if command==1197{continue;}trace.commands.push(command);
        let request=Request111{command,body:raw[2..].to_vec(),complete:true,signature:needs_signature(command)};let values=decoded(&request);
        let changed=!trace.writes.is_empty();let mut reply=match command{
            1199=>frame(1199,json!({"time":w.now+started.elapsed().as_secs()as u32})),
            10300 if w.login_push||fault==Fault::PreflightRoleSilent=>continue,
            10300=>{let mut out=frame(10301,w.role(if changed{fault}else{Fault::None}));out.extend(frame(10302,w.wallet.clone()));out},
            31000=>frame(31000,w.info(started)),
            10500=>frame(10500,json!({"volume":100,"open_times":0,"item_list":w.items})),
            10501|10502|10503=>frame(command,json!({"volume":100,"open_times":0,"item_list":[]})),
            11025=>{if fault==Fault::PrimarySilent{continue;}
                let out=frame(command,json!({"sort_type":0,"num":100,"buy_num":0,"partners":w.heroes}));
                if fault==Fault::PrimaryPartial{let _=peer.write_all(&out[..out.len()-1]).await;continue;}
                if fault==Fault::PrimaryMalformed{let _=peer.write_all(&codec::frame(command,&[0]).unwrap()).await;continue;}out},
            11000=>{let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["11000"].iter().find(|field|field.name=="partners").unwrap().fields;
                let rows=w.heroes.iter().map(|hero|{let mut row=defaults(fields);for field in fields{if let Some(value)=hero.get(&field.name){row[&field.name]=value.clone();}}row}).collect::<Vec<_>>();frame(command,json!({"sort_type":0,"num":100,"buy_num":0,"partners":rows}))},
            11211=>{assert_eq!(values,json!({"type":0}));let mut formation=w.formation.clone();if changed&&fault==Fault::ChangedFormation{formation["hallows_id"]=json!(99);}frame(command,formation)},
            20030=>frame(command,json!({"is_in_combat":0})),
            31001=>{assert_eq!(values,json!({"id":1}));w.target=values["id"].as_u64().unwrap()as u32;w.fights+=1;w.wave=1;trace.writes.push((command,values));
                if fault==Fault::SourceAfterAck{equal_replace(&source.join("task_params.json"));}
                if fault==Fault::MissingAck||fault==Fault::SecondMissingAck&&w.fights==2{continue;}
                if fault==Fault::Rejected{frame(command,json!({"code":0,"msg":"rejected"}))}else{
                    w.battle_started=Some(Instant::now());trace.accepted_at.push(w.battle_started.unwrap());
                    let mut out=frame(command,json!({"code":1,"msg":"accepted"}));if fault==Fault::DuplicateAck{out.extend(out.clone());}
                    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["20013"].iter().find(|field|field.name=="objects").unwrap().fields;
                    let objects=w.formation["pos_info"].as_array().unwrap().iter().map(|slot|{let mut row=defaults(fields);row["group"]=json!(1);row["owner_id"]=json!(if fault==Fault::ForeignBattleTeam{w.rid+1}else{w.rid});row["owner_srv_id"]=json!("ns_300");row["object_id"]=slot["id"].clone();row}).collect::<Vec<_>>();
                    if fault==Fault::Handshake{out.extend(frame(10957,json!({})));}else{out.extend(frame(20013,json!({"combat_type":if fault==Fault::WrongCombat{9}else{111},"objects":objects})));}out}},
            10958=>{assert_eq!(values,json!({"combat_msg":"[fight_type:111]"}));trace.controls.push(command);review_initialization(w,20013)},
            20001|20028=>{trace.controls.push(command);let mut out=frame(command,json!({"code":1,"msg":""}));
                if fault!=Fault::Idle{out.extend(frame(20002,json!({"combat_type":111,"action_count":1})));}out},
            20019=>{trace.controls.push(command);frame(20004,json!({"combat_type":111,"action_count":1}))},
            20005=>{trace.controls.push(command);if fault==Fault::NoSettlement||fault==Fault::TimedSecondUnknown&&w.fights==2{continue;}
                if fault==Fault::FragmentedProgress&&w.turn==0{
                    w.turn=1;
                    // The first three bytes were delivered synchronously just after the control commit.
                    let next=frame(20002,json!({"combat_type":111,"action_count":2}));
                    if peer.write_all(&next[3..]).await.is_err(){break;}
                    continue;
                }
                if matches!(fault,Fault::TimedTwo|Fault::TimedSecondUnknown|Fault::TimedBefore180|Fault::TimedAt180){
                    let wait=match fault{Fault::TimedBefore180=>170,Fault::TimedAt180=>181,_=>100};
                    if w.battle_started.unwrap().elapsed()<Duration::from_secs(wait){tokio::time::sleep(Duration::from_secs(2)).await;let next=frame(20002,json!({"combat_type":111,"action_count":w.turn}));w.turn=w.turn.saturating_add(1);if peer.write_all(&next).await.is_err(){break;}continue;}
                }if fault==Fault::ManyActions&&w.turn<130{w.turn+=1;let next=frame(20002,json!({"combat_type":111,"action_count":w.turn}));if peer.write_all(&next).await.is_err(){break;}continue;}if fault==Fault::TwoWaves&&w.wave==1{w.wave=2;let next=review_initialization(w,20020);if peer.write_all(&next).await.is_err(){break;}continue;}
                if fault!=Fault::WrongCount{w.state["num"]=json!(w.state["num"].as_u64().unwrap()-1);}
                let row=&mut w.state["list"][0];let damage=40u32;
                row["hp"]=json!(row["hp"].as_u64().unwrap().saturating_sub(u64::from(damage)+u64::from(fault==Fault::WrongHp)));
                if row["hp"]==0{row["status"]=json!(2);}
                trace.settled_at.push(Instant::now());
                let (awards,item_update)=if fault==Fault::PushReward{push_flow::credit_fight_item(w)}else{(vec![],vec![])};
                let mut out=frame(31005,json!({"combat_type":111,"result":0,"all_dps":damage,"item_rewards":awards}));out.extend(item_update);if fault==Fault::DuplicateSettlement{out.extend(out.clone());}
                if matches!(fault,Fault::PushForeignRole|Fault::PushLevelChange){
                    let mut role=w.role(Fault::None);if fault==Fault::PushForeignRole{role["rid"]=json!(w.rid+1);}else{role["lev"]=json!(121);}
                    out.extend(frame(10301,role));
                }
                if matches!(fault,Fault::GoldDip|Fault::Refund){out.extend(frame(10305,json!({"assets":[{"label":3,"val":9999}]})));if fault==Fault::Refund{out.extend(frame(10305,json!({"assets":[{"label":3,"val":10000}]})));}else{w.wallet["gold"]=json!(9999);}}out},
            31004=>{let id=values["id"].as_u64().unwrap();trace.writes.push((command,values));w.claims+=1;
                if fault==Fault::MissingAck{continue;}if fault==Fault::Rejected{frame(command,json!({"code":0,"msg":"rejected"}))}else{
                    w.state["list"][(id-1)as usize]["status"]=json!(3);
                    if fault!=Fault::NoReward{let rules:Value=serde_json::from_str(include_str!("../../../../data/bossrealm-native-rules.json")).unwrap();
                        for reward in rules["realms"][id.to_string()]["killReward"].as_array().unwrap(){let label=if reward[0]==1{"coin"}else{"gold"};w.wallet[label]=json!(w.wallet[label].as_u64().unwrap()+reward[1].as_u64().unwrap());}}
                    let mut out=frame(command,json!({"code":1,"msg":"accepted"}));
                    if fault==Fault::PushReward||handoff_after_claim{out.extend(frame(10305,json!({"assets":[{"label":1,"val":w.wallet["coin"]},{"label":3,"val":w.wallet["gold"]}]})));}
                    out}},
            _=>panic!("unowned BOSS-secret command {command}"),
        };
        if command==10503&&matches!(fault,Fault::SlowSnapshot|Fault::SlowSnapshotSource){
            tokio::time::sleep(Duration::from_millis(3400)).await;
            if fault==Fault::SlowSnapshotSource{equal_replace(&source.join("task_params.json"));}
        }
        if command==31000&&!changed{
            if fault==Fault::PartialRead{reply.truncate(3);}
            if fault==Fault::MalformedRead{reply=codec::frame(command,&[0]).unwrap();}
            if fault==Fault::ReadLate{tokio::time::sleep(Duration::from_secs(7)).await;}
        }
        if peer.write_all(&reply).await.is_err(){break;}
        if handoff_after_claim&&w.claims==1&&trace.commands.ends_with(&[1199,31000,11211,1199]){break;}
    }trace
}

pub(super) async fn lobby_bossrealm_fight_and_claim_peer(
    peer:&mut TcpStream,started:Instant,source:&Path,rid:u32,now:u32,wallet:&mut Value,items:&[Value],
) {
    let mut world=World::new(rid);
    world.now=now;
    world.wallet=wallet.clone();
    world.items=items.to_vec();
    world.state["num"]=json!(1);
    world.state["list"][0]["hp"]=json!(40);
    let trace=peer_loop_until(peer,&mut world,Fault::None,started,source,true).await;
    assert_eq!(trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),[31001,31004]);
    assert_eq!((world.fights,world.claims),(1,1));
    *wallet=world.wallet;
}
fn options()->Value{json!({"dry_run":false,"challenge":true,"claim":true,"max_fights":2,"realm":0})}
async fn fixture(value:Value,rid:u32,shared:Option<PathBuf>,epoch:u32)->Fixture{
    let root=tempfile::tempdir().unwrap();let source=shared.unwrap_or_else(||root.path().join("legacy"));
    if !source.exists(){fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"bossrealm":value})).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();}
    let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();
    let directory=root.path().join("accounts");fs::create_dir(&directory).unwrap();let accounts=directory.join("accounts.protected");let store=AccountStore::new(accounts.clone());
    let mut row=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);row.binding=Some(Binding{rid,server_id:"ns_300".into(),name:"Fixture".into()});
    let saved=store.add(None,row).unwrap();let id=saved.accounts[0].id.clone();let selection=store.select_batch(saved.revision.as_deref(),&[id.clone()]).unwrap();let guard=selection.guard_for(&id).unwrap().unwrap();
    let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,epoch).await;actor.heartbeat_interval=Duration::from_secs(600);
    let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role=crate::login::gateway::Role{rid,server_id:"ns_300".into(),name:"Fixture".into(),level:120};
    let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    Fixture{root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}
struct Run{batch:Result<crate::tasks::Batch,String>,trace:Trace,root:tempfile::TempDir,source:PathBuf,accounts:PathBuf,settings:Store}
#[inline(never)]fn execute(f:Fixture,world:World,fault:Fault)->std::pin::Pin<Box<dyn std::future::Future<Output=Run>>>{Box::pin(run_inner(f,world,fault))}
async fn run_inner(f:Fixture,mut world:World,fault:Fault)->Run{
    let Fixture{root,source,accounts,settings,authority,actor,peer,native_started}=f;
    let(service,execution,http)=authority.arena315_into_service().await;let mut peer=peer.unwrap();let rid=world.rid;
    let active=async{assert!(service.run_tasks(vec!["bossrealm".into()],7,rid,"ns_300".into(),execution.reward_admission().clone()).await.is_err());
        let result=service.run_admitted_tasks(vec!["bossrealm".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;result};
    // Session::connect schedules the socket owner separately on the same runtime.
    let socket=tokio::spawn(actor.unwrap().run());
    let(batch,closed,trace)=tokio::join!(Box::pin(active),socket,Box::pin(peer_loop(&mut peer,&mut world,fault,native_started,&source)));
    closed.unwrap();eprintln!("BOSS_NATIVE_DIAGNOSTIC batch={:?}; commands={:?}; writes={}; controls={:?}",batch,trace.commands,trace.writes.len(),trace.controls); assert_eq!(http.completed().0,0);
    Run{batch,trace,root,source,accounts,settings}
}
pub(super) fn rows(path:&Path)->Vec<Value>{if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='bossrealm_attempts_v1')",[],|row|row.get(0)).unwrap();if !exists{return vec![];}
    let mut query=db.prepare("SELECT record_json FROM bossrealm_attempts_v1 ORDER BY rowid").unwrap();let out=query.query_map([],|row|row.get::<_,String>(0)).unwrap().map(|raw|serde_json::from_str(&raw.unwrap()).unwrap()).collect();out}

const LOCAL_ACCOUNTS: [&str; 2] = ["boss-local-primary", "boss-local-alias"];

fn local_bossrealm_workspace() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let settings = Store::new(root.path().join("settings.protected"));
    settings.create_local_workspace(None).unwrap();
    let source = settings.legacy_source().unwrap().unwrap();
    let accounts = AccountStore::new(root.path().join("accounts.protected"));
    let mut revision = None;
    for account in LOCAL_ACCOUNTS {
        let mut row = NewAccount::temporary(account.into(), "synthetic-password".into(), Channel::Gjx);
        row.binding = Some(Binding { rid: 7, server_id: "ns_300".into(), name: "Fixture".into() });
        revision = accounts.add(revision.as_deref(), row).unwrap().revision;
    }
    (root, source)
}

#[inline(never)]
fn run_local_bossrealm_lobby<'a>(
    root: &'a Path, source: &'a Path, account: &'static str, mut world: World, fault: Fault,
) -> std::pin::Pin<Box<dyn std::future::Future<Output=(crate::tasks::Batch,Trace)> + 'a>> {
    Box::pin(async move {
        let _entry = crate::tasks::recruit_entry180_fixture::BossrealmEntry::enter();
        let settings = Store::new(root.join("settings.protected"));
        let saved = settings.snapshot().unwrap();
        let accounts = AccountStore::new(root.join("accounts.protected"));
        let library = accounts.snapshot().unwrap();
        let id = library.accounts.iter().find(|row| row.account == account).unwrap().id.clone();
        let selected = accounts.select_batch(library.revision.as_deref(), &[id.clone()]).unwrap();
        let guard = selected.guard_for(&id).unwrap().unwrap();
        let execution = ExecutionAdmission::load(&settings, saved.revision.as_deref(), &root.join("free-rewards-v1.sqlite3"))
            .unwrap().for_daily_dungeon_lobby();
        let (session, mut actor, mut peer, scope, _) = crate::transport::close_diagnostic_tests::seeded_actor274(7,world.now).await;
        actor.heartbeat_interval = Duration::from_secs(600);
        let started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
        let clock = actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
        let role = crate::login::gateway::Role { rid: 7, server_id: "ns_300".into(), name: "Fixture".into(), level: 120 };
        let authority = Authority::selected_account274(&root.join("leases"), session, scope, clock,
            Constraints::role_day(), execution, guard, Purpose::Manual, role, account).await;
        let (service, execution, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let caller = async {
            let result = service.run_prepared_tasks(vec!["bossrealm".into()], 7, 7, "ns_300".into(), execution).await;
            service.disconnect().await;
            result.unwrap()
        };
        let actor = tokio::spawn(actor.run());
        let (batch, closed, trace) = tokio::join!(Box::pin(caller), actor, Box::pin(peer_loop(&mut peer, &mut world, fault, started, source)));
        closed.unwrap();
        assert_eq!(http.completed().0, 0);
        (batch, trace)
    })
}

#[tokio::test]
async fn bossrealm_local_workspace_lobby_settles_free_fight_and_claim_without_old_settings() {
    let (root, source) = local_bossrealm_workspace();
    let journal = source.join("diamond_spending.sqlite3");
    let settings = fs::read(root.path().join("settings.protected")).unwrap();
    let accounts = fs::read(root.path().join("accounts.protected")).unwrap();
    let mut world = World::new(7);
    world.state["num"] = json!(1);
    world.state["list"][0]["hp"] = json!(40);
    let (batch, trace) = run_local_bossrealm_lobby(root.path(), &source, LOCAL_ACCOUNTS[0], world, Fault::None).await;
    assert_eq!(batch.results[0].kind, Kind::Completed, "{}", batch.results[0].detail);
    assert_eq!(batch.results[0].done, 2);
    assert_eq!(trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(), [31001,31004]);
    let records = rows(&journal);
    assert_eq!(records.len(), 2);
    assert!(records.iter().all(|r| r["state"] == "complete" && r["before"]["schema"] == 2));
    assert!(records.iter().all(|r| r["before"]["source"]["daily"].is_null() && r["before"]["derived"].is_null()));
    let identity = crate::spending::identity(LOCAL_ACCOUNTS[0], Channel::Gjx.id(), 7, "ns_300").unwrap();
    assert!(!crate::economic::Journal::for_role(&journal,&identity,7,"ns_300").unwrap().bossrealm_pending().unwrap());
    let db = Connection::open_with_flags(&journal, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries", [], |r| r.get(0)).unwrap(), 0);
    assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(), settings);
    assert_eq!(fs::read(root.path().join("accounts.protected")).unwrap(), accounts);
    assert!(!source.join("task_params.json").exists());
}

#[tokio::test]
async fn bossrealm_local_workspace_lobby_unknown_refuses_same_role_alias_after_reopen() {
    let (root, source) = local_bossrealm_workspace();
    let journal = source.join("diamond_spending.sqlite3");
    let (first, trace) = run_local_bossrealm_lobby(root.path(), &source, LOCAL_ACCOUNTS[0], World::new(7), Fault::MissingAck).await;
    assert_eq!(first.results[0].kind, Kind::Pending, "{}", first.results[0].detail);
    assert_eq!(first.results[0].done, 0);
    assert_eq!(trace.writes, [(31001,json!({"id":1}))]);
    let original = rows(&journal);
    assert_eq!(original.len(), 1);
    assert_eq!(original[0]["state"], "wire_entered");
    let mut world = World::new(7);
    world.now += 86400;
    let (again, trace) = run_local_bossrealm_lobby(root.path(), &source, LOCAL_ACCOUNTS[1], world, Fault::None).await;
    assert_eq!(again.results[0].kind, Kind::Pending, "{}", again.results[0].detail);
    assert_eq!(again.results[0].done, 0);
    assert!(trace.commands.is_empty(), "{:?}", trace.commands);
    assert_eq!(rows(&journal), original);
}

#[tokio::test]
async fn bossrealm_foreign_accounted_row_stops_before_role_refresh_without_changing_ledger(){
    let f=fixture(options(),7,None,NOW).await;
    let path=f.source.join("diamond_spending.sqlite3");
    let id=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let db=Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE entries (id TEXT PRIMARY KEY,identity TEXT NOT NULL,day INTEGER NOT NULL,category TEXT NOT NULL,reserved INTEGER NOT NULL,spent INTEGER,income INTEGER NOT NULL DEFAULT 0,state TEXT NOT NULL,created INTEGER NOT NULL,updated INTEGER NOT NULL)").unwrap();
    db.execute("INSERT INTO entries VALUES ('prior',?,1,'quickbattle',50,50,0,'accounted',1,1)",[&id]).unwrap();drop(db);
    let original=fs::read(&path).unwrap();
    let run=execute(f,World::new(7),Fault::PreflightRoleSilent).await;
    let row=&run.batch.as_ref().unwrap().results[0];
    assert_eq!(row.kind,Kind::Pending,"{}",row.detail);assert_eq!(row.done,0);
    assert!(!run.trace.commands.contains(&10300));assert!(run.trace.writes.is_empty());
    assert_eq!(fs::read(&path).unwrap(),original);
}
#[tokio::test]
async fn bossrealm_preflight_silent_role_identifies_stage_without_opening_a_battle_attempt(){
    let mut f=fixture(options(),7,None,NOW).await;
    let actor=f.actor.as_mut().unwrap();
    actor.latest_role=None;
    actor.latest_role_received_at=None;
    let run=execute(f,World::new(7),Fault::PreflightRoleSilent).await;
    let row=&run.batch.as_ref().unwrap().results[0];
    assert_eq!(row.kind,Kind::Failed);assert_eq!(row.done,0);
    assert!(row.detail.contains("战前读取当前角色失败"),"{}",row.detail);
    assert_eq!(run.trace.commands.iter().filter(|&&c|c==10300).count(),1);
    assert!(run.trace.writes.is_empty());assert!(rows(&run.source.join("diamond_spending.sqlite3")).is_empty());
}
#[tokio::test]
async fn bossrealm_original_two_native_fights_keep_story_team_full_sources_and_zero_spending(){
    let f=fixture(options(),7,None,NOW).await;let original=fs::read(f.source.join("task_params.json")).unwrap();let protected=fs::read(f.root.path().join("settings.protected")).unwrap();
    let run=execute(f,World::new(7),Fault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,2);
    assert_eq!(run.trace.writes.iter().map(|r|r.0).collect::<Vec<_>>(),vec![31001,31001]);assert_eq!(run.trace.controls,vec![20028,20019,20005,20028,20019,20005]);
    assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),original);assert_eq!(fs::read(run.root.path().join("settings.protected")).unwrap(),protected);
    let records=rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records.len(),2);assert_ne!(records[0]["before"]["attempt"],records[1]["before"]["attempt"]);assert!(records.iter().all(|r|r["state"]=="complete"&&r["before"]["schema"]==2));
    assert!(run.trace.commands.contains(&10300));
    assert_eq!(Connection::open(run.source.join("diamond_spending.sqlite3")).unwrap().query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap(),0);
    assert!(!run.trace.commands.iter().any(|c|matches!(*c,31002|31003|31005|11212|20062)));
}
#[tokio::test]
async fn bossrealm106_no_eligible_target_reads_only_realm_and_clock(){
    let mut w=World::new(7);
    for row in w.state["list"].as_array_mut().unwrap(){row["hp"]=json!(0);row["status"]=json!(3);}
    let run=execute(fixture(options(),7,None,NOW).await,w,Fault::None).await;
    let row=&run.batch.as_ref().unwrap().results[0];
    assert_eq!(row.kind,Kind::Ready);assert_eq!(row.done,0);
    assert!(row.detail.contains("没有符合设置的挑战目标"));
    assert_eq!(row.evidence[0]["opening"]["state"]["num"],2);
    assert_eq!(row.evidence[0]["opening"]["walletPushVerified"],false);
    assert_eq!(run.trace.commands,vec![1199,31000]);assert!(run.trace.writes.is_empty());
    assert!(rows(&run.source.join("diamond_spending.sqlite3")).is_empty());
}
#[tokio::test]
async fn bossrealm106_zero_fights_with_reward_still_checks_assets_and_claims(){
    let mut w=World::new(7);w.state["num"]=json!(0);
    w.state["list"][1]["hp"]=json!(0);w.state["list"][1]["status"]=json!(2);
    let run=execute(fixture(options(),7,None,NOW).await,w,Fault::None).await;
    let row=&run.batch.as_ref().unwrap().results[0];
    assert_eq!(row.kind,Kind::Completed,"{}",row.detail);assert_eq!(row.done,1);
    let claim=run.trace.commands.iter().position(|&c|c==31004).unwrap();
    assert!(run.trace.commands[..claim].contains(&10300));
    assert_eq!(run.trace.writes,vec![(31004,json!({"id":2}))]);
    assert_eq!(rows(&run.source.join("diamond_spending.sqlite3")).len(),1);
}
#[tokio::test]
async fn bossrealm106_invalid_opening_state_is_not_already_satisfied(){
    let mut w=World::new(7);w.state["num"]=json!(0);w.state["list"][0]["group"]=json!(99);
    let run=execute(fixture(options(),7,None,NOW).await,w,Fault::None).await;
    let row=&run.batch.as_ref().unwrap().results[0];
    assert_eq!(row.kind,Kind::Failed);assert_eq!(row.done,0);assert!(run.trace.writes.is_empty());
    assert!(rows(&run.source.join("diamond_spending.sqlite3")).is_empty());
}
#[tokio::test]
async fn bossrealm_existing_ready_claim_precedes_challenge_and_confirms_native_wallet_reward(){
    let mut w=World::new(7);w.state["list"][1]["hp"]=json!(0);w.state["list"][1]["status"]=json!(2);
    let run=execute(fixture(options(),7,None,NOW).await,w,Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,3);
    assert_eq!(run.trace.writes[0],(31004,json!({"id":2})));assert_eq!(rows(&run.source.join("diamond_spending.sqlite3"))[0]["known"]["facts"]["claims"],1);
}
#[tokio::test]
async fn bossrealm_killed_target_claim_is_separate_durable_attempt_with_exact_rewards(){
    let mut w=World::new(7);w.state["list"][0]["hp"]=json!(40);
    let run=execute(fixture(options(),7,None,NOW).await,w,Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,2);
    assert_eq!(run.trace.writes.iter().map(|r|r.0).collect::<Vec<_>>(),vec![31001,31004]);assert_eq!(rows(&run.source.join("diamond_spending.sqlite3")).len(),2);
}
#[tokio::test]
async fn bossrealm_dry_false_zero_and_disabled_modes_keep_saved_unknowns_and_never_write(){
    for mode in 0..3{let mut value=options();value["future"]=json!({"false":false,"zero":0,"empty":[]});
        if mode==0{value["dry_run"]=json!(true);}else{value["claim"]=json!(false);if mode==1{value["max_fights"]=json!(0);}else{value["challenge"]=json!(false);}}
        let run=execute(fixture(value,7,None,NOW).await,World::new(7),Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());
        assert_eq!(run.trace.commands.iter().filter(|c|**c==31000).count(),1);assert!(!run.trace.commands.contains(&11025));assert!(rows(&run.source.join("diamond_spending.sqlite3")).is_empty());}
}
#[tokio::test]
async fn bossrealm_accepted_ack_without_exact_result_count_hp_rewards_or_idle_remains_unknown(){
    for fault in [Fault::MissingAck,Fault::NoSettlement,Fault::WrongCombat,Fault::WrongCount,Fault::WrongHp,Fault::DuplicateAck,Fault::DuplicateSettlement,Fault::ForeignRole,Fault::ChangedFormation,Fault::SourceAfterAck]{
        let run=execute(fixture(options(),7,None,NOW).await,World::new(7),fault).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending,"{fault:?}");assert_eq!(batch.results[0].done,0);assert_eq!(run.trace.writes.len(),1);
        assert_ne!(rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");}
}
#[tokio::test]
async fn bossrealm_claim_ack_without_reward_never_clears_pending_or_replays(){
    let mut w=World::new(7);w.state["list"][0]["hp"]=json!(0);w.state["list"][0]["status"]=json!(2);
    let run=execute(fixture(options(),7,None,NOW).await,w,Fault::NoReward).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);
}
#[tokio::test]
async fn bossrealm_gross_wallet_dip_and_refund_cannot_hide_spending(){
    for fault in [Fault::GoldDip,Fault::Refund]{let run=execute(fixture(options(),7,None,NOW).await,World::new(7),fault).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);}
}
#[tokio::test]
async fn bossrealm_explicit_rejection_needs_independent_unchanged_snapshot_and_stops_once(){
    let run=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::Rejected).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Failed);assert_eq!(run.trace.writes.len(),1);
    let records=rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records[0]["state"],"complete");assert_eq!(records[0]["known"]["facts"]["rejected"],true);
}
#[tokio::test]
async fn bossrealm_second_unknown_retains_first_confirmed_prefix_with_distinct_attempt(){
    let run=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::SecondMissingAck).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending);assert_eq!(batch.results[0].done,1);
    let records=rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records.len(),2);assert_eq!(records[0]["state"],"complete");assert_ne!(records[1]["state"],"complete");
}
#[tokio::test]
async fn bossrealm_original_cancel_before_reserve_has_no_attempt_and_handed_cancel_is_not_sent(){
    for point in ["before-journal-create","after-handed","wire-sql"]{crate::transport::bossrealm_native::set_test_hook(point,Box::new(|cancel|cancel.cancel()));
        let run=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());
        let records=rows(&run.source.join("diamond_spending.sqlite3"));if point=="before-journal-create"{assert!(records.is_empty());}else{assert_eq!(records.len(),1);assert_eq!(records[0]["state"],"not_sent");}}
}
#[tokio::test]
async fn bossrealm_each_native_commit_recovers_same_owner_not_sent_unknown_or_confirmed_prefix(){
    for phase in ["reserved","handed","wire_entered","ack","complete"]{crate::transport::bossrealm_native::set_test_hook("before-journal-create",Box::new(move|cancel|crate::transport::bossrealm_native::set_commit_fixture(phase,Box::new(move||cancel.cancel()))));
        let run=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::None).await;let result=&run.batch.unwrap().results[0];let records=rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records.len(),1);
        if phase=="complete"{assert_eq!(result.done,1);assert_eq!(records[0]["state"],"complete");}else{assert_eq!(result.done,0);if phase!="ack"{assert!(run.trace.writes.is_empty());assert_eq!(records[0]["state"],"not_sent");}else{assert_eq!(result.kind,Kind::Pending);}}
    }
}
#[tokio::test]
async fn bossrealm_unknown_blocks_same_role_alias_new_day_update_and_source_switch(){
    let run=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::MissingAck).await;let path=run.source.join("diamond_spending.sqlite3");let old=rows(&path);
    let alias=crate::spending::identity("another-alias","gjx",7,"ns_300").unwrap();assert!(crate::economic::Journal::for_role(&path,&alias,7,"ns_300").unwrap().bossrealm_pending().unwrap());
    assert!(run.settings.guildboss_replacement_guard().is_err());let other=run.root.path().join("new-source");fs::create_dir(&other).unwrap();fs::write(other.join("task_params.json"),b"{}").unwrap();
    assert!(run.settings.import_folder(run.settings.snapshot().unwrap().revision.as_deref(),&other).is_err());
    let retry=execute(fixture(options(),7,Some(run.source.clone()),NOW+86400).await,World::new(7),Fault::None).await;assert_eq!(retry.batch.unwrap().results[0].kind,Kind::Pending);assert!(retry.trace.writes.is_empty());assert_eq!(rows(&path),old);
}
#[tokio::test]
async fn bossrealm_other_role_same_native_database_is_independent_of_unknown(){
    let unknown=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::MissingAck).await;
    let other=execute(fixture(options(),9,Some(unknown.source.clone()),NOW).await,World::new(9),Fault::None).await;assert_eq!(other.batch.unwrap().results[0].done,2);assert_eq!(other.trace.writes.len(),2);
}
#[tokio::test]
async fn bossrealm_partial_malformed_and_late_pre_mutation_reads_never_create_attempt(){
    for fault in [Fault::PartialRead,Fault::MalformedRead,Fault::ReadLate]{let run=execute(fixture(options(),7,None,NOW).await,World::new(7),fault).await;
        assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(rows(&run.source.join("diamond_spending.sqlite3")).is_empty());}
}
#[tokio::test]
async fn bossrealm_primary_no_reply_uses_original_backup_but_partial_and_bad_never_fallback(){
    for fault in [Fault::PrimarySilent,Fault::PrimaryPartial,Fault::PrimaryMalformed]{let run=execute(fixture(options(),7,None,NOW).await,World::new(7),fault).await;
        if fault==Fault::PrimarySilent{assert_eq!(run.batch.unwrap().results[0].done,2);assert!(run.trace.commands.contains(&11000));}
        else{assert_eq!(run.batch.unwrap().results[0].done,0);assert!(!run.trace.commands.contains(&11000));assert!(run.trace.writes.is_empty());}}
}
#[tokio::test]
async fn bossrealm_dirty_schema_and_native_record_tampering_cannot_become_clear(){
    for sql in ["CREATE TABLE bossrealm_attempts_v1(id TEXT)","CREATE TABLE bossrealm_attempts_v1 (id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,record_json TEXT NOT NULL);CREATE INDEX foreign_extra ON bossrealm_attempts_v1(identity)"]{
        let f=fixture(options(),7,None,NOW).await;Connection::open(f.source.join("diamond_spending.sqlite3")).unwrap().execute_batch(sql).unwrap();let run=execute(f,World::new(7),Fault::None).await;
        assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());}
}
#[tokio::test]
async fn bossrealm_generic_actor_cannot_send_native_mutations_purchase_or_push_protocol(){
    let(session,mut actor,mut peer,_,_)=crate::transport::close_diagnostic_tests::seeded_actor274(7,NOW).await;actor.heartbeat_interval=Duration::from_secs(600);
    for(command,value)in[(31001,json!({"id":1})),(31004,json!({"id":1})),(31002,json!({})),(31005,json!({}))]{
        let body=if matches!(command,31001|31004){Codec::bundled().unwrap().encode(command,&value).unwrap()}else{vec![]};assert_eq!(actor.send(command,&body).await.unwrap_err().cause,Cause::ScopeChanged);}
    let mut byte=[0;1];assert!(tokio::time::timeout(Duration::from_millis(20),peer.read(&mut byte)).await.is_err());drop(session);
}
#[tokio::test]
async fn bossrealm_original_saved_team_requires_owned_nonzero_unique_species_without_auto_save(){
    for mode in 0..3{let mut world=World::new(7);match mode{0=>world.formation["pos_info"]=json!([]),1=>world.heroes[0]["power"]=json!(0),_=>world.heroes[1]["bid"]=world.heroes[0]["bid"].clone()};
        let run=execute(fixture(options(),7,None,NOW).await,world,Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(!run.trace.commands.contains(&11212));}
}
#[tokio::test]
async fn bossrealm_native_twenty_second_idle_stops_without_skip_exit_or_second_challenge(){
    let run=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::Idle).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);
    assert!(!run.trace.commands.iter().any(|c|matches!(*c,20062|20009|31002)));
}
#[tokio::test]
async fn bossrealm_selected_batch_keeps_same_role_native_results_and_pending_without_resource_prefetch(){
    for fault in [Fault::None,Fault::MissingAck]{
        let _entry=crate::tasks::recruit_entry180_fixture::BossrealmEntry::enter();
        let Fixture{root:_root,source,accounts,settings:_,authority,actor,peer,native_started}=fixture(options(),7,None,NOW).await;
        let store=AccountStore::new(accounts);let saved=store.snapshot().unwrap();let selection=store.select_batch(saved.revision.as_deref(),&[saved.accounts[0].id.clone()]).unwrap();
        let(service,admission,http)=authority.recruit180_into_service();http.repeat_first_pending_for_fixture(1);
        let controller=crate::batch::Controller::connected_recruit180_fixture(service);
        let id=controller.start(crate::batch::Request{accounts:selection,mode:crate::batch::Mode::Tasks,concurrency:1,keys:vec!["bossrealm".into()],admission}).unwrap();
        let mut peer=peer.unwrap();let mut world=World::new(7);
        let monitor=async{tokio::time::timeout(Duration::from_secs(185),async{loop{if !controller.snapshot().await.active{break;}tokio::time::sleep(Duration::from_millis(20)).await;}}).await.unwrap();controller.disconnect_all(&id).await.unwrap();};
        let((),(),trace)=tokio::join!(Box::pin(monitor),actor.unwrap().run(),Box::pin(peer_loop(&mut peer,&mut world,fault,native_started,&source)));
        let state=controller.snapshot().await;assert_eq!(state.rows.len(),1);let row=&state.rows[0];assert_eq!(row.role.rid,7);assert_eq!(row.resources_queried,0);assert_eq!(row.results[0].task,"bossrealm");
        assert_eq!(row.status,if fault==Fault::None{crate::batch::Status::Completed}else{crate::batch::Status::Pending});
        assert_eq!(trace.writes.len(),if fault==Fault::None{2}else{1});assert_eq!(row.results[0].done,if fault==Fault::None{2}else{0});assert_eq!(http.completed().0,0);
    }
}
#[tokio::test]
async fn bossrealm_terminal_replay_rejects_changed_count_damage_raw_and_unknown_marker(){
    for field in ["snapshot","raw","damage","state"]{
        let result=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::None).await;let path=result.source.join("diamond_spending.sqlite3");
        let db=Connection::open(&path).unwrap();let(id,raw):(String,String)=db.query_row("SELECT id,record_json FROM bossrealm_attempts_v1 ORDER BY rowid LIMIT 1",[],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();let mut value:Value=serde_json::from_str(&raw).unwrap();
        match field{"snapshot"=>value["before"]["snapshot"]["state"]["num"]=json!(1),"raw"=>value["known"]["history"][0]["body"]=json!([0]),"damage"=>value["known"]["facts"]["damage"]=json!(999),_=>value["state"]=json!("not_sent")};
        let changed=serde_json::to_string(&value).unwrap();db.execute("UPDATE bossrealm_attempts_v1 SET record_json=? WHERE id=?",rusqlite::params![changed,id]).unwrap();drop(db);
        assert!(crate::economic::guildboss::replacement_guard(&path).is_err());let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
        assert!(crate::economic::Journal::for_role(&path,&identity,7,"ns_300").unwrap().bossrealm_pending().is_err());
    }
}
fn copy_box_table(from:&Path,to:&Path){
    let source=Connection::open_with_flags(from,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let sql:String=source.query_row("SELECT sql FROM sqlite_master WHERE name='guildbox_attempts_v1'",[],|row|row.get(0)).unwrap();
    let mut query=source.prepare("SELECT id,identity,role_key,record_json FROM guildbox_attempts_v1 ORDER BY rowid").unwrap();let rows=query.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    let target=Connection::open(to).unwrap();target.execute_batch(&sql).unwrap();for row in rows{target.execute("INSERT INTO guildbox_attempts_v1 VALUES (?,?,?,?)",rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}
}
#[tokio::test]
async fn bossrealm_late_cost_zero_box_pending_at_handed_blocks_wire_under_same_role_alias(){
    let(_box_root,box_source)=super::guildbox_native_tests::guildbox_real_pending_for_gift_boundary(7,true).await;
    let f=fixture(options(),7,None,NOW).await;let target=f.source.join("diamond_spending.sqlite3");let from=box_source.join("diamond_spending.sqlite3");
    crate::transport::bossrealm_native::set_test_hook("after-handed",Box::new(move|_|copy_box_table(&from,&target)));
    let result=execute(f,World::new(7),Fault::None).await;assert_eq!(result.batch.unwrap().results[0].done,0);assert!(result.trace.writes.is_empty());
    let records=rows(&result.source.join("diamond_spending.sqlite3"));assert_eq!(records.len(),1);assert_eq!(records[0]["state"],"not_sent");assert!(result.settings.guildboss_replacement_guard().is_err());
}
#[tokio::test]
async fn bossrealm_clear_single_database_replacement_guard_keeps_real_writer_exclusion(){
    let result=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::None).await;let path=result.source.join("diamond_spending.sqlite3");let bytes=fs::read(&path).unwrap();
    let guard=result.settings.guildboss_replacement_guard().unwrap();guard.recheck().unwrap();let db=Connection::open(&path).unwrap();db.busy_timeout(Duration::ZERO).unwrap();assert!(db.execute_batch("BEGIN IMMEDIATE").is_err());drop(db);guard.recheck().unwrap();drop(guard);assert_eq!(fs::read(path).unwrap(),bytes);
}
#[tokio::test]
async fn bossrealm_equal_source_account_or_journal_replacement_before_wire_never_adopts_new_file_id(){
    for kind in ["settings","accounts","source","database"]{
        let f=fixture(options(),7,None,NOW).await;let target=match kind{"settings"=>f.root.path().join("settings.protected"),"accounts"=>f.accounts.clone(),"source"=>f.source.join("task_params.json"),_=>f.source.join("diamond_spending.sqlite3")};
        crate::transport::bossrealm_native::set_test_hook("after-handed",Box::new(move|_|equal_replace(&target)));
        let result=execute(f,World::new(7),Fault::None).await;assert_eq!(result.batch.unwrap().results[0].done,0);assert!(result.trace.writes.is_empty(),"{kind}");
    }
}

#[path="bossrealm_daily_tests.rs"]
mod daily;


#[tokio::test]async fn bossrealm_review_valid_primary_and_each_control_use_original_native_roster_and_durable_attempt(){let result=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::None).await;assert_eq!(result.batch.unwrap().results[0].done,2);assert!(result.trace.commands.contains(&11025));assert!(!result.trace.commands.contains(&11000));for record in rows(&result.source.join("diamond_spending.sqlite3")){assert_eq!(record["before"]["schema"],2);let packets=record["before"]["native"].as_array().unwrap();let primary=packets.iter().find(|packet|packet["command"]==11025).unwrap();assert!(primary["data"]["partners"][0]["power"].as_u64().unwrap()>0);assert!(record["controls"].as_array().unwrap().iter().all(|proof|proof["written"]==true));}}
#[tokio::test]async fn bossrealm_review_control_sql_and_final_socket_cancel_leave_main_ack_unknown(){for point in ["control-wire-sql","control-socket-entering"]{crate::transport::bossrealm_native::set_test_hook(point,Box::new(|cancel|cancel.cancel()));let result=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::None).await;let batch=result.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending);assert_eq!(batch.results[0].done,0);assert_eq!(result.trace.writes.len(),1);assert!(result.trace.controls.is_empty());let record=rows(&result.source.join("diamond_spending.sqlite3"))[0].clone();assert_eq!(record["state"],"ack");if point=="control-socket-entering"{assert_eq!(record["controls"][0]["written"],false);}}}
#[tokio::test]async fn bossrealm_review_each_control_commit_keeps_original_pending_without_resend(){for phase in ["control_wire","control_written"]{crate::transport::bossrealm_native::set_test_hook("before-journal-create",Box::new(move|cancel|crate::transport::bossrealm_native::set_commit_fixture(phase,Box::new(move||cancel.cancel()))));let result=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::None).await;let batch=result.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending);assert_eq!(batch.results[0].done,0);assert_eq!(result.trace.writes.len(),1);assert_eq!(result.trace.controls.len(),usize::from(phase=="control_written"));let record=rows(&result.source.join("diamond_spending.sqlite3"))[0].clone();assert_eq!(record["state"],"ack");assert_eq!(record["controls"][0]["written"],phase=="control_written");}}
#[tokio::test]async fn bossrealm_review_same_role_late_box_pending_blocks_each_control_sql_boundary(){let(_box_root,box_source)=super::guildbox_native_tests::guildbox_real_pending_for_gift_boundary(7,true).await;let f=fixture(options(),7,None,NOW).await;let target=f.source.join("diamond_spending.sqlite3");let from=box_source.join("diamond_spending.sqlite3");crate::transport::bossrealm_native::set_test_hook("control-wire-sql",Box::new(move|_|copy_box_table(&from,&target)));let result=execute(f,World::new(7),Fault::None).await;assert_eq!(result.batch.unwrap().results[0].kind,Kind::Pending);assert_eq!(result.trace.writes.len(),1);assert!(result.trace.controls.is_empty());assert_eq!(rows(&result.source.join("diamond_spending.sqlite3"))[0]["state"],"ack");assert!(result.settings.guildboss_replacement_guard().is_err());}
#[tokio::test]async fn bossrealm_review_foreign_initial_team_never_receives_owned_ready_control(){let result=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::ForeignBattleTeam).await;assert_eq!(result.batch.unwrap().results[0].kind,Kind::Pending);assert_eq!(result.trace.writes.len(),1);assert!(result.trace.controls.is_empty());let record=rows(&result.source.join("diamond_spending.sqlite3"))[0].clone();assert_eq!(record["state"],"ack");assert!(record.get("controls").is_none());}
#[tokio::test]async fn bossrealm_review_legacy_schema1_complete_native_chain_remains_readable_and_unmodified(){let result=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::None).await;assert_eq!(result.batch.unwrap().results[0].done,2);let path=result.source.join("diamond_spending.sqlite3");let db=Connection::open(&path).unwrap();let mut query=db.prepare("SELECT id,record_json FROM bossrealm_attempts_v1 ORDER BY rowid").unwrap();let original=query.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();drop(query);for(id,raw)in original{let legacy=crate::economic::bossrealm::legacy_schema1_fixture(&raw,&db).unwrap();db.execute("UPDATE bossrealm_attempts_v1 SET record_json=? WHERE id=?",rusqlite::params![legacy,id]).unwrap();}drop(db);let bytes=fs::read(&path).unwrap();let identity=crate::spending::identity("recruit71",Channel::Gjx.id(),7,"ns_300").unwrap();assert!(!crate::economic::Journal::for_role(&path,&identity,7,"ns_300").unwrap().bossrealm_pending().unwrap());assert!(rows(&path).iter().all(|row|row["before"]["schema"]==1&&row.get("controls").is_none()));assert_eq!(fs::read(path).unwrap(),bytes);}
#[tokio::test]async fn bossrealm_review_legacy_schema1_unknown_keeps_role_alias_and_replacement_fence(){let result=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::MissingAck).await;assert_eq!(result.batch.unwrap().results[0].kind,Kind::Pending);let path=result.source.join("diamond_spending.sqlite3");let db=Connection::open(&path).unwrap();let raw:String=db.query_row("SELECT record_json FROM bossrealm_attempts_v1",[],|row|row.get(0)).unwrap();let legacy=crate::economic::bossrealm::legacy_schema1_fixture(&raw,&db).unwrap();db.execute("UPDATE bossrealm_attempts_v1 SET record_json=?",[&legacy]).unwrap();drop(db);let alias=crate::spending::identity("legacy-bossrealm-alias","other",7,"ns_300").unwrap();assert!(crate::economic::Journal::for_role(&path,&alias,7,"ns_300").unwrap().bossrealm_pending().unwrap());assert!(result.settings.guildboss_replacement_guard().is_err());let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();assert_eq!(db.query_row::<String,_,_>("SELECT record_json FROM bossrealm_attempts_v1",[],|row|row.get(0)).unwrap(),legacy);}


fn review_initialization(world:&World,command:u16)->Vec<u8>{let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv[&command.to_string()].iter().find(|field|field.name=="objects").unwrap().fields;let objects=world.formation["pos_info"].as_array().unwrap().iter().map(|slot|{let mut row=defaults(fields);row["group"]=json!(1);row["owner_id"]=json!(world.rid);row["owner_srv_id"]=json!("ns_300");row["object_id"]=slot["id"].clone();row}).collect::<Vec<_>>();frame(command,json!({"combat_type":111,"current_wave":world.wave,"total_wave":2,"objects":objects}))}
#[tokio::test]async fn bossrealm_review_signed_fight_type_prompt_uses_same_durable_owner_before_readiness(){let result=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::Handshake).await;assert_eq!(result.batch.unwrap().results[0].done,2);assert_eq!(result.trace.controls,vec![10958,20028,20019,20005,10958,20028,20019,20005]);for record in rows(&result.source.join("diamond_spending.sqlite3")){assert_eq!(record["state"],"complete");let control=&record["controls"][0];assert_eq!(control["trigger"]["command"],10957);assert_eq!(control["control"]["command"],10958);assert_eq!(control["written"],true);}}
#[tokio::test]async fn bossrealm_review_subsequent_wave_keeps_one_challenge_one_count_and_each_ready_control(){let mut value=options();value["max_fights"]=json!(1);let result=execute(fixture(value,7,None,NOW).await,World::new(7),Fault::TwoWaves).await;assert_eq!(result.batch.unwrap().results[0].done,1);assert_eq!(result.trace.writes.len(),1);assert_eq!(result.trace.controls,vec![20028,20019,20005,20001,20019,20005]);let record=rows(&result.source.join("diamond_spending.sqlite3"))[0].clone();assert_eq!(record["state"],"complete");assert_eq!(record["known"]["facts"]["fights"],1);assert_eq!(record["controls"].as_array().unwrap().len(),6);}
#[tokio::test]
async fn bossrealm_battle_wait_accepts_fragmented_progress_after_durable_control() {
    use std::{io::Write, os::windows::io::AsSocket};

    let mut value=options();value["max_fights"]=json!(1);
    let f=fixture(value,7,None,NOW).await;
    let mut native=std::net::TcpStream::from(f.peer.as_ref().unwrap().as_socket().try_clone_to_owned().unwrap());
    crate::transport::bossrealm_native::set_test_hook("after-battle-progress-write",Box::new(move|_|{
        let next=frame(20002,json!({"combat_type":111,"action_count":2}));
        native.write_all(&next[..3]).unwrap();
    }));
    let run=execute(f,World::new(7),Fault::FragmentedProgress).await;
    let result=&run.batch.as_ref().unwrap().results[0];
    assert_eq!(run.trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),[31001]);
    assert_eq!(run.trace.controls,[20028,20019,20005,20019,20005]);
    assert_eq!(result.kind,Kind::Completed);
    assert_eq!(result.done,1);
    let records=rows(&run.source.join("diamond_spending.sqlite3"));
    assert_eq!(records.len(),1);
    assert_eq!(records[0]["state"],"complete");
    let controls=records[0]["controls"].as_array().unwrap();
    assert_eq!(controls.len(),run.trace.controls.len());
    assert!(controls.iter().all(|proof|proof["written"]==true));
}
#[tokio::test]async fn bossrealm_review_control_history_retains_original_frame_bound_beyond_one_queue_window(){let mut value=options();value["max_fights"]=json!(1);let result=execute(fixture(value,7,None,NOW).await,World::new(7),Fault::ManyActions).await;assert_eq!(result.batch.unwrap().results[0].done,1);assert_eq!(result.trace.writes.len(),1);assert!(result.trace.controls.len()>256);let record=rows(&result.source.join("diamond_spending.sqlite3"))[0].clone();assert_eq!(record["state"],"complete");assert_eq!(record["controls"].as_array().unwrap().len(),result.trace.controls.len());assert!(record["controls"].as_array().unwrap().iter().all(|proof|proof["written"]==true));}

#[path="bossrealm_timing_native_tests.rs"]mod timing_review;

/// Actual saved service + native peer donor, with its original role alias.
#[inline(never)]
pub(super) fn bossrealm_pending_for_bossrealm(rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=(tempfile::TempDir,PathBuf)>>>{Box::pin(bossrealm_pending_for_bossrealm_inner(rid))}
async fn bossrealm_pending_for_bossrealm_inner(rid:u32)->(tempfile::TempDir,PathBuf){
    let f=current_combination::alias_fixture(options(),rid,NOW).await;
    let _entry=crate::tasks::recruit_entry180_fixture::BossrealmEntry::enter();
    let Fixture{root,source,accounts:_,settings:_,authority,actor,peer,native_started}=f;
    let(service,execution,http)=authority.arena315_into_service().await;
    let account="boss-current-alias";
    // alias_fixture already holds this exact saved account's original guard
    // and account lease; reacquiring that lease would reject before any I/O.
    let mut peer=peer.unwrap();let mut world=World::new(rid);
    let caller=async{let batch=service.run_admitted_tasks(vec!["bossrealm".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;batch};
    let(batch,(),trace)=tokio::join!(Box::pin(caller),actor.unwrap().run(),Box::pin(peer_loop(&mut peer,&mut world,Fault::MissingAck,native_started,&source)));
    assert_eq!(batch.as_ref().unwrap().results[0].kind,Kind::Pending);assert_eq!(trace.writes.len(),1);assert_eq!(http.completed().0,0);
    let identity=crate::spending::identity(account,Channel::Gjx.id(),rid,"ns_300").unwrap();let path=source.join("diamond_spending.sqlite3");
    assert!(crate::economic::Journal::for_role(&path,&identity,rid,"ns_300").unwrap().bossrealm_pending().unwrap());
    (root,path)
}

pub(super) fn copy_bossrealm_combination_table(from:&Path,to:&Path,table:&str){combination::copy_native_table(from,to,table)}
#[path="bossrealm_combination_native_tests.rs"]mod combination;

#[path="bossrealm_post_lock_fixture.rs"]pub(crate) mod post_lock_fixture;

#[path="bossrealm_endless2_current_tests.rs"]pub(crate) mod current_combination;

#[path="bossrealm_quiet_receive_r5_tests.rs"]
mod quiet_receive_r5;

#[path="helper_boss_boundary_tests.rs"]
pub(crate) mod helper_boundary;

pub(crate) fn blackshop_reverse(from:&Path,rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=()>+'_>>{Box::pin(async move{
    let fixture=fixture(options(),rid,None,NOW).await;fs::copy(from,fixture.source.join("diamond_spending.sqlite3")).unwrap();
    let run=execute(fixture,World::new(rid),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,if rid==9{2}else{0});assert_eq!(run.trace.writes.len(),if rid==9{2}else{0});
})}

pub(crate) fn blackshop_reverse_late<'a>(from:&'a Path,baseline:&'a Path,rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=()>+'a>>{Box::pin(async move{
    let input=Connection::open_with_flags(from,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let sql:String=input.query_row("SELECT sql FROM sqlite_master WHERE name='blackshop_attempts_v1'",[],|row|row.get(0)).unwrap();let mut statement=input.prepare("SELECT id,identity,role_key,record_json FROM blackshop_attempts_v1 ORDER BY rowid").unwrap();let original=statement.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();drop(statement);drop(input);
    let fixture=fixture(options(),rid,None,NOW).await;let target=fixture.source.join("diamond_spending.sqlite3");fs::copy(baseline,&target).unwrap();let hit=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));let point=hit.clone();let resumed=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));let after=resumed.clone();let(done,wait)=std::sync::mpsc::channel();
    crate::transport::bossrealm_native::set_reverse_test_hook("blackshop-after-lock",Box::new(move|path|{assert!(path.exists());after.store(true,std::sync::atomic::Ordering::SeqCst);}));
    crate::transport::bossrealm_native::set_test_hook("before-socket-enter",Box::new(move|_|{
        let db=Connection::open(&target).unwrap();assert!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM bossrealm_attempts_v1 WHERE record_json LIKE '%wire_entered%'",[],|row|row.get(0)).unwrap()>0);db.execute_batch("BEGIN EXCLUSIVE").unwrap();point.store(true,std::sync::atomic::Ordering::SeqCst);
        std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));let existing:String=db.query_row("SELECT sql FROM sqlite_master WHERE name='blackshop_attempts_v1'",[],|row|row.get(0)).unwrap();assert_eq!(existing,sql);for row in original{db.execute("INSERT INTO blackshop_attempts_v1 VALUES (?,?,?,?)",rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}db.execute_batch("COMMIT").unwrap();done.send(()).unwrap();});
    }));
    let run=execute(fixture,World::new(rid),Fault::None).await;wait.recv_timeout(Duration::from_secs(5)).expect("actual native producer/socket SQL window was not reached");assert!(hit.load(std::sync::atomic::Ordering::SeqCst));assert!(resumed.load(std::sync::atomic::Ordering::SeqCst));assert_eq!(run.batch.as_ref().unwrap().results[0].done,if rid==9{2}else{0});assert_eq!(run.trace.writes.len(),if rid==9{2}else{0});
})}
#[path="guildsecret_boss_reverse_tests.rs"]mod guildsecret_reverse;
#[path="bossrealm_prior_accounted_tests.rs"]mod prior_accounted;
#[path="bossrealm_push_flow_tests.rs"]mod push_flow;

#[tokio::test]
async fn bossrealm_current_slow_snapshot_uses_real_native_refreshes_and_keeps_canonical_complete(){
    let mut value=options();value["max_fights"]=json!(1);value["claim"]=json!(false);
    let run=execute(fixture(value,7,None,NOW).await,World::new(7),Fault::SlowSnapshot).await;
    let summary=&run.batch.as_ref().unwrap().results[0];assert_eq!(summary.kind,Kind::Completed,"{}",summary.detail);assert_eq!(summary.done,1);
    assert_eq!(run.trace.writes.len(),1);let records=rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records.len(),1);assert_eq!(records[0]["state"],"complete");
    let codec=Codec::bundled().unwrap();let record=&records[0];let role=crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:120};
    for (native,reads) in [(&record["before"]["native"],&record["before"]["reads"]),(&record["known"]["after"],&record["known"]["reads"]) ]{
        let packets:Vec<Packet>=native.as_array().unwrap().iter().map(|fact|{let command=fact["command"].as_u64().unwrap()as u16;let body:Vec<u8>=serde_json::from_value(fact["body"].clone()).unwrap();let data=codec.decode(command,&body).unwrap();Packet{sequence:fact["sequence"].as_u64().unwrap(),command,body:body.into(),data:Some(data.data),tail:data.tail.into()}}).collect();
        let reads:Vec<crate::bossrealm::Read>=serde_json::from_value(reads.clone()).unwrap();
        assert_eq!(reads.iter().filter(|r|r.command==1199).count(),6);let(snapshot,time)=crate::bossrealm::native_snapshot(codec,&role,&packets,&reads).unwrap();assert_eq!(snapshot.time,time);
        let previous=reads.iter().rev().filter(|r|r.command==1199).nth(1).unwrap();let sampled=packets.iter().find(|p|p.command==1199&&p.sequence>previous.floor&&p.sequence<=previous.through).unwrap().data.as_ref().unwrap()["time"].as_u64().unwrap()as u32;
        let mut stale=reads.clone();let last=stale.last_mut().unwrap();let(index,_)=crate::bossrealm::outbound(codec,1199,&last.wire,&last.body).unwrap().unwrap();
        let signature=codec.encode(1197,&crate::transport::signing_fields(1199,index,sampled+9)).unwrap();let mut wire=codec::frame(1197,&signature).unwrap();wire.extend(codec::frame(1199,&last.body).unwrap());last.wire=wire;
        assert!(crate::bossrealm::native_snapshot(codec,&role,&packets,&stale).is_err());
    }
}
#[tokio::test]
async fn bossrealm_current_source_change_during_real_slow_snapshot_still_never_reserves_or_writes(){
    let mut value=options();value["max_fights"]=json!(1);value["claim"]=json!(false);
    let run=execute(fixture(value,7,None,NOW).await,World::new(7),Fault::SlowSnapshotSource).await;
    assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(rows(&run.source.join("diamond_spending.sqlite3")).is_empty());
}
