//! Real saved Store/Account/Actor/TCP/SQLite definitions, UNCOMPILED/UNRUN.
use super::*;
use crate::free_rewards::Kind;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]enum EndlessFault{None,MissingAck,AckOnly,DuplicateAck,ForeignRole,DebitRefund,RewardMissing,WrongCombat,BuffReject,ReadMalformed,ReadDuplicate,NoBuff,Rejected,Partial,NoProgress,ReadWait,ResumeCurrent,ResumeDirect,ResumeDirectReward,ResumeDirectMissingReward,FullDirect0,FullDirect1,FullDirect2,FullDirectReward,FullDirectMissingReward,FullDirect20002,FullPrepareMissingAck,Long25,ReplayControls,ResumePrepareUnknown,AllBagsReward,BagMetadataDrift,BagDecreaseRefund,BagUnknownStorage,BagCreditMissing,ResumeControlUnknown,SlowSnapshot,SlowSnapshotSource}
struct EndlessWorld{rid:u32,now:u32,selection:u32,mode:crate::endless2::Mode,finish:u32,active:bool,round:u32,formation:u32,team:Vec<Value>,assets:Value,picks:u32,ready:u32,read_seen:Option<Arc<tokio::sync::Notify>>,late_release:Option<Arc<tokio::sync::Notify>>,bags:std::collections::BTreeMap<u16,Vec<Value>>,slow_source:Option<PathBuf>}
impl EndlessWorld{fn new(rid:u32,mode:crate::endless2::Mode)->Self{let mut assets=ArenaWorld235::new(1).wallet;assets["lev"]=json!(80);assets["gold"]=json!(10000);assets["red_gold"]=json!(40);Self{rid,now:NOW,selection:4,mode,finish:0,active:mode==crate::endless2::Mode::Resume,round:490,formation:1,team:vec![json!({"pos":1,"id":101})],assets,picks:0,ready:0,read_seen:None,late_release:None,bags:std::collections::BTreeMap::new(),slow_source:None}}
 fn role(&self,foreign:bool)->Value{json!({"rid":if foreign{self.rid+1}else{self.rid},"srv_id":"ns_300","name":"Fixture","lev":self.assets["lev"],"gid":3,"gsrv_id":"ns_300","vip_lev":0})}
 fn state(&self)->Value{json!({"type":5,"select_type":self.selection,"next_type":1,"next_time":self.now+50000,"max_round":500,"current_round":self.round,"day_pass_round":u32::from(self.picks>=2),"new_max_round":500,"new_current_round":self.round,"new_day_pass_round":u32::from(self.picks>=2)})}
 fn buff(&self,select:bool)->Value{json!({"is_select":u8::from(select),"list":[{"group_id":3,"buff_id":301+self.picks}],"round":self.round+self.picks})}
}

// Preserve the exact original nested partner schema, including its zero/array
// defaults. The shared frame helper's decode==input assertion stays unchanged.
fn endless_cu_fallback_roster(ids:&[u32])->Value{
    let codec=Codec::bundled().unwrap();
    let fields=&codec.schema.recv["11025"].iter().find(|field|field.name=="partners").unwrap().fields;
    json!({"partners":ids.iter().enumerate().map(|(i,bid)|{
        let mut row=defaults(fields);row["partner_id"]=json!(1000+i);row["bid"]=json!(bid);row["power"]=json!(100+i);row
    }).collect::<Vec<_>>()})
}

