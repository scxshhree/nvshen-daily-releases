//! Genuine saved Store/service/Actor/loopback TCP/same SQLite definitions. UNCOMPILED/UNRUN.
use super::*;
use crate::free_rewards::Kind;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Fault{None,MissingAck,LateAck,Rejected,DuplicateAck,WrongNumber,NoCredit,NoState,ChangedCycle,ChangedBid,ChangedEnd,ChangedMaxHp,WrongCombat,NoSettlement,LongBattle,GoldDipRefund,SecondClaimUnknown,
 BadState,DuplicateState,MissingField,PartialState,LateState,SourceAfterAck,RoleAfterAck,DisconnectAfterAck,DayAfterAck,LaterAwardEligibility,WrongPost,LowVitality,VitalityChanged,NoOwnedTeam,UnknownTarget,OpenBossListDrift,OpenLossListDrift,OpenButtonDrift,SilentPrimary,PartialPrimary,BadPrimary,EmptyPrimary,ZeroPower,DuplicateSpecies,IllegalPosition,TeamAfterClaim,ForeignGuild,DuplicateMember}
struct World{rid:u32,now:u32,state:Value,wallet:Value,vitality:u32,guild:Value,members:Value,formation:Value,heroes:Vec<Value>,claims:u32,
 fights:u32,sweeps:u32,opens:u32,battle:bool,read_states:u32,read_vitality:u32,battle_started:Option<Instant>,turn:u16}
impl World{
 fn new(rid:u32)->Self{
  let codec=Codec::bundled().unwrap();let mut wallet=ArenaWorld235::new(1).wallet;wallet["lev"]=json!(120);wallet["gold"]=json!(10000);wallet["red_gold"]=json!(400);wallet["coin"]=json!(50000);wallet["guild"]=json!(100);wallet["brave_symbol"]=json!(10);
  let mut guild=defaults(&codec.schema.recv["13518"]);guild["gid"]=json!(1);guild["gsrv_id"]=json!("ns_300");guild["name"]=json!("NativeGuild");guild["lev"]=json!(10);guild["vitality"]=json!(2000);
  let fields=&codec.schema.recv["13519"].iter().find(|field|field.name=="members").unwrap().fields;let mut member=defaults(fields);member["rid"]=json!(rid);member["srv_id"]=json!("ns_300");member["post"]=json!(1);
  let fields=&codec.schema.recv["11025"].iter().find(|field|field.name=="partners").unwrap().fields;let mut hero=defaults(fields);hero["partner_id"]=json!(1);hero["bid"]=json!(10101);hero["power"]=json!(1000);hero["lev"]=json!(120);hero["star"]=json!(5);
  Self{rid,now:NOW,state:json!({"count":2,"last_buy_time":2,"loss_list":[],"bid":91001,"hp":1000,"max_hp":1000,"end_time":NOW+86400,"count_time":NOW-100,"boss_list":[{"boss_id":91001}],"progress_reward":[],"dps":100,"button":1,"is_reward":1}),
   wallet,vitality:2000,guild,members:json!({"members":[member]}),formation:json!({"type":27,"formation_type":11,"pos_info":[{"pos":1,"id":1}],"hallows_id":0}),heroes:vec![hero],claims:0,fights:0,sweeps:0,opens:0,battle:false,read_states:0,read_vitality:0,battle_started:None,turn:1}
 }
 fn ready(&mut self){self.state["bid"]=json!(0);self.state["hp"]=json!(0);self.state["max_hp"]=json!(0);self.state["end_time"]=json!(0);self.state["dps"]=json!(0);self.state["is_reward"]=json!(0);self.state["progress_reward"]=json!([]);}
 fn role(&self,fault:Fault,changed:bool)->Value{json!({"rid":if fault==Fault::RoleAfterAck&&changed{self.rid+1}else{self.rid},"srv_id":"ns_300","name":"Fixture","lev":120,"gid":1,"gsrv_id":"ns_300"})}
 fn fight_result(&mut self,fault:Fault)->Vec<u8>{self.battle=false;
  if fault!=Fault::NoState{self.state["count"]=json!(self.state["count"].as_u64().unwrap()-1);self.state["hp"]=json!(self.state["hp"].as_u64().unwrap().saturating_sub(100));self.state["dps"]=json!(100);self.state["is_reward"]=json!(1);}
  if fault!=Fault::NoCredit{self.wallet["coin"]=json!(self.wallet["coin"].as_u64().unwrap()+100);}
  frame(26809,json!({"result":1,"reward":[{"bid":1,"num":100}],"hurt_statistics":[]}))
 }
}
#[derive(Default)]struct Trace{commands:Vec<u16>,writes:Vec<(u16,Value)>,controls:Vec<u16>,accepted:Vec<Instant>,settled:Vec<Instant>,ended:Option<Instant>,final_vitality:u32,partial:Vec<u16>}
async fn peer_loop(peer:&mut TcpStream,world:&mut World,fault:Fault,started:Instant,source:&Path)->Trace{
 peer_loop_until(peer,world,fault,started,source,None).await
}
async fn peer_loop_until(peer:&mut TcpStream,world:&mut World,fault:Fault,started:Instant,source:&Path,handoff_bag:Option<&[Value]>)->Trace{
 let mut trace=Trace::default();loop{
  let mut head=[0;4];if tokio::time::timeout(Duration::from_secs(95),peer.read_exact(&mut head)).await.expect("original90/20 battle plus native watchdog").is_err(){break;}
  let size=u32::from_be_bytes(head)as usize;assert!((2..16*1024*1024).contains(&size));let mut body=vec![0;size];let mut have=0;while have<size{match peer.read(&mut body[have..]).await{Ok(0)|Err(_)=>break,Ok(count)=>have+=count}}if have<size{if have>=2{trace.partial.push(u16::from_be_bytes(body[..2].try_into().unwrap()));}break;}
  let command=u16::from_be_bytes(body[..2].try_into().unwrap());if command==1197{continue;}trace.commands.push(command);
  let values=decoded(&Request111{command,body:body[2..].to_vec(),complete:true,signature:needs_signature(command)});let changed=!trace.writes.is_empty();
  let reply=match command{
   1199=>frame(command,json!({"time":world.now+started.elapsed().as_secs()as u32})),
   10300=>{let mut out=frame(10301,world.role(fault,changed));out.extend(frame(10302,world.wallet.clone()));out},
   26800=>{world.read_states+=1;let mut state=world.state.clone();if world.read_states>1{match fault{Fault::OpenBossListDrift=>state["boss_list"]=json!([{"boss_id":91001},{"boss_id":92001}]),Fault::OpenLossListDrift=>state["loss_list"]=json!([{"loss_id":3,"num":1}]),Fault::OpenButtonDrift=>state["button"]=json!(0),_=>{}}}if fault==Fault::BadState{state["count"]=json!(5);}if fault==Fault::UnknownTarget{state["boss_list"]=json!([{"boss_id":92001}]);}
    if fault==Fault::DuplicateState{state["progress_reward"]=json!([{"order":1},{"order":1}]);}
    if fault==Fault::MissingField{let out=codec::frame(command,&[0]).unwrap();if peer.write_all(&out).await.is_err(){break;}continue;}
    let mut out=frame(command,state);if fault==Fault::PartialState{out.truncate(3);}if fault==Fault::LateState{tokio::time::sleep(Duration::from_secs(7)).await;}out},
   26810=>{world.read_vitality+=1;frame(command,json!({"vitality":if fault==Fault::LowVitality{1499}else if fault==Fault::VitalityChanged&&world.read_vitality>1{world.vitality+1}else{world.vitality}}))},
   13518=>{let mut guild=world.guild.clone();if fault==Fault::ForeignGuild{guild["gid"]=json!(2);}frame(command,guild)},
   13519=>{let mut members=world.members.clone();if fault==Fault::WrongPost{members["members"][0]["post"]=json!(3);}if fault==Fault::DuplicateMember{let member=members["members"][0].clone();members["members"].as_array_mut().unwrap().push(member);}frame(command,members)},
   11211=>{assert_eq!(values,json!({"type":27}));let mut form=world.formation.clone();if fault==Fault::NoOwnedTeam||fault==Fault::TeamAfterClaim&&world.claims>0{form["pos_info"][0]["id"]=json!(999);}if fault==Fault::IllegalPosition{form["pos_info"][0]["pos"]=json!(99);}if fault==Fault::DuplicateSpecies{form["pos_info"]=json!([{"pos":1,"id":1},{"pos":2,"id":2}]);}frame(command,form)},
   11025 if fault==Fault::SilentPrimary=>continue,
   11025 if fault==Fault::PartialPrimary=>{let mut bytes=frame(command,json!({"sort_type":0,"num":100,"buy_num":0,"partners":world.heroes}));bytes.pop();peer.write_all(&bytes).await.unwrap();continue;},
   11025 if fault==Fault::BadPrimary=>{peer.write_all(&codec::frame(command,&[0]).unwrap()).await.unwrap();continue;},
   11025=>{let mut heroes=world.heroes.clone();if fault==Fault::EmptyPrimary{heroes.clear();}if fault==Fault::ZeroPower{heroes[0]["power"]=json!(0);}if fault==Fault::DuplicateSpecies{let mut duplicate=heroes[0].clone();duplicate["partner_id"]=json!(2);heroes.push(duplicate);}frame(command,json!({"sort_type":0,"num":100,"buy_num":0,"partners":heroes}))},
   11000=>{assert_eq!(fault,Fault::SilentPrimary,"a complete or invalid primary never falls back");
    // The fallback packet has its own, wider partner row schema. Populate that
    // schema before the original frame helper checks its exact wire roundtrip.
    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["11000"].iter().find(|field|field.name=="partners").unwrap().fields;
    let heroes=world.heroes.iter().map(|hero|{let mut row=defaults(fields);for field in fields{if let Some(value)=hero.get(&field.name){row[&field.name]=value.clone();}}row}).collect::<Vec<_>>();
    frame(command,json!({"sort_type":0,"num":100,"buy_num":0,"partners":heroes}))},
   20030=>frame(command,json!({"is_in_combat":u8::from(world.battle)})),
   10500..=10503=>frame(command,json!({"volume":100,"open_times":0,"item_list":if command==10500{handoff_bag.unwrap_or_default()}else{&[]}})),
   26801|26802|26804|26805=>{
    trace.writes.push((command,values.clone()));if fault==Fault::SourceAfterAck{equal_replace(&source.join("task_params.json"));}
    if fault==Fault::MissingAck||fault==Fault::SecondClaimUnknown&&command==26804&&world.claims==1{continue;}
    if fault==Fault::LateAck{tokio::time::sleep(Duration::from_secs(7)).await;}
    if fault==Fault::Rejected{let ack=if command==26804{frame(command,json!({"flag":0,"msg":"rejected","number":values["number"]}))}else{frame(command,json!({"flag":0,"msg":"rejected"}))};if peer.write_all(&ack).await.is_err(){break;}continue;}
    let mut ack=match command{
     26801=>{world.opens+=1;if fault!=Fault::NoState{world.state["bid"]=values["boss_id"].clone();world.state["hp"]=json!(1000);world.state["max_hp"]=json!(1000);world.state["end_time"]=json!(world.now+started.elapsed().as_secs()as u32+86400);world.state["count_time"]=json!(world.now);world.state["count"]=json!(2);world.state["dps"]=json!(0);world.state["is_reward"]=json!(0);world.state["progress_reward"]=json!([]);}
      if fault!=Fault::NoCredit{world.vitality-=1500;}frame(command,json!({"flag":1,"msg":""}))},
     26804=>{world.claims+=1;let number=values["number"].as_u64().unwrap()as u32;
      if fault!=Fault::NoState{world.state["progress_reward"].as_array_mut().unwrap().push(json!({"order":number}));}
      if fault==Fault::LaterAwardEligibility{world.state["hp"]=json!(0);}
      if fault!=Fault::NoCredit{let rules=crate::guildsecret::Rules::bundled().unwrap();let award=rules.bosses[&world.state["bid"].as_u64().unwrap().to_string()].rewards.iter().find(|award|award.number==number).unwrap();
       for(label,count)in &award.reward{let key=if *label==36{"brave_symbol"}else{"guild"};world.wallet[key]=json!(world.wallet[key].as_u64().unwrap()+u64::from(*count));}}
      frame(command,json!({"flag":1,"msg":"","number":if fault==Fault::WrongNumber{99}else{number}}))},
     26805=>{world.sweeps+=1;if fault!=Fault::NoState{world.state["count"]=json!(world.state["count"].as_u64().unwrap()-1);world.state["hp"]=json!(world.state["hp"].as_u64().unwrap().saturating_sub(100));}frame(command,json!({"flag":1,"msg":""}))},
     26802=>{world.fights+=1;world.battle=true;world.battle_started=Some(Instant::now());trace.accepted.push(world.battle_started.unwrap());let mut out=frame(command,json!({"flag":1,"msg":"","combat_type":if fault==Fault::WrongCombat{111}else{34}}));
      let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["20013"].iter().find(|field|field.name=="objects").unwrap().fields;let mut object=defaults(fields);object["group"]=json!(1);object["owner_id"]=json!(world.rid);object["owner_srv_id"]=json!("ns_300");object["object_id"]=json!(1);
      out.extend(frame(20013,json!({"combat_type":34,"objects":[object]})));out},_=>unreachable!()};
    if fault==Fault::DuplicateAck{ack.extend(ack.clone());}if fault==Fault::ChangedCycle{world.state["count_time"]=json!(world.state["count_time"].as_u64().unwrap()+1);}
    if fault==Fault::ChangedBid{world.state["bid"]=json!(92001);}if fault==Fault::ChangedEnd{world.state["end_time"]=json!(world.state["end_time"].as_u64().unwrap()+1);}if fault==Fault::ChangedMaxHp{world.state["max_hp"]=json!(1001);}
    if fault==Fault::GoldDipRefund{ack.extend(frame(10305,json!({"assets":[{"label":3,"val":9999}]})));ack.extend(frame(10305,json!({"assets":[{"label":3,"val":10000}]})));}ack
   },
   20028|20001=>{trace.controls.push(command);let mut out=frame(command,json!({"code":1,"msg":""}));out.extend(frame(20002,json!({"combat_type":34,"action_count":1})));out},
   20019=>{trace.controls.push(command);frame(20004,json!({"combat_type":34,"action_count":world.turn}))},
   20005=>{trace.controls.push(command);if fault==Fault::NoSettlement{continue;}
    if fault==Fault::LongBattle&&world.battle_started.unwrap().elapsed()<Duration::from_secs(50){tokio::time::sleep(Duration::from_secs(2)).await;world.turn+=1;frame(20002,json!({"combat_type":34,"action_count":world.turn}))}
    else{trace.settled.push(Instant::now());world.fight_result(fault)}},
   26803|11212|20062|26806|26807|26808=>panic!("Guildsecret sent forbidden purchase/team/exit/other flow {command}"),
   _=>panic!("unowned Guildsecret command {command}"),
  };if peer.write_all(&reply).await.is_err(){break;}
  if handoff_bag.is_some() && world.claims == 1 && world.sweeps == 1
      && trace.commands.ends_with(&[10300,1199,26800,26810]) {break;}
  if matches!(command,26801|26802|26804|26805){if fault==Fault::DisconnectAfterAck{let _=peer.shutdown().await;break;}if fault==Fault::DayAfterAck{world.now=world.now.saturating_add(86400);}}
 }trace.ended=Some(Instant::now());trace.final_vitality=world.vitality;trace
}
fn options()->Value{json!({"start":false,"challenge":false,"claim":true,"sweep":true,"pursue":false,"max_actions":2,"boss_id":0,"allow_guild_spend":false,"dry_run":false})}
async fn fixture(value:Value,rid:u32,shared:Option<PathBuf>,epoch:u32)->Fixture{fixture_alias(value,rid,shared,epoch,"recruit71").await}
async fn fixture_alias(value:Value,rid:u32,shared:Option<PathBuf>,epoch:u32,account:&str)->Fixture{fixture_tasks(json!({"guildsecret":value}),rid,shared,epoch,account,"legacy").await}
async fn fixture_tasks(params:Value,rid:u32,shared:Option<PathBuf>,epoch:u32,account:&str,source_name:&str)->Fixture{
 let root=if source_name=="legacy"{tempfile::tempdir().unwrap()}else{tempfile::Builder::new().prefix("公会 秘境 % ").tempdir().unwrap()};let source=shared.unwrap_or_else(||root.path().join(source_name));
 if !source.exists(){fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&params).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();}
 let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();
 let directory=root.path().join("accounts");fs::create_dir(&directory).unwrap();let accounts=directory.join("accounts.protected");let store=AccountStore::new(accounts.clone());
 let mut row=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);row.binding=Some(Binding{rid,server_id:"ns_300".into(),name:"Fixture".into()});
 let mut saved=store.add(None,row).unwrap();if account!="recruit71"{let mut alias=NewAccount::temporary(account.into(),"synthetic-alias-password".into(),Channel::Gjx);alias.binding=Some(Binding{rid,server_id:"ns_300".into(),name:"Fixture".into()});saved=store.add(saved.revision.as_deref(),alias).unwrap();}let id=saved.accounts.last().unwrap().id.clone();let selection=store.select_batch(saved.revision.as_deref(),&[id.clone()]).unwrap();let guard=selection.guard_for(&id).unwrap().unwrap();
 let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
 let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,epoch).await;actor.heartbeat_interval=Duration::from_secs(600);
 let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
 let role=crate::login::gateway::Role{rid,server_id:"ns_300".into(),name:"Fixture".into(),level:120};let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
 let authority=if account=="recruit71"{authority}else{authority.festivalclaim_fixture_account(&root.path().join("leases"),account).await};
 Fixture{root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}