#[derive(Default)]struct EndlessTrace{commands:Vec<u16>,writes:Vec<(u16,Value)>}
async fn endless2_peer(peer:&mut TcpStream,world:&mut EndlessWorld,fault:EndlessFault,started:Instant)->EndlessTrace{
    endless2_peer_until(peer,world,fault,started,false).await
}
async fn endless2_peer_until(peer:&mut TcpStream,world:&mut EndlessWorld,fault:EndlessFault,started:Instant,handoff_daily:bool)->EndlessTrace{let mut trace=EndlessTrace::default();let mut post_role=false;let mut signed_in=false;loop{let mut header=[0;4];if tokio::time::timeout(Duration::from_secs(95),peer.read_exact(&mut header)).await.expect("original90s watchdog").is_err(){break;}let size=u32::from_be_bytes(header)as usize;assert!((2..16*1024*1024).contains(&size));let mut bytes=vec![0;size];if peer.read_exact(&mut bytes).await.is_err(){break;}let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197{continue;}let value=decoded(&Request111{command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)});trace.commands.push(command);let mutated=!trace.writes.is_empty();
 let mut reply=match command{1199=>frame(1199,json!({"time":world.now+started.elapsed().as_secs()as u32})),10300=>{let mut out=frame(10301,world.role(mutated&&fault==EndlessFault::ForeignRole));out.extend(frame(10302,world.assets.clone()));out},10400=>frame(10400,json!({"quest_list":[{"id":90018,"finish":world.finish,"accept_time":0,"progress":[]}]})),20060=>{assert_eq!(value,json!({"combat_type":11}));let mut out=frame(20060,json!({"combat_type":11,"type":u8::from(world.active)}));if world.mode==crate::endless2::Mode::Resume&&world.active&&world.ready==0{match fault{EndlessFault::ResumeCurrent|EndlessFault::ResumeControlUnknown=>out.extend(frame(20002,json!({"combat_type":11}))),EndlessFault::ResumeDirect|EndlessFault::ResumeDirectReward|EndlessFault::ResumeDirectMissingReward=>{world.active=false;world.round+=1;
 let rewards=if fault==EndlessFault::ResumeDirect{vec![]}else{if fault==EndlessFault::ResumeDirectReward{world.assets["coin"]=json!(world.assets["coin"].as_u64().unwrap()+100);}vec![json!({"bid":1,"is_bind":0,"num":100,"id":0})]};
 out.extend(frame(20006,json!({"combat_type":11,"result":2,"item_rewards":rewards})));},_=>out.extend(frame(20027,json!({"combat_type":11,"current_wave":1,"total_wave":2})))}}out},
 23900=>{if fault==EndlessFault::ReadWait{world.read_seen.as_ref().unwrap().notify_one();world.late_release.as_ref().unwrap().notified().await;}frame(23900,world.state())},11211=>{assert_eq!(value,json!({"type":37}));frame(11211,json!({"type":37,"formation_type":world.formation,"hallows_id":0,"pos_info":world.team}))},11025=>{let rules:Value=serde_json::from_str(include_str!("../../../../data/endless2-native-rules.json")).unwrap();let ids=rules["partnerCamps"].as_object().unwrap().iter().filter(|(_,camp)|camp.as_u64()==Some(4)).take(3).map(|(id,_)|id.parse::<u32>().unwrap()).collect::<Vec<_>>();frame(11025,endless_cu_fallback_roster(&ids))},
 10500..=10503=>{if !mutated&&command==10502&&matches!(fault,EndlessFault::SlowSnapshot|EndlessFault::SlowSnapshotSource){tokio::time::sleep(Duration::from_millis(3400)).await;if fault==EndlessFault::SlowSnapshotSource{let path=world.slow_source.as_ref().unwrap().join("task_params.json");let raw=fs::read(&path).unwrap();fs::rename(&path,path.with_extension("original-endless-source")).unwrap();fs::write(&path,raw).unwrap();}}frame(command,json!({"volume":100,"open_times":0,"item_list":world.bags.get(&command).cloned().unwrap_or_default()}))},
 23901=>{trace.writes.push((command,value.clone()));assert_eq!(value["type"],4);assert_eq!(value["pos_info"].as_array().unwrap().len(),world.team.len().max(3usize.min(usize::from(world.team.is_empty())*3)));
   let rejected=fault==EndlessFault::Rejected;world.active=!rejected;if fault==EndlessFault::MissingAck{continue;}let mut out=frame(23901,json!({"code":u8::from(!rejected),"msg":""}));if fault==EndlessFault::DuplicateAck{out.extend(out.clone());}if fault==EndlessFault::DebitRefund{let gold=world.assets["gold"].as_u64().unwrap();out.extend(frame(10305,json!({"assets":[{"label":3,"val":gold-1}]})));out.extend(frame(10305,json!({"assets":[{"label":3,"val":gold}]})));}if !rejected&&world.mode==crate::endless2::Mode::Full&&fault!=EndlessFault::AckOnly{
 if matches!(fault,EndlessFault::FullDirect0|EndlessFault::FullDirect1|EndlessFault::FullDirect2|EndlessFault::FullDirectReward|EndlessFault::FullDirectMissingReward){
  world.active=false;world.round+=1;world.finish=1;
  let rewards=if matches!(fault,EndlessFault::FullDirectReward|EndlessFault::FullDirectMissingReward){if fault==EndlessFault::FullDirectReward{world.assets["coin"]=json!(world.assets["coin"].as_u64().unwrap()+100);}vec![json!({"bid":1,"is_bind":0,"num":100,"id":0})]}else{vec![]};
  let result=match fault{EndlessFault::FullDirect0=>0,EndlessFault::FullDirect2=>2,_=>1};out.extend(frame(20006,json!({"combat_type":11,"result":result,"item_rewards":rewards})));
 }else if fault==EndlessFault::FullDirect20002{out.extend(frame(20002,json!({"combat_type":11})));}
 else{out.extend(frame(if fault==EndlessFault::ReplayControls{20013}else{20027},json!({"combat_type":if fault==EndlessFault::WrongCombat{2}else{11},"current_wave":1,"total_wave":if fault==EndlessFault::Long25{25}else{2}})));}
}if fault==EndlessFault::Partial{out.extend([0,0,0]);}out},
 23910=>{if fault==EndlessFault::NoBuff{world.finish=1;}frame(23910,world.buff(fault!=EndlessFault::NoBuff))},
 23911=>{trace.writes.push((command,value));let rejected=fault==EndlessFault::BuffReject;let mut out=frame(23911,json!({"code":u8::from(!rejected),"msg":""}));if rejected{out}else{world.picks+=1;if world.mode==crate::endless2::Mode::Daily{if fault!=EndlessFault::AckOnly{world.finish=1;}}else if world.picks<if fault==EndlessFault::Long25{25}else{2}{out.extend(frame(if fault==EndlessFault::ReplayControls{20013}else{20020},json!({"combat_type":11,"current_wave":world.picks+1,"total_wave":if fault==EndlessFault::Long25{25}else{2}})));}else{world.active=false;world.round+=1;world.finish=1;let reward=json!({"bid":1,"is_bind":0,"num":100,"id":0});if fault!=EndlessFault::RewardMissing{world.assets["coin"]=json!(world.assets["coin"].as_u64().unwrap()+100);}if matches!(fault,EndlessFault::AllBagsReward|EndlessFault::BagMetadataDrift|EndlessFault::BagDecreaseRefund|EndlessFault::BagUnknownStorage|EndlessFault::BagCreditMissing){let (extra,push)=review_fixes::credit_four_bags(world,fault);let mut rewards=vec![reward];rewards.extend(extra);out.extend(push);out.extend(frame(20006,json!({"combat_type":11,"result":1,"item_rewards":rewards})));}else{out.extend(frame(20006,json!({"combat_type":11,"result":1,"item_rewards":[reward]})));}}out}},
 20001|20028=>{trace.writes.push((command,value));world.ready+=1;if matches!(fault,EndlessFault::ResumePrepareUnknown|EndlessFault::FullPrepareMissingAck){continue;}let mut out=frame(command,json!({"code":1,"msg":""}));if fault!=EndlessFault::NoProgress{if world.ready==1||fault==EndlessFault::Long25||fault==EndlessFault::ReplayControls{out.extend(frame(20002,json!({"combat_type":11})));}else{out.extend(frame(23910,world.buff(true)));}}out},20022=>{trace.writes.push((command,value));if fault==EndlessFault::ResumeControlUnknown{continue;}frame(20022,json!({"code":1,"msg":""}))},20019=>{trace.writes.push((command,value));if fault==EndlessFault::ResumeControlUnknown{continue;}if fault==EndlessFault::ReplayControls{frame(20004,json!({"combat_type":11}))}else{frame(23910,world.buff(true))}},
20005=>{trace.writes.push((command,value));if fault==EndlessFault::ReplayControls{frame(10957,json!({}))}else{Vec::new()}},
10958=>{trace.writes.push((command,value));if fault==EndlessFault::ReplayControls{frame(23910,world.buff(true))}else{Vec::new()}},
14100 if world.selection==0=>frame(14100,json!({"day":7+u8::from(signed_in),"status":u8::from(signed_in)})),
14101 if world.selection==0=>{assert!(!signed_in);assert_eq!(value,json!({}));signed_in=true;trace.writes.push((command,value));frame(14101,json!({"code":1,"msg":"","day":8,"status":1}))},
_=>panic!("unowned endless request {command}")};
 if command==23900&&!mutated{if fault==EndlessFault::ReadDuplicate{reply.extend(reply.clone());}else if fault==EndlessFault::ReadMalformed{reply.push(0);let len=u32::from_be_bytes(reply[..4].try_into().unwrap())+1;reply[..4].copy_from_slice(&len.to_be_bytes());}}
 if peer.write_all(&reply).await.is_err(){break;}
 if handoff_daily&&world.finish==1{
     // The daily AFTER snapshot ends with a clock read after the role and wallet.
     if post_role&&command==1199{break;}
     post_role|=command==10300;
 }}
 trace}

pub(in crate::transport) async fn lobby_daily_peer(
    peer: &mut TcpStream, rid: u32, now: u32, started: Instant, wallet: Value,
) -> Value {
    let mut world=EndlessWorld::new(rid,crate::endless2::Mode::Daily);
    world.now=now;
    world.assets.as_object_mut().unwrap().extend(wallet.as_object().unwrap().clone());
    let trace=endless2_peer_until(peer,&mut world,EndlessFault::None,started,true).await;
    assert_eq!(trace.writes.iter().map(|(command,_)|*command).collect::<Vec<_>>(),[23901,23911]);
    assert_eq!(world.finish,1);
    assert!(trace.commands.ends_with(&[10300,1199]));
    world.assets
}

async fn dungeon_lobby_endless_rotation(selection: u32) {
    use crate::login::service::ManualDailyPhase;

    let (root, source) = local_endless2_workspace();
    let role = crate::login::gateway::Role { rid: 7, server_id: "ns_300".into(), name: "Fixture".into(), level: 80 };
    let (session, mut actor, mut peer, scope, _) = crate::transport::close_diagnostic_tests::seeded_actor274(7,NOW).await;
    actor.heartbeat_interval = Duration::from_secs(600);
    let started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
    let clock = actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let settings = Store::new(root.path().join("settings-v1.protected"));
    let saved = settings.snapshot().unwrap();
    let free = root.path().join("free-rewards-v1.sqlite3");
    let execution = ExecutionAdmission::load(&settings, saved.revision.as_deref(), &free)
        .unwrap().for_daily_dungeon_lobby();
    let accounts = AccountStore::new(root.path().join("accounts-v1.protected"));
    let library = accounts.snapshot().unwrap();
    let id = library.accounts.iter().find(|row| row.account == LOBBY_ACCOUNTS[0]).unwrap().id.clone();
    let guard = accounts.select_batch(library.revision.as_deref(), std::slice::from_ref(&id))
        .unwrap().guard_for(&id).unwrap().unwrap();
    let authority = Authority::selected_account274(&root.path().join("leases"), session, scope, clock,
        Constraints::role_day(), execution, guard, Purpose::Manual, role, LOBBY_ACCOUNTS[0]).await;
    let (service, execution, http) = authority.arena315_into_service().await;
    http.repeat_first_pending_for_fixture(1);
    let mut world = EndlessWorld::new(7, crate::endless2::Mode::Daily);
    world.selection = selection;
    let caller = async {
        let batch = service.run_prepared_tasks(vec!["endless2".into(), "sign".into()], 7, 7, "ns_300".into(), execution).await;
        service.disconnect().await;
        batch.unwrap()
    };
    let server = async {
        endless2_peer(&mut peer, &mut world, EndlessFault::None, started).await
    };
    let (batch, (), trace) = tokio::join!(Box::pin(caller), Box::pin(actor.run()), Box::pin(server));
    let results = batch.results.iter().map(|row| (row.task, &row.kind, row.done)).collect::<Vec<_>>();
    let writes = trace.writes.iter().map(|row| row.0).collect::<Vec<_>>();
    if selection == 0 {
        assert_eq!(results, [("endless2", &Kind::Skipped, 0), ("sign", &Kind::Completed, 1)]);
        assert!(batch.remaining.is_empty());
        assert!(batch.stop_reason.is_none());
        assert_eq!(writes, [14101]);
    } else {
        assert_eq!(results, [("endless2", &Kind::Failed, 0)]);
        assert_eq!(batch.remaining, ["endless2", "sign"]);
        assert!(!trace.commands.contains(&14100));
        assert!(writes.is_empty());
    }
    assert!(endless2_rows(&source.join("diamond_spending.sqlite3")).is_empty());
    assert!(trace.commands.contains(&23900));
    let history=crate::history::Store::new(&root.path().join("run-history-v1.sqlite3"))
        .list(&crate::history::Query { limit: 5, ..Default::default() }).unwrap();
    assert_eq!(history.rows[0].steps[1].phase,
        if selection == 0 { ManualDailyPhase::Skipped } else { ManualDailyPhase::Failed });
    assert_eq!(http.completed().0, 0);
}