struct Run{batch:Result<crate::tasks::Batch,String>,trace:Trace,root:tempfile::TempDir,source:PathBuf,settings:Store}
async fn reopen_fixture(run:Run,rid:u32,epoch:u32)->Fixture{
 let Run{root,source,settings,..}=run;let accounts=root.path().join("accounts").join("accounts.protected");
 let store=AccountStore::new(accounts.clone());let saved=store.snapshot().unwrap();let id=saved.accounts[0].id.clone();let selection=store.select_batch(saved.revision.as_deref(),&[id.clone()]).unwrap();let guard=selection.guard_for(&id).unwrap().unwrap();
 let snapshot=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,snapshot.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
 let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,epoch).await;actor.heartbeat_interval=Duration::from_secs(600);let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
 let role=crate::login::gateway::Role{rid,server_id:"ns_300".into(),name:"Fixture".into(),level:120};let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
 Fixture{root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}
#[inline(never)]fn execute(f:Fixture,world:World,fault:Fault)->std::pin::Pin<Box<dyn std::future::Future<Output=Run>>>{Box::pin(run_inner_mode(f,world,fault,false))}
async fn run_inner_mode(f:Fixture,mut world:World,fault:Fault,prepared:bool)->Run{
 let Fixture{root,source,accounts:_,settings,authority,actor,peer,native_started}=f;
 let(service,execution,http)=authority.arena315_into_service().await;if prepared{http.repeat_first_pending_for_fixture(1);}let mut peer=peer.unwrap();let rid=world.rid;
 let caller=async{assert!(service.run_tasks(vec!["guildsecret".into()],7,rid,"ns_300".into(),execution.reward_admission().clone()).await.is_err());
  let result=if prepared{service.run_prepared_tasks(vec!["guildsecret".into()],7,rid,"ns_300".into(),execution).await}else{service.run_admitted_tasks(vec!["guildsecret".into()],7,rid,"ns_300".into(),execution).await};service.disconnect().await;result};
 let(batch,(),trace)=tokio::join!(caller,actor.unwrap().run(),peer_loop(&mut peer,&mut world,fault,native_started,&source));assert_eq!(http.completed().0,0);
 Run{batch,trace,root,source,settings}
}
fn rows(path:&Path)->Vec<Value>{if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
 let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='guildsecret_attempts_v1')",[],|r|r.get(0)).unwrap();if !exists{return vec![];}
 let mut query=db.prepare("SELECT record_json FROM guildsecret_attempts_v1 ORDER BY rowid").unwrap();let rows=query.query_map([],|r|r.get::<_,String>(0)).unwrap().map(|raw|serde_json::from_str(&raw.unwrap()).unwrap()).collect();rows}

pub(in crate::transport) async fn lobby_guildsecret_peer(
    peer: &mut TcpStream, started: Instant, source: &Path, rid: u32, now: u32, wallet: Value, bag: &[Value],
) -> Value {
    let mut world = World::new(rid);
    world.now = now;
    world.state["end_time"] = json!(now + 86400);
    world.state["count_time"] = json!(now - 100);
    world.state["hp"] = json!(700);
    world.wallet.as_object_mut().unwrap().extend(wallet.as_object().unwrap().clone());
    let trace = peer_loop_until(peer, &mut world, Fault::None, started, source, Some(bag)).await;
    assert_eq!(trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(), [26805, 26804]);
    assert!(trace.commands.ends_with(&[10300,1199,26800,26810]), "{:?}", trace.commands);
    assert_eq!(trace.final_vitality, 2000);
    world.wallet
}

pub(in crate::transport) fn assert_lobby_guildsecret_receipts(path: &Path) {
    let rows = rows(path);
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row["state"] == "complete" && row["before"]["plan"]["cost"] == 0));
}

const LOCAL_ACCOUNTS: [&str; 2] = ["guild-local-primary", "guild-local-alias"];

fn guildsecret_local_workspace(params: Value) -> (tempfile::TempDir,PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let settings = Store::new(root.path().join("settings.protected"));
    let saved = settings.create_local_workspace(None).unwrap();
    settings.save_task(saved.revision.as_deref(), "guildsecret", params).unwrap();
    let source = settings.legacy_source().unwrap().unwrap();
    let accounts = AccountStore::new(root.path().join("accounts.protected"));
    let mut revision = None;
    for name in LOCAL_ACCOUNTS {
        let mut row = NewAccount::temporary(name.into(), "synthetic-password".into(), Channel::Gjx);
        row.binding = Some(Binding { rid:7, server_id:"ns_300".into(), name:"Fixture".into() });
        revision = accounts.add(revision.as_deref(), row).unwrap().revision;
    }
    (root,source)
}

#[inline(never)]
fn run_guildsecret_local<'a>(
    root: &'a Path, source: &'a Path, name: &'static str, world: World, fault: Fault,
) -> std::pin::Pin<Box<dyn std::future::Future<Output=(Result<crate::tasks::Batch,String>,Trace)> + 'a>> {
    run_guildsecret_local_scoped(root,source,name,world,fault,false)
}

#[inline(never)]
fn run_guildsecret_local_scoped<'a>(
    root: &'a Path, source: &'a Path, name: &'static str, mut world: World, fault: Fault, confirm_open:bool,
) -> std::pin::Pin<Box<dyn std::future::Future<Output=(Result<crate::tasks::Batch,String>,Trace)> + 'a>> {
    Box::pin(async move {
        let _entry = crate::tasks::recruit_entry180_fixture::GuildsecretEntry::enter();
        let settings = Store::new(root.join("settings.protected"));
        let accounts = AccountStore::new(root.join("accounts.protected"));
        let saved = settings.snapshot().unwrap();
        let library = accounts.snapshot().unwrap();
        let id = library.accounts.iter().find(|row| row.account == name).unwrap().id.clone();
        let selection = accounts.select_batch(library.revision.as_deref(), &[id.clone()]).unwrap();
        let guard = selection.guard_for(&id).unwrap().unwrap();
        let execution = ExecutionAdmission::load(&settings, saved.revision.as_deref(), &root.join("free-rewards-v1.sqlite3"))
            .unwrap();
        let execution=if confirm_open {
            execution.for_confirmed_guildsecret_open(91001,1500).unwrap()
        } else { execution.for_daily_dungeon_lobby() };
        let (session,mut actor,mut peer,scope,_) = crate::transport::close_diagnostic_tests::seeded_actor274(world.rid,world.now).await;
        actor.heartbeat_interval = Duration::from_secs(600);
        let started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
        let clock = actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
        let role = crate::login::gateway::Role { rid:world.rid,server_id:"ns_300".into(),name:"Fixture".into(),level:120 };
        let authority = Authority::selected_account274(&root.join("leases"),session,scope,clock,
            Constraints::role_day(),execution,guard,Purpose::Manual,role,name).await;
        let (service,execution,http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let rid = world.rid;
        let caller = async {
            let result = service.run_prepared_tasks(vec!["guildsecret".into()],7,rid,"ns_300".into(),execution).await;
            service.disconnect().await;
            result
        };
        let actor = tokio::spawn(actor.run());
        let (batch,closed,trace) = tokio::join!(Box::pin(caller),actor,Box::pin(peer_loop(&mut peer,&mut world,fault,started,source)));
        closed.unwrap();
        assert_eq!(http.completed().0, 0);
        (batch,trace)
    })
}