#[tokio::test]
async fn dungeon_lobby_verified_closed_endless_rotation_continues_to_sign() {
    Box::pin(dungeon_lobby_endless_rotation(0)).await;
}

#[tokio::test]
async fn dungeon_lobby_unrecognized_endless_rotation_stops_before_sign() {
    Box::pin(dungeon_lobby_endless_rotation(5)).await;
}

async fn endless2_fixture(options:Value,rid:u32,shared:Option<PathBuf>,epoch:u32)->Fixture{
    let root=tempfile::tempdir().unwrap();let source=shared.unwrap_or_else(||root.path().join("legacy"));
    if !source.exists(){fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"endless2":options})).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();}
    let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();
    let folder=root.path().join("accounts");fs::create_dir(&folder).unwrap();let accounts=folder.join("accounts.protected");let store=AccountStore::new(accounts.clone());
    let mut row=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);row.binding=Some(Binding{rid,server_id:"ns_300".into(),name:"Fixture".into()});let saved=store.add(None,row).unwrap();
    let id=saved.accounts[0].id.clone();let selection=store.select_batch(saved.revision.as_deref(),&[id.clone()]).unwrap();let guard=selection.guard_for(&id).unwrap().unwrap();
    let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,epoch).await;actor.heartbeat_interval=Duration::from_secs(600);
    let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role=crate::login::gateway::Role{rid,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    Fixture{root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}
async fn endless2_alias_fixture(options:Value,rid:u32,shared:Option<PathBuf>,epoch:u32)->Fixture{
    let root=tempfile::tempdir().unwrap();let source=shared.unwrap_or_else(||root.path().join("legacy"));
    if !source.exists(){fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"endless2":options})).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();}
    let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();
    let folder=root.path().join("accounts");fs::create_dir(&folder).unwrap();let accounts=folder.join("accounts.protected");let store=AccountStore::new(accounts.clone());
    let mut row=NewAccount::temporary("endless-native-alias".into(),"synthetic-password".into(),Channel::Gjx);row.binding=Some(Binding{rid,server_id:"ns_300".into(),name:"Fixture".into()});let saved=store.add(None,row).unwrap();
    let id=saved.accounts[0].id.clone();let selection=store.select_batch(saved.revision.as_deref(),&[id.clone()]).unwrap();let guard=selection.guard_for(&id).unwrap().unwrap();
    let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,epoch).await;actor.heartbeat_interval=Duration::from_secs(600);
    let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role=crate::login::gateway::Role{rid,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    let authority=authority.economic_combination_saved_account(&root.path().join("leases"),"endless-native-alias").await;
    Fixture{root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}
struct EndlessRun{batch:Result<crate::tasks::Batch,String>,trace:EndlessTrace,root:tempfile::TempDir,source:PathBuf,settings:Store}
#[inline(never)]
fn run_endless2(fixture:Fixture,world:EndlessWorld,fault:EndlessFault)->std::pin::Pin<Box<dyn std::future::Future<Output=EndlessRun>>>{Box::pin(run_endless2_inner(fixture,world,fault))}
async fn run_endless2_inner(fixture:Fixture,mut world:EndlessWorld,fault:EndlessFault)->EndlessRun{
    let _entry=crate::tasks::recruit_entry180_fixture::EndlessEntry::enter();
    let Fixture{root,source,accounts:_,settings,authority,actor,peer,native_started}=fixture;let(service,execution,http)=authority.arena315_into_service().await;let mut peer=peer.unwrap();let rid=world.rid;
    let work=async{assert!(service.run_tasks(vec!["endless2".into()],7,rid,"ns_300".into(),execution.reward_admission().clone()).await.is_err());
        let result=service.run_admitted_tasks(vec!["endless2".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;result};
    let(batch,(),trace)=tokio::join!(work,actor.unwrap().run(),endless2_peer(&mut peer,&mut world,fault,native_started));
    eprintln!("ENDLESS_CU_FIXTURE fault={fault:?}; results={:?}; commands={:?}; writes={:?}",
        batch.as_ref().map(|batch|batch.results.iter().map(|result|(&result.task,&result.kind,result.done,&result.detail)).collect::<Vec<_>>()),
        trace.commands,trace.writes.iter().map(|(command,_)|*command).collect::<Vec<_>>());
    let _=http.completed();EndlessRun{batch,trace,root,source,settings}
}
pub(in crate::transport) fn endless2_rows(path:&Path)->Vec<Value>{if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='endless2_attempts_v1')",[],|r|r.get(0)).unwrap();if !present{return vec![];}
    let mut statement=db.prepare("SELECT record_json FROM endless2_attempts_v1 ORDER BY rowid").unwrap();let rows=statement.query_map([],|r|r.get::<_,String>(0)).unwrap().map(|raw|serde_json::from_str(&raw.unwrap()).unwrap()).collect();rows}

const LOBBY_ACCOUNTS: [&str;2] = ["endless-local-primary", "endless-local-alias"];

fn local_endless2_workspace() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let settings = Store::new(root.path().join("settings-v1.protected"));
    settings.create_local_workspace(None).unwrap();
    let source = settings.legacy_source().unwrap().unwrap();
    let accounts = AccountStore::new(root.path().join("accounts-v1.protected"));
    let mut revision = None;
    for account in LOBBY_ACCOUNTS {
        let mut row = NewAccount::temporary(account.into(), "synthetic-password".into(), Channel::Gjx);
        row.binding = Some(Binding { rid: 7, server_id: "ns_300".into(), name: "Fixture".into() });
        revision = accounts.add(revision.as_deref(), row).unwrap().revision;
    }
    assert!(!source.join("task_params.json").exists());
    (root, source)
}

#[inline(never)]
fn run_local_endless2_lobby<'a>(
    root: &'a Path, account: &'static str, now: u32, finish: u32, fault: EndlessFault,
) -> std::pin::Pin<Box<dyn std::future::Future<Output=(crate::tasks::Batch,EndlessTrace)> + 'a>> {
    Box::pin(async move {
        let _entry = crate::tasks::recruit_entry180_fixture::EndlessEntry::enter();
        let settings = Store::new(root.join("settings-v1.protected"));
        let saved = settings.snapshot().unwrap();
        let accounts = AccountStore::new(root.join("accounts-v1.protected"));
        let library = accounts.snapshot().unwrap();
        let id = library.accounts.iter().find(|row| row.account == account).unwrap().id.clone();
        let selected = accounts.select_batch(library.revision.as_deref(), &[id.clone()]).unwrap();
        let guard = selected.guard_for(&id).unwrap().unwrap();
        let execution = ExecutionAdmission::load(&settings, saved.revision.as_deref(), &root.join("free-rewards-v1.sqlite3"))
            .unwrap().for_daily_dungeon_lobby();
        let (session, mut actor, mut peer, scope, _) = crate::transport::close_diagnostic_tests::seeded_actor274(7,now).await;
        actor.heartbeat_interval = Duration::from_secs(600);
        let started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
        let clock = actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
        let role = crate::login::gateway::Role { rid: 7, server_id: "ns_300".into(), name: "Fixture".into(), level: 80 };
        let authority = Authority::selected_account274(&root.join("leases"), session, scope, clock,
            Constraints::role_day(), execution, guard, Purpose::Manual, role, account).await;
        let (service, execution, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let mut world = EndlessWorld::new(7,crate::endless2::Mode::Daily);
        world.now = now;
        world.finish = finish;
        let caller = async {
            let batch = service.run_prepared_tasks(vec!["endless2".into()], 7, 7, "ns_300".into(), execution).await;
            service.disconnect().await;
            batch.unwrap()
        };
        let (batch, (), trace) = tokio::join!(caller, actor.run(), endless2_peer(&mut peer, &mut world, fault, started));
        assert_eq!(http.completed().0, 0);
        (batch, trace)
    })
}