#[tokio::test]
async fn guildsecret_local_workspace_confirms_sweep_and_claim_without_currency_debit() {
    let (root,source) = guildsecret_local_workspace(json!({"challenge":true,"max_actions":1}));
    let settings = fs::read(root.path().join("settings.protected")).unwrap();
    let accounts = fs::read(root.path().join("accounts.protected")).unwrap();
    let mut world = World::new(7);
    world.state["hp"] = json!(700);
    let (batch,trace) = run_guildsecret_local(root.path(),&source,LOCAL_ACCOUNTS[0],world,Fault::None).await;
    let batch = batch.unwrap();
    let result = &batch.results[0];
    assert_eq!(result.kind,Kind::Completed,"{}",result.detail);
    assert_eq!(result.done,2);
    assert_eq!(trace.writes.iter().map(|(command,_)| *command).collect::<Vec<_>>(),[26805,26804]);
    assert_eq!(trace.final_vitality,2000);
    let journal = source.join("diamond_spending.sqlite3");
    let persisted = rows(&journal);
    assert_eq!(persisted.len(),2);
    assert!(persisted.iter().all(|row|row["state"]=="complete"&&row["before"]["schema"]==2&&row["before"]["derived"].is_null()&&row["before"]["plan"]["cost"]==0));
    let db = Connection::open_with_flags(&journal,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|r|r.get(0)).unwrap(),0);
    assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),settings);
    assert_eq!(fs::read(root.path().join("accounts.protected")).unwrap(),accounts);
    assert!(!source.join("task_params.json").exists());
}

#[tokio::test]
async fn guildsecret_local_workspace_fights_with_saved_team_when_sweep_is_off() {
    let (root,source) = guildsecret_local_workspace(json!({"challenge":true,"sweep":false,"claim":false,"max_actions":1}));
    let (batch,trace) = run_guildsecret_local(root.path(),&source,LOCAL_ACCOUNTS[0],World::new(7),Fault::None).await;
    let batch = batch.unwrap();
    assert_eq!(batch.results[0].kind,Kind::Completed,"{}",batch.results[0].detail);
    assert_eq!(batch.results[0].done,1);
    assert_eq!(trace.writes.iter().map(|(command,_)| *command).collect::<Vec<_>>(),[26802]);
    assert_eq!(trace.final_vitality,2000);
    let persisted = rows(&source.join("diamond_spending.sqlite3"));
    assert_eq!(persisted.len(),1);
    assert_eq!(persisted[0]["state"],"complete");
    assert_eq!(persisted[0]["known"]["facts"]["fights"],1);
    assert_eq!(persisted[0]["known"]["facts"]["sharedVitalitySpent"],0);
}

#[tokio::test]
async fn guildsecret_local_workspace_same_role_alias_cannot_replay_unknown_sweep() {
    let (root,source) = guildsecret_local_workspace(json!({"challenge":true,"claim":false,"max_actions":1}));
    let (first,trace) = run_guildsecret_local(root.path(),&source,LOCAL_ACCOUNTS[0],World::new(7),Fault::MissingAck).await;
    assert_eq!(first.unwrap().results[0].kind,Kind::Pending);
    assert_eq!(trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),[26805]);
    let path = source.join("diamond_spending.sqlite3");
    let original = rows(&path);
    assert_eq!(original.len(),1);
    assert_eq!(original[0]["state"],"wire_entered");
    let mut world = World::new(7);
    world.now = NOW+86400;
    let (retry,trace) = run_guildsecret_local(root.path(),&source,LOCAL_ACCOUNTS[1],world,Fault::None).await;
    assert_eq!(retry.unwrap().results[0].kind,Kind::Pending);
    assert!(trace.commands.is_empty());
    assert_eq!(rows(&path),original);
}

#[tokio::test]
async fn guildsecret_local_workspace_does_not_spend_shared_guild_activity() {
    let (root,source) = guildsecret_local_workspace(json!({"start":true,"boss_id":91001,"allow_guild_spend":true,"challenge":true,"claim":false,"max_actions":1}));
    let mut world = World::new(7);
    world.ready();
    let (batch,trace) = run_guildsecret_local(root.path(),&source,LOCAL_ACCOUNTS[0],world,Fault::None).await;
    assert_eq!(batch.unwrap().results[0].done,0);
    assert!(trace.writes.is_empty());
    assert_eq!(trace.final_vitality,2000);
    let journal=source.join("diamond_spending.sqlite3");
    assert!(rows(&journal).is_empty());
    let (batch,trace) = run_guildsecret_local(root.path(),&source,LOCAL_ACCOUNTS[0],World::new(7),Fault::None).await;
    assert_eq!(batch.unwrap().results[0].kind,Kind::Completed);
    assert_eq!(trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),[26805]);
    assert_eq!(trace.final_vitality,2000);
}

#[tokio::test]
async fn guildsecret_local_workspace_confirmed_open_checks_officer_and_preserves_unknown() {
    for (fault,kind) in [(Fault::None,Kind::Completed),(Fault::WrongPost,Kind::Failed),
        (Fault::DisconnectAfterAck,Kind::Pending)] {
        let (root,source)=guildsecret_local_workspace(json!({"start":true,"boss_id":91001,"allow_guild_spend":true,"claim":false}));
        let paths=[root.path().join("settings.protected"),root.path().join("accounts.protected"),source.join("unattended.lock")];
        let original=paths.each_ref().map(|path|fs::read(path).unwrap());
        let mut world=World::new(7);
        world.ready();
        let (batch,trace)=run_guildsecret_local_scoped(root.path(),&source,LOCAL_ACCOUNTS[0],world,fault,true).await;
        let batch=batch.unwrap();
        assert_eq!(batch.results[0].kind,kind,"{}",batch.results[0].detail);
        let journal=source.join("diamond_spending.sqlite3");
        let records=rows(&journal);
        if fault==Fault::WrongPost {
            assert!(trace.writes.is_empty() && records.is_empty());
            assert_eq!(trace.final_vitality,2000);
        } else {
            assert_eq!(trace.writes,[(26801,json!({"boss_id":91001}))]);
            assert_eq!(trace.final_vitality,500);
            assert_eq!(records.len(),1);
            let db=Connection::open_with_flags(&journal,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap(),0);
            drop(db);
            if fault==Fault::None {
                assert_eq!(records[0]["state"],"complete");
                assert_eq!(records[0]["known"]["facts"]["sharedVitalitySpent"],1500);
            } else {
                assert_ne!(records[0]["state"],"complete");
                let mut world=World::new(7);
                world.now=NOW+86400;
                world.ready();
                let (batch,trace)=run_guildsecret_local_scoped(root.path(),&source,LOCAL_ACCOUNTS[1],world,Fault::None,true).await;
                assert_eq!(batch.unwrap().results[0].kind,Kind::Pending);
                assert!(trace.commands.is_empty());
                assert_eq!(rows(&journal),records);
            }
        }
        assert_eq!(paths.each_ref().map(|path|fs::read(path).unwrap()),original);
    }
}