#[tokio::test]
async fn endless2_local_workspace_lobby_confirms_free_daily_and_skips_completed_objective() {
    let (root, source) = local_endless2_workspace();
    let journal = source.join("diamond_spending.sqlite3");
    let store = Store::new(root.path().join("settings-v1.protected"));
    let saved = store.snapshot().unwrap();
    let saved = store.save_task(saved.revision.as_deref(), "endless2", json!({"daily_only":false})).unwrap();
    let settings = fs::read(root.path().join("settings-v1.protected")).unwrap();
    let accounts = fs::read(root.path().join("accounts-v1.protected")).unwrap();
    let original = crate::settings::endless2::Original::capture(&store, saved.revision.as_deref(), Some(&source))
        .unwrap().options().clone();
    assert_eq!(crate::endless2::Options::parse(Some(&original)).unwrap().mode, crate::endless2::Mode::Full);
    let mut overlay = original.clone();
    overlay["daily_only"] = json!(true);
    overlay["resume_only"] = json!(false);
    let (done, trace) = run_local_endless2_lobby(root.path(), LOBBY_ACCOUNTS[0], NOW, 2, EndlessFault::None).await;
    assert_eq!(done.results[0].kind, Kind::Ready, "{}", done.results[0].detail);
    assert_eq!(done.results[0].done, 0);
    assert!(trace.commands.contains(&10400));
    assert!(trace.writes.is_empty());
    assert!(!journal.exists());

    let (batch, trace) = run_local_endless2_lobby(root.path(), LOBBY_ACCOUNTS[0], NOW, 0, EndlessFault::None).await;
    let result = &batch.results[0];
    assert_eq!(result.kind, Kind::Completed, "{}", result.detail);
    assert_eq!(result.done, 1);
    assert_eq!(trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(), [23901,23911]);
    let last_write = trace.commands.iter().rposition(|command| *command == 23911).unwrap();
    assert!(trace.commands[last_write+1..].contains(&10400));
    let rows = endless2_rows(&journal);
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row["state"], "complete");
    assert_eq!(row["before"]["schema"], 1);
    assert_eq!(row["before"]["source"]["origin"], "daily_dungeon_lobby");
    assert!(row["before"]["source"]["daily"].is_null());
    assert!(row["before"]["source"].get("scheduler").is_none());
    assert_eq!(row["before"]["source"]["source"]["savedEndless2"], original);
    assert_eq!(row["before"]["source"]["source"]["endless2"], overlay);
    assert_eq!(row["before"]["options"], overlay);
    assert!(row["before"]["derived"].is_null());
    assert_eq!(crate::endless2::Options::parse(Some(&overlay)).unwrap().mode, crate::endless2::Mode::Daily);
    assert_eq!(row["before"]["plan"]["cost"], 0);
    assert_eq!(row["known"]["facts"]["participations"], 1);
    assert_eq!(row["known"]["facts"]["settlements"], 0);
    let identity = crate::spending::identity(LOBBY_ACCOUNTS[0], Channel::Gjx.id(), 7, "ns_300").unwrap();
    assert!(!crate::economic::Journal::for_role(&journal,&identity,7,"ns_300").unwrap().endless2_pending().unwrap());
    let db = Connection::open_with_flags(&journal, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    crate::economic::endless2::check_replacement_clear(&db).unwrap();
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries", [], |r| r.get(0)).unwrap(), 0);
    assert_eq!(fs::read(root.path().join("settings-v1.protected")).unwrap(), settings);
    assert_eq!(fs::read(root.path().join("accounts-v1.protected")).unwrap(), accounts);
    assert!(!source.join("task_params.json").exists());
}

#[tokio::test]
async fn endless2_local_workspace_lobby_missing_ack_preserves_unknown_across_same_role_alias() {
    let (root, source) = local_endless2_workspace();
    let journal = source.join("diamond_spending.sqlite3");
    let (first, trace) = run_local_endless2_lobby(root.path(), LOBBY_ACCOUNTS[0], NOW, 0, EndlessFault::MissingAck).await;
    assert_eq!(first.results[0].kind, Kind::Pending, "{}", first.results[0].detail);
    assert_eq!(first.results[0].done, 0);
    assert_eq!(trace.writes.len(), 1);
    assert_eq!(trace.writes[0].0, 23901);
    let original = endless2_rows(&journal);
    assert_eq!(original.len(), 1);
    assert_eq!(original[0]["state"], "wire_entered");
    assert_eq!(original[0]["before"]["schema"], 1);
    assert_eq!(original[0]["before"]["source"]["origin"], "daily_dungeon_lobby");
    let (again, trace) = run_local_endless2_lobby(root.path(), LOBBY_ACCOUNTS[1], NOW+86400, 0, EndlessFault::None).await;
    assert_eq!(again.results[0].kind, Kind::Pending, "{}", again.results[0].detail);
    assert_eq!(again.results[0].done, 0);
    assert!(trace.commands.is_empty());
    assert_eq!(endless2_rows(&journal), original);
}