fn no_mutation(run:&Run){assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(run.trace.controls.is_empty());assert!(rows(&run.source.join("diamond_spending.sqlite3")).is_empty());}
#[tokio::test]
async fn guildsecret_saved_query_preview_never_opens_challenges_buys_or_changes_unknown_keys(){
 for dry in[false,true]{let mut value=options();value["claim"]=json!(false);value["dry_run"]=json!(dry);value["future"]=json!({"false":false,"zero":0,"empty":[],"raw":"keep"});
  let f=fixture(value,7,None,NOW).await;let original=fs::read(f.source.join("task_params.json")).unwrap();let protected=fs::read(f.root.path().join("settings.protected")).unwrap();
  let run=execute(f,World::new(7),Fault::None).await;no_mutation(&run);if dry{assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Skipped);}assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),original);assert_eq!(fs::read(run.root.path().join("settings.protected")).unwrap(),protected);
  assert!(!run.trace.commands.iter().any(|command|[26801,26802,26803,26804,26805,11212].contains(command)));}
}
#[tokio::test]
async fn guildsecret_three_original_stage_awards_keep_order_and_independent_currency_credit(){
 let mut world=World::new(7);world.state["hp"]=json!(0);let run=execute(fixture(options(),7,None,NOW).await,world,Fault::None).await;
 assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);assert_eq!(run.batch.as_ref().unwrap().results[0].done,3);
 assert_eq!(run.trace.writes.iter().map(|(command,value)|(*command,value["number"].clone())).collect::<Vec<_>>(),vec![(26804,json!(1)),(26804,json!(2)),(26804,json!(3))]);
 let records=rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records.len(),3);assert!(records.iter().all(|row|row["state"]=="complete"));assert_ne!(records[0]["before"]["attempt"],records[1]["before"]["attempt"]);
}
#[tokio::test]
async fn guildsecret_native_exact_thresholds_601_600_300_zero_keep_original_eligibility(){
 for(hp,expected)in[(601,0),(600,1),(300,2),(0,3)]{let mut world=World::new(7);world.state["hp"]=json!(hp);let run=execute(fixture(options(),7,None,NOW).await,world,Fault::None).await;
  assert_eq!(run.batch.as_ref().unwrap().results[0].done,expected);assert_eq!(run.trace.writes.len(),expected);}
}
#[tokio::test]
async fn guildsecret_sweeps_only_existing_count_and_saved_damage_without_purchase_or_team_write(){
 let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);let run=execute(fixture(value,7,None,NOW).await,World::new(7),Fault::None).await;
 assert_eq!(run.batch.as_ref().unwrap().results[0].done,2);assert_eq!(run.trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),vec![26805,26805]);assert!(run.trace.controls.is_empty());assert!(!run.trace.commands.contains(&26803));assert!(!run.trace.commands.contains(&11212));
 assert!(rows(&run.source.join("diamond_spending.sqlite3")).iter().all(|row|row["state"]=="complete"&&row["known"]["facts"]["sweeps"]==1));
}
#[tokio::test]
async fn guildsecret_actual_saved_team_fight_requires_fresh26809_count_idle_and_reward_credit(){
 for(dps,sweep)in[(0,true),(100,false)]{let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);value["max_actions"]=json!(1);value["sweep"]=json!(sweep);let mut world=World::new(7);world.state["dps"]=json!(dps);
 let run=execute(fixture(value,7,None,NOW).await,world,Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);
 assert_eq!(run.trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),vec![26802]);assert_eq!(run.trace.controls,vec![20028,20019,20005]);
 let record=&rows(&run.source.join("diamond_spending.sqlite3"))[0];assert_eq!(record["state"],"complete");assert_eq!(record["known"]["facts"]["fights"],1);assert_eq!(record["known"]["facts"]["rewards"]["1"],100);
 }
}
#[tokio::test]
async fn guildsecret_explicit_selected_officer_open_requires_exact_shared1500_and_new_cycle(){
 let mut value=options();value["claim"]=json!(false);value["start"]=json!(true);value["boss_id"]=json!(91001);value["allow_guild_spend"]=json!(true);let mut world=World::new(7);world.ready();
 let run=execute(fixture(value,7,None,NOW).await,world,Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes,vec![(26801,json!({"boss_id":91001}))]);
 let record=&rows(&run.source.join("diamond_spending.sqlite3"))[0];assert_eq!(record["state"],"complete");assert_eq!(record["known"]["facts"]["sharedVitalitySpent"],1500);assert_eq!(record["known"]["facts"]["after"]["vitality"],500);
}
#[tokio::test]
async fn guildsecret_open_missing_explicit_permission_or_invalid_officer_vitality_selection_never_writes(){
 for mode in 0..7{let mut value=options();value["claim"]=json!(false);value["start"]=json!(true);value["boss_id"]=json!(91001);value["allow_guild_spend"]=json!(true);
  if mode==0{value["boss_id"]=json!(0);}if mode==1{value["allow_guild_spend"]=json!(false);}let fault=match mode{2=>Fault::WrongPost,3=>Fault::LowVitality,4=>Fault::UnknownTarget,5=>Fault::VitalityChanged,_=>Fault::None};
  let mut world=World::new(7);world.ready();if mode==6{world.state["bid"]=json!(91001);world.state["max_hp"]=json!(1000);world.state["end_time"]=json!(NOW-1);}
  let run=execute(fixture(value,7,None,NOW).await,world,fault).await;no_mutation(&run);}
}
#[tokio::test]
async fn guildsecret_malformed_partial_or_late_state_never_becomes_empty_success_or_attempt(){
 for fault in[Fault::BadState,Fault::DuplicateState,Fault::MissingField,Fault::PartialState,Fault::LateState]{let run=execute(fixture(options(),7,None,NOW).await,World::new(7),fault).await;no_mutation(&run);assert_ne!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);}
}
#[tokio::test]
async fn guildsecret_stage_ack_only_wrong_number_duplicate_and_missing_credit_remain_unknown(){
 for fault in[Fault::MissingAck,Fault::DuplicateAck,Fault::WrongNumber,Fault::NoCredit,Fault::NoState,Fault::ChangedCycle,Fault::ChangedBid,Fault::ChangedEnd,Fault::ChangedMaxHp,Fault::GoldDipRefund]{let mut world=World::new(7);world.state["hp"]=json!(0);
  let run=execute(fixture(options(),7,None,NOW).await,world,fault).await;assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Pending);assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.writes.len(),1);assert_ne!(rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");}
}
#[tokio::test]
async fn guildsecret_fight_ack_without_settlement_count_credit_or_owned_team_never_confirms(){
 for fault in[Fault::WrongCombat,Fault::NoSettlement,Fault::NoState,Fault::NoCredit,Fault::NoOwnedTeam]{let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);value["max_actions"]=json!(1);let mut world=World::new(7);world.state["dps"]=json!(0);
  let run=execute(fixture(value,7,None,NOW).await,world,fault).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);if fault==Fault::NoOwnedTeam{no_mutation(&run);}else{assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);if fault==Fault::NoSettlement{let elapsed=run.trace.ended.unwrap().duration_since(run.trace.accepted[0]);assert!(elapsed>=Duration::from_secs(20));assert!(elapsed<Duration::from_secs(90));}}}
}
#[tokio::test]
async fn guildsecret_confirmed_first_stage_survives_second_missing_ack_with_distinct_owner(){
 let mut world=World::new(7);world.state["hp"]=json!(0);let run=execute(fixture(options(),7,None,NOW).await,world,Fault::SecondClaimUnknown).await;
 assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Pending);assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);let records=rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records.len(),2);assert_eq!(records[0]["state"],"complete");assert_ne!(records[1]["state"],"complete");assert_ne!(records[0]["before"]["attempt"],records[1]["before"]["attempt"]);
}
#[tokio::test]
async fn guildsecret_unknown_survives_restart_new_day_source_switch_update_and_alias(){
 let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);let run=execute(fixture(value.clone(),7,None,NOW).await,World::new(7),Fault::MissingAck).await;
 let path=run.source.join("diamond_spending.sqlite3");let original=rows(&path);let alias=crate::spending::identity("another-native-alias","gjx",7,"ns_300").unwrap();assert!(crate::economic::Journal::for_role(&path,&alias,7,"ns_300").unwrap().guildsecret_pending().unwrap());
 assert!(run.settings.guildboss_replacement_guard().is_err());let replacement=run.root.path().join("replacement");fs::create_dir(&replacement).unwrap();fs::write(replacement.join("task_params.json"),b"{}").unwrap();assert!(run.settings.import_folder(run.settings.snapshot().unwrap().revision.as_deref(),&replacement).is_err());
 let mut world=World::new(7);world.now=NOW+86400;let retry=execute(reopen_fixture(run,7,NOW+86400).await,world,Fault::None).await;assert_eq!(retry.batch.as_ref().unwrap().results[0].kind,Kind::Pending);assert!(retry.trace.commands.is_empty());assert!(retry.trace.writes.is_empty());assert_eq!(rows(&path),original);
}
#[tokio::test]
async fn guildsecret_actual_cancel_before_reserve_and_after_handoff_preserve_not_sent_semantics(){
 for point in["before-journal-create","after-handed","wire-sql"]{crate::transport::guildsecret_native::set_test_hook(point,Box::new(|cancel|cancel.cancel()));let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);
  let run=execute(fixture(value,7,None,NOW).await,World::new(7),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());let records=rows(&run.source.join("diamond_spending.sqlite3"));if point=="before-journal-create"{assert!(records.is_empty());}else{assert_eq!(records.len(),1);assert_eq!(records[0]["state"],"not_sent");}}
}
#[tokio::test]
async fn guildsecret_source_or_role_after_real_ack_retains_unknown_and_never_replays(){
 for fault in[Fault::SourceAfterAck,Fault::RoleAfterAck]{let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);let run=execute(fixture(value,7,None,NOW).await,World::new(7),fault).await;
  assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Pending);assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.writes.len(),1);assert_ne!(rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");}
}