#[tokio::test]
async fn endless2_local_workspace_lobby_transfer_preserves_confirmed_and_unknown_receipts() {
    let (root, source) = local_endless2_workspace();
    let journal = source.join("diamond_spending.sqlite3");
    let (first, _) = run_local_endless2_lobby(root.path(), LOBBY_ACCOUNTS[0], NOW, 0, EndlessFault::None).await;
    assert_eq!(first.results[0].kind, Kind::Completed, "{}", first.results[0].detail);
    let (second, trace) = run_local_endless2_lobby(root.path(), LOBBY_ACCOUNTS[0], NOW + 86400, 0, EndlessFault::MissingAck).await;
    assert_eq!(second.results[0].kind, Kind::Pending, "{}", second.results[0].detail);
    assert_eq!(trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(), [23901]);
    let original = endless2_rows(&journal);
    assert_eq!(original.len(), 2);
    assert_eq!(original[0]["state"], "complete");
    assert_eq!(original[1]["state"], "wire_entered");
    let bytes = fs::read(&journal).unwrap();

    const PASSWORD: &str = "synthetic-endless-transfer";
    let mut sealed = Vec::new();
    crate::migration::export(root.path(), PASSWORD, |bytes| {
        sealed.extend_from_slice(bytes);
        Ok(())
    }).unwrap();
    let device = tempfile::tempdir().unwrap();
    assert!(crate::migration::import(device.path(), &sealed, PASSWORD).unwrap().generation_changed);
    let generation = crate::migration::generation::folder(device.path()).unwrap();
    let received = Store::new(generation.join("settings-v1.protected")).legacy_source().unwrap().unwrap();
    assert_ne!(received, source);
    let received_journal = received.join("diamond_spending.sqlite3");
    assert_eq!(fs::read(&journal).unwrap(), bytes);
    assert_eq!(fs::read(&received_journal).unwrap(), bytes);
    assert_eq!(endless2_rows(&received_journal), original);
    let db = Connection::open_with_flags(&received_journal, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(crate::economic::endless2::check_replacement_clear(&db), Err(crate::economic::Error::Pending));
    crate::economic::endless2::assert_lobby_receipt_readers(&db);
    drop(db);
    let (retry, trace) = run_local_endless2_lobby(&generation, LOBBY_ACCOUNTS[1], NOW + 2 * 86400, 0, EndlessFault::None).await;
    assert_eq!(retry.results[0].kind, Kind::Pending, "{}", retry.results[0].detail);
    assert!(trace.commands.is_empty());
    assert_eq!(fs::read(&received_journal).unwrap(), bytes);
}

fn endless2_options()->Value{json!({"daily_only":true,"resume_only":false,"dry_run":false,"formation":1,"want":5,"wait_seconds":180,"battle_speed":3})}
fn full_options()->Value{let mut value=endless2_options();value["daily_only"]=json!(false);value}
#[tokio::test]async fn endless_daily_uses_independent_90018_after_first_buff_without_playback_controls(){let options=endless2_options();let fixture=endless2_fixture(options.clone(),7,None,NOW).await;let config=fs::read(fixture.source.join("task_params.json")).unwrap();let protected=fs::read(fixture.root.path().join("settings.protected")).unwrap();let run=run_endless2(fixture,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,1);assert_eq!(run.trace.writes.iter().map(|r|r.0).collect::<Vec<_>>(),vec![23901,23911]);assert!(!run.trace.commands.iter().any(|c|[20062,20001,20028,20019,20005,20022,23904,23906,23908,23909].contains(c)));let rows=endless2_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["before"]["options"],options);assert_eq!(rows[0]["known"]["facts"]["participations"],1);assert_eq!(rows[0]["known"]["facts"]["settlements"],0);assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),config);assert_eq!(fs::read(run.root.path().join("settings.protected")).unwrap(),protected);}
#[tokio::test]async fn endless_already_satisfied_keeps_no_attempt_and_no_challenge(){let mut world=EndlessWorld::new(7,crate::endless2::Mode::Daily);world.finish=2;let run=run_endless2(endless2_fixture(endless2_options(),7,None,NOW).await,world,EndlessFault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,0);assert_ne!(batch.results[0].kind,Kind::Pending);assert!(run.trace.writes.is_empty());assert!(!run.trace.commands.contains(&20060));assert!(!run.trace.commands.contains(&23900));assert!(!run.source.join("diamond_spending.sqlite3").exists());}
#[tokio::test]async fn endless_existing_active_daily_battle_keeps_no_retry_or_exit(){let mut world=EndlessWorld::new(7,crate::endless2::Mode::Daily);world.active=true;let run=run_endless2(endless2_fixture(endless2_options(),7,None,NOW).await,world,EndlessFault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,0);assert_eq!(batch.results[0].kind,Kind::Failed);assert!(run.trace.writes.is_empty());assert!(run.trace.commands.contains(&20060));assert!(!run.trace.commands.contains(&23900));assert!(!run.source.join("diamond_spending.sqlite3").exists());}
#[tokio::test]async fn endless_daily_ack_only_missing_duplicate_partial_or_foreign_never_settles(){for fault in [EndlessFault::AckOnly,EndlessFault::MissingAck,EndlessFault::DuplicateAck,EndlessFault::Partial,EndlessFault::ForeignRole,EndlessFault::DebitRefund,EndlessFault::BuffReject]{let run=run_endless2(endless2_fixture(endless2_options(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Daily),fault).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending,"{fault:?}");assert_eq!(batch.results[0].done,0,"{fault:?}");assert_eq!(run.trace.writes.iter().filter(|r|r.0==23901).count(),1);let rows=endless2_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");}}
#[tokio::test]async fn endless_full_two_waves_and_every_buff_require_actual_settlement_and_reward_credit(){let run=run_endless2(endless2_fixture(full_options(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Full),EndlessFault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,1);assert_eq!(run.trace.writes.iter().map(|r|r.0).collect::<Vec<_>>(),vec![23901,20001,20022,20019,23911,20001,23911]);let rows=endless2_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["controls"].as_array().unwrap().len(),6);assert!(rows[0]["controls"].as_array().unwrap().iter().all(|c|c["written"]==true));assert_eq!(rows[0]["known"]["facts"]["settlements"],1);assert_eq!(rows[0]["known"]["facts"]["rewards"]["1"],100);}
#[tokio::test]async fn endless_resume_preserves_existing_battle_and_never_sends_a_new_challenge(){let mut options=full_options();options["resume_only"]=json!(true);let run=run_endless2(endless2_fixture(options,7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Resume),EndlessFault::None).await;assert_eq!(run.batch.unwrap().results[0].done,1);assert!(!run.trace.commands.contains(&23901));assert!(!run.trace.commands.contains(&11211));let rows=endless2_rows(&run.source.join("diamond_spending.sqlite3"));assert!(rows[0]["wire"].is_null());assert!(rows[0]["ack"].is_null());assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["before"]["plan"]["phase"],"Resume");}
#[tokio::test]async fn endless_resume_preview_performs_no_protocol_queries_or_attempt(){let options=json!({"resume_only":true,"dry_run":true,"daily_only":false,"formation":0,"want":0,"hidden":[],"rounds":0});let run=run_endless2(endless2_fixture(options,7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Resume),EndlessFault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,0);assert!(run.trace.writes.is_empty());assert!(run.trace.commands.iter().all(|c|[10300,1199].contains(c)));assert!(!run.source.join("diamond_spending.sqlite3").exists());}
#[tokio::test]async fn endless_preview_saved_six_person_keeps_team_and_never_trims_to_want(){for dry in [false,true]{let mut options=endless2_options();options["dry_run"]=json!(dry);options["want"]=json!(1);let mut world=EndlessWorld::new(7,crate::endless2::Mode::Daily);world.formation=11;world.team=(1..=6).map(|i|json!({"pos":i,"id":100+i})).collect();let run=run_endless2(endless2_fixture(options,7,None,NOW).await,world,EndlessFault::None).await;assert!(run.batch.is_ok());if dry{assert!(run.trace.writes.is_empty());assert!(!run.source.join("diamond_spending.sqlite3").exists());}else{assert_eq!(run.trace.writes[0].1["formation_type"],11);assert_eq!(run.trace.writes[0].1["pos_info"].as_array().unwrap().len(),6);}}}
#[tokio::test]async fn endless_empty_five_person_squad_preserves_real_fallback_and_owned_rid(){let mut world=EndlessWorld::new(7,crate::endless2::Mode::Daily);world.team.clear();let run=run_endless2(endless2_fixture(endless2_options(),7,None,NOW).await,world,EndlessFault::None).await;assert_eq!(run.batch.unwrap().results[0].done,1);assert!(run.trace.commands.contains(&11025));assert_eq!(run.trace.writes[0].1["pos_info"].as_array().unwrap().len(),3);assert!(run.trace.writes[0].1["pos_info"].as_array().unwrap().iter().all(|r|r["owner_id"]==7&&r["owner_srv_id"]=="ns_300"));}
#[tokio::test]async fn endless_full_foreign_battle_missing_reward_and_no_progress_keep_pending(){for fault in [EndlessFault::WrongCombat,EndlessFault::RewardMissing,EndlessFault::NoProgress]{let run=run_endless2(endless2_fixture(full_options(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Full),fault).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending,"{fault:?}");assert_eq!(run.trace.writes.iter().filter(|r|r.0==23901).count(),1);assert_ne!(endless2_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");}}
#[tokio::test]async fn endless_first_buff_not_pending_still_requires_independent_daily_credit(){let run=run_endless2(endless2_fixture(endless2_options(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::NoBuff).await;assert_eq!(run.batch.unwrap().results[0].done,1);assert_eq!(run.trace.writes.iter().map(|r|r.0).collect::<Vec<_>>(),vec![23901]);assert_eq!(endless2_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");}
#[tokio::test]async fn endless_malformed_or_duplicate_read_closes_without_creating_attempt(){for fault in [EndlessFault::ReadMalformed,EndlessFault::ReadDuplicate]{let run=run_endless2(endless2_fixture(endless2_options(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Daily),fault).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Failed);assert!(run.trace.writes.is_empty());assert!(!run.source.join("diamond_spending.sqlite3").exists());}}
#[tokio::test]async fn endless_explicit_rejection_is_terminal_without_participation_or_retry(){let run=run_endless2(endless2_fixture(endless2_options(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::Rejected).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Failed);assert_eq!(batch.results[0].done,0);assert_eq!(run.trace.writes.len(),1);let rows=endless2_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["known"]["facts"]["rejected"],true);}
#[tokio::test]async fn endless_unknown_survives_restart_day_account_alias_and_allows_another_role(){let run=run_endless2(endless2_fixture(endless2_options(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::MissingAck).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);let path=run.source.join("diamond_spending.sqlite3");let old=endless2_rows(&path);let alias=crate::spending::identity("endless-alias","other",7,"ns_300").unwrap();assert!(crate::economic::Journal::for_role(&path,&alias,7,"ns_300").unwrap().endless2_pending().unwrap());let mut world=EndlessWorld::new(7,crate::endless2::Mode::Daily);world.now=NOW+86400;let retry=run_endless2(endless2_fixture(endless2_options(),7,Some(run.source.clone()),NOW+86400).await,world,EndlessFault::None).await;assert_eq!(retry.batch.unwrap().results[0].kind,Kind::Pending);assert!(retry.trace.commands.is_empty());assert_eq!(endless2_rows(&path),old);let other=run_endless2(endless2_fixture(endless2_options(),9,Some(run.source.clone()),NOW).await,EndlessWorld::new(9,crate::endless2::Mode::Daily),EndlessFault::None).await;assert_eq!(other.batch.unwrap().results[0].done,1);let rows=endless2_rows(&path);assert_eq!(rows.len(),2);assert_eq!(rows[0],old[0]);}
#[tokio::test]async fn endless_source_switch_and_update_use_original_same_database_lock(){let run=run_endless2(endless2_fixture(endless2_options(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;assert_eq!(run.batch.unwrap().results[0].done,1);let path=run.source.join("diamond_spending.sqlite3");let bytes=fs::read(&path).unwrap();let guard=run.settings.guildboss_replacement_guard().unwrap();guard.recheck().unwrap();let second=Connection::open(&path).unwrap();second.busy_timeout(Duration::ZERO).unwrap();assert!(second.execute_batch("BEGIN IMMEDIATE").is_err());drop(second);guard.recheck().unwrap();drop(guard);assert_eq!(fs::read(&path).unwrap(),bytes);let db=Connection::open(&path).unwrap();assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|r|r.get(0)).unwrap(),0);}
#[tokio::test]async fn endless_pending_blocks_original_store_source_switch_and_update_without_reset(){let run=run_endless2(endless2_fixture(endless2_options(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::MissingAck).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);let old=endless2_rows(&run.source.join("diamond_spending.sqlite3"));assert!(run.settings.guildboss_replacement_guard().is_err());let target=run.root.path().join("other-source");fs::create_dir(&target).unwrap();fs::write(target.join("task_params.json"),b"{}").unwrap();let saved=run.settings.snapshot().unwrap();assert!(run.settings.import_folder(saved.revision.as_deref(),&target).is_err());assert_eq!(endless2_rows(&run.source.join("diamond_spending.sqlite3")),old);}
#[tokio::test]async fn endless_final_socket_and_handed_cancellation_are_proven_not_sent(){for point in ["after-handed","socket-entering"]{crate::transport::endless2_native::set_test_hook(point,Box::new(|cancel|cancel.cancel()));let run=run_endless2(endless2_fixture(endless2_options(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());let rows=endless2_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows[0]["state"],"not_sent");assert!(rows[0]["wire"].is_null());}}
#[tokio::test]async fn endless_control_socket_cancellation_preserves_challenge_ack_unknown(){crate::transport::endless2_native::set_test_hook("control-socket-entering",Box::new(|cancel|cancel.cancel()));let run=run_endless2(endless2_fixture(endless2_options(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.iter().map(|r|r.0).collect::<Vec<_>>(),vec![23901]);let rows=endless2_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows[0]["state"],"ack");assert_eq!(rows[0]["controls"][0]["written"],false);}
#[tokio::test]async fn endless_main_wire_sql_wait_rechecks_cancel_and_equal_byte_source_before_socket(){for change in [false,true]{let fixture=endless2_fixture(endless2_options(),7,None,NOW).await;let path=fixture.source.join("diamond_spending.sqlite3");let source=fixture.source.clone();let(done,wait)=std::sync::mpsc::channel();crate::transport::endless2_native::set_test_hook("wire-sql",Box::new(move|cancel|{let db=Connection::open(&path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));if change{equal_replace(&source.join("task_params.json"));}else{cancel.cancel();}db.execute_batch("ROLLBACK").unwrap();done.send(()).unwrap();});}));let run=run_endless2(fixture,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;wait.recv_timeout(Duration::from_secs(5)).unwrap();assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert_eq!(endless2_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"not_sent");}}
#[tokio::test]async fn endless_every_original_commit_recovers_confirmed_prefix_once(){for phase in ["reserved","handed","wire_entered","ack","control_wire","control_written","complete"]{crate::transport::endless2_native::set_test_hook("before-journal-create",Box::new(move|cancel|{crate::transport::endless2_native::set_commit_fixture(phase,Box::new(move||cancel.cancel()));}));let run=run_endless2(endless2_fixture(endless2_options(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;let batch=run.batch.unwrap();let rows=endless2_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1,"{phase}");if phase=="complete"{assert_eq!(rows[0]["state"],"complete");assert_eq!(batch.results[0].done,1);}else if ["reserved","handed","wire_entered"].contains(&phase){assert!(run.trace.writes.is_empty());assert_eq!(rows[0]["state"],"not_sent");assert_eq!(batch.results[0].done,0);}else{assert_eq!(batch.results[0].kind,Kind::Pending);assert_eq!(batch.results[0].done,0);assert_ne!(rows[0]["state"],"complete");}}}
#[tokio::test]async fn endless_generic_session_without_sealed_owner_refuses_challenge_and_buff(){for(command,body)in[(23901,json!({"type":4,"formation_type":1,"pos_info":[],"hallows_id":0})),(23911,json!({"buff_id":301}))]{let(session,mut actor,mut peer,_,_)=crate::transport::close_diagnostic_tests::seeded_actor274(7,NOW).await;actor.heartbeat_interval=Duration::from_secs(600);let caller=async{let error=session.request(Codec::bundled().unwrap(),crate::transport::RequestSpec{command,expected:command,effect:crate::transport::Effect::Mutation,timeout:Duration::from_secs(6)},&body,&CancellationToken::new()).await.unwrap_err();assert_eq!(error.outcome,crate::transport::Outcome::NotSent);session.close().await;};let observed=async{let mut bytes=Vec::new();peer.read_to_end(&mut bytes).await.unwrap();bytes};let((),(),bytes)=tokio::join!(caller,actor.run(),observed);assert!(bytes.is_empty());}}
#[tokio::test]async fn endless_old_both_task_alias_blocks_preserve_original_unknown_without_query(){for key in ["endless2","endless"]{let fixture=endless2_fixture(endless2_options(),7,None,NOW).await;let identity=crate::spending::identity("recruit71",Channel::Gjx.id(),7,"ns_300").unwrap();let path=fixture.source.join("unattended.json");let mut blocked=serde_json::Map::new();blocked.insert(key.into(),json!("old unknown"));let mut roles=serde_json::Map::new();roles.insert(identity,json!({"daily_blocked":blocked}));let raw=serde_json::to_vec(&json!({"schema":1,"enabled":false,"roles":roles})).unwrap();fs::write(&path,&raw).unwrap();let run=run_endless2(fixture,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;assert!(run.batch.is_err()||run.batch.as_ref().is_ok_and(|b|b.results[0].kind==Kind::Failed));assert!(run.trace.writes.is_empty());assert!(run.trace.commands.is_empty());assert_eq!(fs::read(path).unwrap(),raw);}}
#[tokio::test]async fn endless_record_schema_trigger_corruption_is_not_healed_or_reset(){for corruption in ["json","trigger"]{let run=run_endless2(endless2_fixture(endless2_options(),7,None,NOW).await,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;assert_eq!(run.batch.unwrap().results[0].done,1);let path=run.source.join("diamond_spending.sqlite3");let db=Connection::open(&path).unwrap();if corruption=="json"{db.execute("UPDATE endless2_attempts_v1 SET record_json='{}'",[]).unwrap();}else{db.execute_batch("CREATE TRIGGER endless_corrupt AFTER UPDATE ON endless2_attempts_v1 BEGIN SELECT 1; END").unwrap();}drop(db);let original=fs::read(&path).unwrap();let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();assert!(crate::economic::Journal::for_role(&path,&identity,7,"ns_300").unwrap().endless2_pending().is_err());assert_eq!(fs::read(path).unwrap(),original);}}
#[tokio::test]async fn endless_same_database_real_gift_unknown_blocks_new_challenge(){let(_gift_root,gift_source)=super::usegift_native_tests::endless2_real_pending_gift(7).await;let original=fs::read(gift_source.join("diamond_spending.sqlite3")).unwrap();let fixture=endless2_fixture(endless2_options(),7,None,NOW).await;let db=Connection::open(fixture.source.join("diamond_spending.sqlite3")).unwrap();db.execute("ATTACH DATABASE ? AS gift_original",[gift_source.join("diamond_spending.sqlite3").to_str().unwrap()]).unwrap();let sql:String=db.query_row("SELECT sql FROM gift_original.sqlite_master WHERE name='usegift_attempts_v1'",[],|r|r.get(0)).unwrap();db.execute_batch(&sql).unwrap();db.execute_batch("INSERT INTO usegift_attempts_v1 SELECT * FROM gift_original.usegift_attempts_v1; DETACH DATABASE gift_original").unwrap();drop(db);let run=run_endless2(fixture,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(endless2_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());assert_eq!(fs::read(gift_source.join("diamond_spending.sqlite3")).unwrap(),original);}
#[tokio::test]async fn endless_control_sql_wait_rechecks_equal_byte_source_and_does_not_send_buff(){for change in [false,true]{let fixture=endless2_fixture(endless2_options(),7,None,NOW).await;let path=fixture.source.join("diamond_spending.sqlite3");let source=fixture.source.clone();let(done,wait)=std::sync::mpsc::channel();crate::transport::endless2_native::set_test_hook("control-wire-sql",Box::new(move|cancel|{let db=Connection::open(&path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));if change{equal_replace(&source.join("task_params.json"));}else{cancel.cancel();}db.execute_batch("ROLLBACK").unwrap();done.send(()).unwrap();});}));let run=run_endless2(fixture,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::None).await;wait.recv_timeout(Duration::from_secs(5)).unwrap();assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.iter().map(|r|r.0).collect::<Vec<_>>(),vec![23901]);assert_ne!(endless2_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");}}

#[tokio::test]
async fn endless2_normal_saved_batch_uses_prepared_source_and_original_native_actor(){
    let _entry=crate::tasks::recruit_entry180_fixture::EndlessEntry::enter();let fixture=endless2_fixture(endless2_options(),7,None,NOW).await;
    let Fixture{root,source,accounts,settings:_,authority,actor,peer,native_started}=fixture;let store=AccountStore::new(accounts);let saved=store.snapshot().unwrap();let selected=store.select_batch(saved.revision.as_deref(),&[saved.accounts[0].id.clone()]).unwrap();
    let(service,admission,http)=authority.recruit180_into_service();http.repeat_first_pending_for_fixture(1);let controller=crate::batch::Controller::connected_recruit180_fixture(service);
    let id=controller.start(crate::batch::Request{accounts:selected,mode:crate::batch::Mode::Tasks,concurrency:1,keys:vec!["endless2".into()],admission}).unwrap();let mut peer=peer.unwrap();let mut world=EndlessWorld::new(7,crate::endless2::Mode::Daily);
    let work=async{tokio::time::timeout(Duration::from_secs(95),async{loop{if !controller.snapshot().await.active{break;}tokio::time::sleep(Duration::from_millis(20)).await;}}).await.unwrap();controller.disconnect_all(&id).await.unwrap();};
    let((),(),trace)=tokio::join!(work,actor.unwrap().run(),endless2_peer(&mut peer,&mut world,EndlessFault::None,native_started));let state=controller.snapshot().await;
    assert_eq!(state.rows[0].status,crate::batch::Status::Completed,"{}",state.rows[0].detail);assert_eq!(state.rows[0].results[0].done,1);assert!(state.rows[0].remaining.is_empty());assert_eq!(trace.writes.len(),2);assert_eq!(http.completed().0,0);assert_eq!(endless2_rows(&source.join("diamond_spending.sqlite3")).len(),1);drop(root);
}

async fn endless2_first_read_lifecycle(cancel:bool){
    let _entry=crate::tasks::recruit_entry180_fixture::EndlessEntry::enter();let mut options=endless2_options();options["dry_run"]=json!(true);let fixture=endless2_fixture(options,7,None,NOW).await;
    let before=fs::read(fixture.source.join("task_params.json")).unwrap();let saved=fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let Fixture{root,source,accounts:_,settings:_,authority,actor,peer,native_started}=fixture;let(service,execution,http)=authority.arena315_into_service().await;let actor=actor.unwrap();
    let observer=Observer{connected:actor.status.subscribe(),stop:actor.stop.clone(),activity_epoch:actor.activity_epoch.clone(),inventory_epoch:actor.inventory_epoch.clone(),diagnostic:actor.diagnostic.clone()};
    let seen=Arc::new(tokio::sync::Notify::new());let release=Arc::new(tokio::sync::Notify::new());let mut world=EndlessWorld::new(7,crate::endless2::Mode::Daily);world.read_seen=Some(seen.clone());world.late_release=Some(release.clone());let mut peer=peer.unwrap();
    let caller=async{let first=service.run_admitted_tasks(vec!["endless2".into()],7,7,"ns_300".into(),execution.clone());tokio::pin!(first);
        let result=if cancel{tokio::select!{biased;_=seen.notified()=>{},result=&mut first=>panic!("first read returned before real cancellation: {result:?}"),};service.cancel();first.await}else{first.await};
        assert_eq!(result.unwrap().results[0].done,0);tokio::time::timeout(Duration::from_secs(1),async{while observer.is_connected(){tokio::task::yield_now().await;}}).await.unwrap();
        release.notify_one();assert!(service.run_admitted_tasks(vec!["endless2".into()],7,7,"ns_300".into(),execution).await.is_err());service.disconnect().await;};
    let((),(),trace)=tokio::join!(caller,actor.run(),endless2_peer(&mut peer,&mut world,if cancel{EndlessFault::ReadWait}else{EndlessFault::ReadWait},native_started));
    assert!(trace.writes.is_empty());assert_eq!(trace.commands.iter().filter(|c|**c==23900).count(),1);assert!(endless2_rows(&source.join("diamond_spending.sqlite3")).is_empty());assert_eq!(http.completed().0,0);
    assert_eq!(fs::read(source.join("task_params.json")).unwrap(),before);assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),saved);
}
#[tokio::test]
async fn endless2_first_read_timeout_closes_original_socket_before_late_reply_or_second_service_execution(){endless2_first_read_lifecycle(false).await;}
#[tokio::test]
async fn endless2_actual_service_cancel_after_sent_read_closes_before_late_same_command(){endless2_first_read_lifecycle(true).await;}
#[tokio::test]
async fn endless2_two_completed_previews_keep_same_original_connection_without_attempt_or_parameters_change(){
    let _entry=crate::tasks::recruit_entry180_fixture::EndlessEntry::enter();let mut options=endless2_options();options["dry_run"]=json!(true);let fixture=endless2_fixture(options,7,None,NOW).await;
    let params=fs::read(fixture.source.join("task_params.json")).unwrap();let saved=fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let Fixture{root,source,accounts:_,settings:_,authority,actor,peer,native_started}=fixture;let(service,execution,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(1);let actor=actor.unwrap();
    let observer=Observer{connected:actor.status.subscribe(),stop:actor.stop.clone(),activity_epoch:actor.activity_epoch.clone(),inventory_epoch:actor.inventory_epoch.clone(),diagnostic:actor.diagnostic.clone()};let mut peer=peer.unwrap();let mut world=EndlessWorld::new(7,crate::endless2::Mode::Daily);
    let caller=async{for _ in 0..2{let batch=service.run_admitted_tasks(vec!["endless2".into()],7,7,"ns_300".into(),execution.clone()).await.unwrap();assert_eq!(batch.results[0].done,0);assert_eq!(batch.results[0].kind,Kind::Queried);assert!(observer.is_connected());}service.disconnect().await;};
    let((),(),trace)=tokio::join!(caller,actor.run(),endless2_peer(&mut peer,&mut world,EndlessFault::None,native_started));let(remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),3);assert_eq!(requests[0],requests[2]);assert_ne!(requests[0],requests[1]);
    assert!(trace.writes.is_empty());assert!(!source.join("diamond_spending.sqlite3").exists());assert_eq!(fs::read(source.join("task_params.json")).unwrap(),params);assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),saved);
}

#[path="endless2_review_native_tests.rs"]mod review_fixes;
#[path="endless2_scheduler109_tests.rs"]mod scheduled;

#[path="endless2_combination_native_tests.rs"]mod combination;

#[path="endless2_daily_test_support.rs"]mod daily_support;

#[path="endless2_post_lock_fixture.rs"]pub(crate) mod post_lock_fixture;
#[path="endless2_c1_c2_native_tests.rs"]mod c1_c2;

#[path="endless2_bossrealm_current_tests.rs"]pub(crate) mod current_combination;

#[path="endless2_cu_roster_tests.rs"]
mod cu_roster;

#[path="helper_endless_boundary_tests.rs"]
pub(crate) mod helper_boundary;

pub(crate) fn blackshop_reverse(from:&Path,rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=()>+'_>>{Box::pin(async move{
    let fixture=endless2_fixture(endless2_options(),rid,None,NOW).await;fs::copy(from,fixture.source.join("diamond_spending.sqlite3")).unwrap();
    let run=run_endless2(fixture,EndlessWorld::new(rid,crate::endless2::Mode::Daily),EndlessFault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,usize::from(rid==9));assert_eq!(run.trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),if rid==9{vec![23901,23911]}else{vec![]});
})}

pub(crate) fn blackshop_reverse_late<'a>(from:&'a Path,baseline:&'a Path,rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=()>+'a>>{Box::pin(async move{
    let input=Connection::open_with_flags(from,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let sql:String=input.query_row("SELECT sql FROM sqlite_master WHERE name='blackshop_attempts_v1'",[],|row|row.get(0)).unwrap();let mut statement=input.prepare("SELECT id,identity,role_key,record_json FROM blackshop_attempts_v1 ORDER BY rowid").unwrap();let original=statement.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();drop(statement);drop(input);
    let fixture=endless2_fixture(endless2_options(),rid,None,NOW).await;let target=fixture.source.join("diamond_spending.sqlite3");fs::copy(baseline,&target).unwrap();let hit=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));let point=hit.clone();let resumed=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));let after=resumed.clone();let(done,wait)=std::sync::mpsc::channel();
    crate::transport::endless2_native::set_reverse_test_hook("blackshop-after-lock",Box::new(move|path|{assert!(path.exists());after.store(true,std::sync::atomic::Ordering::SeqCst);}));
    crate::transport::endless2_native::set_test_hook("socket-entering",Box::new(move|_|{
        let db=Connection::open(&target).unwrap();assert!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM endless2_attempts_v1 WHERE record_json LIKE '%wire_entered%'",[],|row|row.get(0)).unwrap()>0);db.execute_batch("BEGIN EXCLUSIVE").unwrap();point.store(true,std::sync::atomic::Ordering::SeqCst);
        std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));let existing:String=db.query_row("SELECT sql FROM sqlite_master WHERE name='blackshop_attempts_v1'",[],|row|row.get(0)).unwrap();assert_eq!(existing,sql);for row in original{db.execute("INSERT INTO blackshop_attempts_v1 VALUES (?,?,?,?)",rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}db.execute_batch("COMMIT").unwrap();done.send(()).unwrap();});
    }));
    let run=run_endless2(fixture,EndlessWorld::new(rid,crate::endless2::Mode::Daily),EndlessFault::None).await;wait.recv_timeout(Duration::from_secs(5)).expect("actual native producer/socket SQL window was not reached");assert!(hit.load(std::sync::atomic::Ordering::SeqCst));assert!(resumed.load(std::sync::atomic::Ordering::SeqCst));assert_eq!(run.batch.as_ref().unwrap().results[0].done,usize::from(rid==9));assert_eq!(run.trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),if rid==9{vec![23901,23911]}else{vec![]});
})}
#[path="guildsecret_endless_reverse_tests.rs"]mod guildsecret_reverse;