#[tokio::test]
async fn guildsecret_real_prepared_saved_entry_keeps_original_params_and_confirms_one_participation(){
 let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);value["max_actions"]=json!(1);value["future"]=json!({"false":false,"zero":0});
 let f=fixture(value,7,None,NOW).await;let params=fs::read(f.source.join("task_params.json")).unwrap();let run=Box::pin(run_inner_mode(f,World::new(7),Fault::None,true)).await;
 assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),vec![26805]);assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),params);
}
#[tokio::test]
async fn guildsecret_late_ack_and_unconfirmed_open_or_sweep_never_become_completion(){
 for(mode,fault)in[(0,Fault::LateAck),(0,Fault::NoState),(1,Fault::NoCredit),(1,Fault::NoState)]{
  let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(mode==0);value["start"]=json!(mode==1);value["max_actions"]=json!(1);value["boss_id"]=json!(if mode==1{91001}else{0});value["allow_guild_spend"]=json!(mode==1);
  let mut world=World::new(7);if mode==1{world.ready();}let run=execute(fixture(value,7,None,NOW).await,world,fault).await;
  assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Pending);assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.writes.len(),1);assert_ne!(rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");
 }
}
#[tokio::test]
async fn guildsecret_explicit_rejection_requires_independent_unchanged_snapshot_and_stops_once(){
 let mut world=World::new(7);world.state["hp"]=json!(0);let run=execute(fixture(options(),7,None,NOW).await,world,Fault::Rejected).await;
 assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Failed);assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.writes.len(),1);assert!(run.trace.controls.is_empty());let records=rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records.len(),1);assert_eq!(records[0]["state"],"complete");assert_eq!(records[0]["known"]["facts"]["rejected"],true);
}

#[tokio::test]
async fn guildsecret_original_available_award_pool_does_not_expand_after_other_damage_during_same_claim_loop(){
 let mut world=World::new(7);world.state["hp"]=json!(600);let run=execute(fixture(options(),7,None,NOW).await,world,Fault::LaterAwardEligibility).await;
 assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);
 assert_eq!(run.trace.writes,vec![(26804,json!({"boss_id":91001,"number":3}))]);assert_eq!(rows(&run.source.join("diamond_spending.sqlite3")).len(),1);
}
#[tokio::test]
async fn guildsecret_real_socket_end_or_native_day_change_after_ack_keeps_unknown_not_completion(){
 for fault in[Fault::DisconnectAfterAck,Fault::DayAfterAck]{let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);value["max_actions"]=json!(1);
  let run=execute(fixture(value,7,None,NOW).await,World::new(7),fault).await;assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Pending);assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.writes.len(),1);assert_ne!(rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");}
}

#[tokio::test]
async fn guildsecret_zero_marker_claimed_pool_zero_max_and_explicit_pursue_keep_original_policy(){
 for mode in 0..3{let mut value=options();let mut world=World::new(7);world.state["hp"]=json!(0);
  match mode{0=>world.state["is_reward"]=json!(0),1=>world.state["progress_reward"]=json!([{"order":1},{"order":2},{"order":3}]),_=>{value["claim"]=json!(false);value["challenge"]=json!(true);value["max_actions"]=json!(0);}}
  let run=execute(fixture(value,7,None,NOW).await,world,Fault::None).await;no_mutation(&run);
 }
 for pursue in[false,true]{let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);value["max_actions"]=json!(1);value["pursue"]=json!(pursue);let mut world=World::new(7);world.state["hp"]=json!(0);
  let run=execute(fixture(value,7,None,NOW).await,world,Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,usize::from(pursue));assert!(!run.trace.commands.contains(&26803));
  if pursue{assert_eq!(run.trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),vec![26805]);}else{no_mutation(&run);}
 }
}
#[tokio::test]
async fn guildsecret_one_saved_open_then_fight_then_sweep_counts_three_distinct_confirmed_actions(){
 let mut value=options();value["claim"]=json!(false);value["start"]=json!(true);value["allow_guild_spend"]=json!(true);value["boss_id"]=json!(91001);value["challenge"]=json!(true);value["max_actions"]=json!(2);let mut world=World::new(7);world.ready();
 let run=execute(fixture(value,7,None,NOW).await,world,Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);assert_eq!(run.batch.as_ref().unwrap().results[0].done,3);
 assert_eq!(run.trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),vec![26801,26802,26805]);assert_eq!(run.trace.controls,vec![20028,20019,20005]);let records=rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records.len(),3);assert!(records.iter().all(|row|row["state"]=="complete"));
 assert_eq!(records[0]["known"]["facts"]["opens"],1);assert_eq!(records[1]["known"]["facts"]["fights"],1);assert_eq!(records[2]["known"]["facts"]["sweeps"],1);
}
#[tokio::test]
async fn guildsecret_actual_50_second_fight_refreshes_original_clock_and_progress_without_extending90(){
 let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);value["max_actions"]=json!(1);value["sweep"]=json!(false);let mut world=World::new(7);world.state["dps"]=json!(0);
 let run=execute(fixture(value,7,None,NOW).await,world,Fault::LongBattle).await;assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);
 assert_eq!(run.trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),vec![26802]);let elapsed=run.trace.settled[0].duration_since(run.trace.accepted[0]);assert!(elapsed>=Duration::from_secs(50));assert!(elapsed<Duration::from_secs(90));assert!(run.trace.commands.iter().filter(|command|**command==1199).count()>4);
 assert_eq!(rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");assert!(!run.trace.commands.contains(&20062));
}

#[path="guildsecret_fences_tests.rs"]mod fences;

#[path="guildsecret_review_tests.rs"]mod review_fixes;

#[path="guildsecret_cross_receipts_tests.rs"]mod cross_receipts;

#[path="guildsecret_current_combination.rs"]pub(crate) mod current_combination;

#[path="guildsecret_r3_tests.rs"]pub(crate) mod revision3;

#[path="guildsecret_helper_dp_tests.rs"]
pub(crate) mod current_helper;

#[path="guildsecret_blackshop_current_tests.rs"]mod current_blackshop;

#[path="crossarena_guildsecret_receiver.rs"]
pub(crate) mod crossarena_receiver;