fn endless_record_packets(rows:&Value)->Vec<Packet>{rows.as_array().unwrap().iter().map(|row|Packet{
    sequence:row["sequence"].as_u64().unwrap(),command:row["command"].as_u64().unwrap()as u16,
    body:serde_json::from_value::<Vec<u8>>(row["body"].clone()).unwrap().into(),data:Some(row["data"].clone()),tail:vec![].into(),
}).collect()}
#[tokio::test]
async fn endless_wave46_real_slow_snapshot_records_native_brackets_and_replay_keeps_nine_second_limit(){
    let fixture=endless2_alias_fixture(endless2_options(),7,None,NOW).await;let raw=fs::read(fixture.source.join("task_params.json")).unwrap();
    let run=run_endless2(fixture,EndlessWorld::new(7,crate::endless2::Mode::Daily),EndlessFault::SlowSnapshot).await;
    let row=&run.batch.as_ref().unwrap().results[0];assert_eq!(row.kind,Kind::Completed,"{}",row.detail);assert_eq!(row.done,1);
    assert_eq!(run.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),vec![23901,23911]);
    let records=endless2_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records.len(),1);assert_eq!(records[0]["state"],"complete");
    let codec=Codec::bundled().unwrap();let role=crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    for (packets,reads) in [(&records[0]["before"]["native"],&records[0]["before"]["reads"]),(&records[0]["known"]["after"],&records[0]["known"]["reads"]) ]{
        let packets=endless_record_packets(packets);let mut reads:Vec<crate::endless2::Read>=serde_json::from_value(reads.clone()).unwrap();
        let commands=reads.iter().map(|r|r.command).collect::<Vec<_>>();assert_eq!(commands.iter().filter(|c|**c==1199).count(),4);
        assert!(commands.windows(4).any(|row|row==[10500,10501,1199,10502]));
        crate::endless2::native_snapshot(codec,&role,&packets,&reads).unwrap();
        if commands.contains(&23900) && !commands.contains(&11025){
            let at=reads.iter().enumerate().skip(1).find(|(_,r)|r.command==1199).unwrap().0;
            let floor=reads[at].floor;
            let mut shifted=reads.clone();
            for r in &mut shifted[at..] {r.floor+=2;r.through+=2;}
            let mut events=packets.clone();
            let insert=events.iter().position(|p|p.sequence>floor).unwrap();
            for p in &mut events[insert..] {p.sequence+=2;}
            let raw=frame(11007,json!({}));
            for i in 0..2 {events.insert(insert+i,Packet{command:11007,sequence:floor+1+i as u64,
                body:raw[6..].to_vec().into(),data:Some(data(11007,json!({}))),tail:vec![].into()});}
            crate::endless2::native_snapshot(codec,&role,&events,&shifted).unwrap();
            let mut foreign=events.clone();foreign[insert]=packets[0].clone();foreign[insert].sequence=floor+1;
            assert!(crate::endless2::native_snapshot(codec,&role,&foreign,&shifted).is_err());
            events.remove(insert);assert!(crate::endless2::native_snapshot(codec,&role,&events,&shifted).is_err());
        }
        let index=reads.iter().position(|r|r.command==10502).unwrap();let previous=reads[..index].iter().rev().find(|r|r.command==1199).unwrap();
        let sample=packets.iter().find(|p|p.sequence==previous.through&&p.command==1199).unwrap().data.as_ref().unwrap()["time"].as_u64().unwrap()as u32;
        let (signed,_)=crate::endless2::outbound(codec,10502,&reads[index].wire,&reads[index].body).unwrap().unwrap();
        let mut changed=crate::codec::frame(1197,&codec.encode(1197,&crate::transport::signing_fields(10502,signed,sample+9)).unwrap()).unwrap();
        changed.extend(crate::codec::frame(10502,&reads[index].body).unwrap());reads[index].wire=changed;
        assert!(crate::endless2::native_snapshot(codec,&role,&packets,&reads).is_err());
    }
    assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),raw);
}
#[tokio::test]
async fn endless_wave46_same_slow_snapshot_external_source_replacement_stops_before_reserve_and_wire(){
    let fixture=endless2_alias_fixture(endless2_options(),7,None,NOW).await;let raw=fs::read(fixture.source.join("task_params.json")).unwrap();
    let mut world=EndlessWorld::new(7,crate::endless2::Mode::Daily);world.slow_source=Some(fixture.source.clone());
    let run=run_endless2(fixture,world,EndlessFault::SlowSnapshotSource).await;
    assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());
    assert!(endless2_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),raw);
}
