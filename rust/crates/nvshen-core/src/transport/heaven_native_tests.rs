//! Actual saved Store/Account/Context/Codec/Actor/TCP/SQLite definitions; UNCOMPILED/UNRUN.
use super::*;
use crate::free_rewards::Kind;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum HeavenFault{None,MissingAck,AckOnly,DoubleAck,Partial,ForeignRole,WrongIdentity,NoReward,GoldRefund,WrongCount,LateState,MalformedRead,ReadDuplicate,ReadTimeout,ReadCancel,Rejected,RejectedDebit,TokenRefund,AssetReward,EquipmentPush,EquipmentUpdate,EquipmentMetadata,HomePush,PetPush,FullGoldRefund,FullBagRefund}
struct HeavenWorld{bag_delay:Option<Duration>,bag_source_change:Option<PathBuf>,split_initial_role_reply:bool,rid:u32,now:u32,count:u32,chapters:Value,prayer:Value,bags:std::collections::BTreeMap<u16,Vec<Value>>,assets:Value,serial:u32,rules:Value,weak_stars:bool,shared_cooldown:bool,read_seen:Option<Arc<tokio::sync::Notify>>,late_release:Option<Arc<tokio::sync::Notify>>}
fn heaven_item(command:u16,id:u32,bid:u32,quantity:u32)->Value{
    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv[&command.to_string()].iter().find(|f|f.name=="item_list").unwrap().fields;
    let mut value=defaults(fields);value["id"]=json!(id);value["base_id"]=json!(bid);value["quantity"]=json!(quantity);value["pos"]=json!(1);value
}
impl HeavenWorld{
    fn new(rid:u32)->Self{
        let rules:Value=serde_json::from_str(include_str!("../../../../data/heaven-native-rules.json")).unwrap();
        let mut assets=ArenaWorld235::new(1).wallet;assets["lev"]=json!(80);assets["gold"]=json!(10000);assets["red_gold"]=json!(40);
        let mut bags=(10500u16..=10503).map(|c|(c,vec![])).collect::<std::collections::BTreeMap<_,_>>();
        let tokens=rules["groups"].as_object().unwrap().values().flat_map(|g|g["tokens"].as_array().unwrap().iter().map(|v|v.as_u64().unwrap()as u32)).collect::<std::collections::BTreeSet<_>>();
        for(index,bid)in tokens.into_iter().enumerate(){bags.get_mut(&10500).unwrap().push(heaven_item(10500,100+index as u32,bid,10));}
        Self{bag_delay:None,bag_source_change:None,split_initial_role_reply:false,rid,now:NOW,count:2,chapters:json!([{"id":1,"all_star":30,"is_finish":2,"award_info":[{"id":1,"flag":1},{"id":2,"flag":2},{"id":3,"flag":2}]}]),
            prayer:json!({"recruit_list":[{"group_id":1,"free_times":1,"reset_time":NOW+300,"baodi_count":10,"lucky_holy_eqm":[],"all_award_count":40,"do_awards":[],"day_count":0,"is_open":1},
                {"group_id":2,"free_times":1,"reset_time":NOW+300,"baodi_count":10,"lucky_holy_eqm":[],"all_award_count":40,"do_awards":[],"day_count":0,"is_open":1}]}),bags,assets,serial:1000,rules,weak_stars:false,shared_cooldown:false,read_seen:None,late_release:None}
    }
    fn state(&self)->Value{json!({"count":self.count,"buy_count":0,"max_dun_id":10010,"chapter_info":self.chapters})}
    fn chapter(&self,id:u32)->Value{assert_eq!(id,1);json!({"id":id,"all_star":if self.weak_stars{10}else{30},"dun_info":(1..=10).map(|id|json!({"id":id,"state":2,"star":if self.weak_stars{1}else{3},"star_info":[{"star_id":1,"flag":1},{"star_id":2,"flag":u8::from(!self.weak_stars)},{"star_id":3,"flag":u8::from(!self.weak_stars)}]})).collect::<Vec<_>>()})}
    fn role(&self,foreign:bool)->Value{json!({"rid":if foreign{self.rid+1}else{self.rid},"srv_id":"ns_300","name":"Fixture","lev":self.assets["lev"],"gid":3,"gsrv_id":"ns_300"})}
    fn reward(&mut self,rewards:&Value)->Vec<Value>{
        let labels:std::collections::BTreeMap<u32,String>=serde_json::from_str(include_str!("../../../../data/asset-labels.json")).unwrap();let mut delivered=Vec::new();
        for pair in rewards.as_array().unwrap(){let bid=pair[0].as_u64().unwrap()as u32;let amount=pair[1].as_u64().unwrap()as u32;
            if let Some(label)=labels.get(&bid){self.assets[label]=json!(self.assets[label].as_u64().unwrap()+u64::from(amount));}
            else{self.serial+=1;let item=heaven_item(10500,self.serial,bid,amount);self.bags.get_mut(&10500).unwrap().push(item);delivered.push(json!({"id":self.serial,"base_id":bid,"num":amount}));}
        }delivered
    }
}
#[derive(Default)]
struct HeavenTrace{commands:Vec<u16>,writes:Vec<(u16,Value)>}
async fn heaven_peer(peer:&mut TcpStream,world:&mut HeavenWorld,fault:HeavenFault,started:Instant)->HeavenTrace{
    heaven_peer_until(peer,world,fault,started,HeavenPeerTail::Close).await
}
#[derive(PartialEq,Eq)]
enum HeavenPeerTail{Close,Handoff,Sign}
async fn heaven_peer_until(peer:&mut TcpStream,world:&mut HeavenWorld,fault:HeavenFault,started:Instant,tail:HeavenPeerTail)->HeavenTrace{
    let mut trace=HeavenTrace::default();
    let mut signed_in=false;
    loop{
        let mut header=[0;4];if tokio::time::timeout(Duration::from_secs(95),peer.read_exact(&mut header)).await.expect("original90s watchdog").is_err(){break;}
        let size=u32::from_be_bytes(header)as usize;assert!((2..16*1024*1024).contains(&size));let mut bytes=vec![0;size];if peer.read_exact(&mut bytes).await.is_err(){break;}
        let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197{continue;}
        let request=Request111{command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)};let value=decoded(&request);trace.commands.push(command);
        let mutated=!trace.writes.is_empty();
        if command==10500 {if let Some(delay)=world.bag_delay.take(){tokio::time::sleep(delay).await;if let Some(path)=world.bag_source_change.take(){equal_replace(&path);}}}
        let mut reply=match command{
            10400=>frame(10400,json!({"quest_list":crate::tasks::daily_task_ids().into_iter().map(|id|json!({"id":id,"finish":0,"accept_time":10,"progress":[]})).collect::<Vec<_>>()})),
            20300=>frame(20300,json!({"activity_box":([25,50,75,100].map(|activity|json!({"activity":activity})).to_vec())})),
            1199=>{let mut out=frame(1199,json!({"time":world.now+started.elapsed().as_secs()as u32}));
                if mutated&&fault==HeavenFault::LateState{let mut state=world.state();state["count"]=json!(4);out.extend(frame(25200,state));}out},
            10300=>{
                let mut out=frame(10301,world.role(mutated&&fault==HeavenFault::ForeignRole));
                if std::mem::take(&mut world.split_initial_role_reply){
                    if peer.write_all(&out).await.is_err(){break;}
                    tokio::time::sleep(Duration::from_millis(25)).await;
                    out.clear();
                }
                out.extend(frame(10302,world.assets.clone()));out
            },
            25200=>{if matches!(fault,HeavenFault::ReadTimeout|HeavenFault::ReadCancel){world.read_seen.as_ref().unwrap().notify_one();world.late_release.as_ref().unwrap().notified().await;}frame(25200,world.state())},25219=>frame(25219,world.prayer.clone()),25201=>frame(25201,world.chapter(value["id"].as_u64().unwrap()as u32)),
            10500..=10503=>frame(command,json!({"volume":100,"open_times":0,"item_list":world.bags[&command]})),
            25215|25231|25217|25208=>{
                trace.writes.push((command,value.clone()));let rejected=matches!(fault,HeavenFault::Rejected|HeavenFault::RejectedDebit);let changed=fault!=HeavenFault::AckOnly&&!rejected;let rewards;
                let mut response=match command{
                    25215=>{assert_eq!(value,json!({"id":1,"award_id":1}));rewards=world.rules["chapters"]["1"]["awards"]["1"]["reward"].clone();
                        if changed{world.chapters[0]["award_info"][0]["flag"]=json!(2);}json!({"code":u8::from(!rejected),"msg":"","id":if fault==HeavenFault::WrongIdentity{2}else{1},"award_info":world.chapters[0]["award_info"]})},
                    25231=>{let group=value["group_id"].as_u64().unwrap();let id=value["id"].as_u64().unwrap();assert_eq!(id,1);rewards=world.rules["prayerAwards"][group.to_string()][id.to_string()]["reward"].clone();
                        if changed{let row=world.prayer["recruit_list"].as_array_mut().unwrap().iter_mut().find(|r|r["group_id"]==group).unwrap();row["do_awards"].as_array_mut().unwrap().push(json!({"award_id":id}));}json!({"flag":u8::from(!rejected),"msg":""})},
                    25217=>{let group=value["group_id"].as_u64().unwrap();assert_eq!(value["times"],1);assert_eq!(value["recruit_type"],1);
                        if changed{let row=world.prayer["recruit_list"].as_array_mut().unwrap().iter_mut().find(|r|r["group_id"]==group).unwrap();row["free_times"]=json!(0);row["all_award_count"]=json!(row["all_award_count"].as_u64().unwrap()+1);row["baodi_count"]=json!(9);}
                        if changed&&world.shared_cooldown{let midnight=((u64::from(world.now)+28800)/86400+1)*86400-28800;for row in world.prayer["recruit_list"].as_array_mut().unwrap(){row["free_times"]=json!(0);row["reset_time"]=json!(midnight);}}
                        rewards=if fault==HeavenFault::AssetReward{json!([[28,3]])}else{json!([[10030,1]])};let items=if fault==HeavenFault::AssetReward{if changed{world.reward(&rewards);}vec![json!({"id":0,"base_id":28,"num":3})]}else if changed&&fault!=HeavenFault::NoReward{world.reward(&rewards)}else{vec![json!({"id":999999,"base_id":10030,"num":1})]};
                        json!({"group_id":group,"times":1,"recruit_type":1,"rewards":items})},
                    _=>{assert_eq!(value,json!({"id":1,"order_id":10}));rewards=world.rules["chapters"]["1"]["stages"]["10"]["reward"].clone();
                        if changed{world.count-=1;}json!({"code":u8::from(!rejected),"msg":"","count":if fault==HeavenFault::WrongCount{world.count+1}else{world.count}})},
                };
                let destination=match fault{HeavenFault::EquipmentPush|HeavenFault::EquipmentUpdate|HeavenFault::EquipmentMetadata=>Some((3,10501u16)),HeavenFault::HomePush=>Some((4,10502)),HeavenFault::PetPush=>Some((5,10503)),_=>None};
                if command==25217{if let Some((_,destination))=destination{
                    let id=response["rewards"][0]["id"].as_u64().unwrap()as u32;world.bags.get_mut(&10500).unwrap().retain(|row|row["id"]!=id);
                    let mut item=heaven_item(destination,id,99110303,1);if destination==10501{item["gemstones"]=json!([{"lev":4}]);item["holy_eqm_attr"]=json!([{"pos":1,"attr_id":6,"attr_val":88}]);}
                    world.bags.get_mut(&destination).unwrap().push(item);response["rewards"][0]["base_id"]=json!(99110303);
                }}
                if changed&&command!=25217&&fault!=HeavenFault::NoReward{world.reward(&rewards);}
                if fault==HeavenFault::RejectedDebit{world.assets["gold"]=json!(world.assets["gold"].as_u64().unwrap()-1);}
                if fault==HeavenFault::MissingAck{continue;}
                let mut out=frame(command,response);if fault==HeavenFault::DoubleAck{out.extend(out.clone());}
                if command==25217{if let Some((storage,destination))=destination{
                    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["10510"].iter().find(|field|field.name=="item_list").unwrap().fields;
                    let item=world.bags[&destination].last().unwrap();let mut pushed=defaults(fields);for field in fields{if let Some(value)=item.get(&field.name){pushed[&field.name]=value.clone();}}pushed["storage"]=json!(storage);
                    out.extend(frame(if fault==HeavenFault::EquipmentUpdate{10512}else{10510},json!({"item_list":[pushed]})));
                    if fault==HeavenFault::EquipmentMetadata{world.bags.get_mut(&destination).unwrap().last_mut().unwrap()["gemstones"]=json!([{"lev":5}]);}
                }}
                if fault==HeavenFault::FullGoldRefund{let mut debited=world.assets.clone();debited["gold"]=json!(world.assets["gold"].as_u64().unwrap()-1);out.extend(frame(10302,debited));out.extend(frame(10302,world.assets.clone()));}
                if fault==HeavenFault::FullBagRefund{let mut rows=world.bags[&10500].clone();rows[0]["quantity"]=json!(9);out.extend(frame(10500,json!({"volume":100,"open_times":0,"item_list":rows})));out.extend(frame(10500,json!({"volume":100,"open_times":0,"item_list":world.bags[&10500]})));}
                if fault==HeavenFault::GoldRefund{let gold=world.assets["gold"].as_u64().unwrap();out.extend(frame(10305,json!({"assets":[{"label":3,"val":gold-1}]})));out.extend(frame(10305,json!({"assets":[{"label":3,"val":gold}]})));}
                if fault==HeavenFault::TokenRefund{let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["10512"].iter().find(|f|f.name=="item_list").unwrap().fields;
                    let token=&world.bags[&10500][0];for quantity in [9,10]{let mut value=defaults(fields);for field in fields{if let Some(v)=token.get(&field.name){value[&field.name]=v.clone();}}value["quantity"]=json!(quantity);value["storage"]=json!(1);out.extend(frame(10512,json!({"item_list":[value]})));}}
                if fault==HeavenFault::Partial{out.extend([0,0,0]);}out
            },
            14100 if tail==HeavenPeerTail::Sign=>frame(command,json!({"day":7+u8::from(signed_in),"status":u8::from(signed_in)})),
            14101 if tail==HeavenPeerTail::Sign=>{
                assert!(!signed_in);
                assert_eq!(value,json!({}));
                signed_in=true;
                trace.writes.push((command,value));
                frame(command,json!({"code":1,"day":8,"status":1}))
            },
            _=>panic!("unowned Heaven request {command}"),
        };
        if command==25200&&!mutated{if fault==HeavenFault::ReadDuplicate{reply.extend(reply.clone());}else if fault==HeavenFault::MalformedRead{reply.push(0);let size=u32::from_be_bytes(reply[..4].try_into().unwrap())+1;reply[..4].copy_from_slice(&size.to_be_bytes());}}
        if peer.write_all(&reply).await.is_err(){break;}
        if tail==HeavenPeerTail::Handoff&&mutated&&trace.commands.ends_with(&[10300,1199]){break;}
    }trace
}
fn heaven_options()->Value{json!({"claim":true,"claim_progress":true,"free_draw":true,"sweep":true,"max_claim":144,"max_draw":2,"max_sweep":3,"buy_count":false,"do_challenge":false,"dry_run":false})}
async fn heaven_fixture(options:Value,rid:u32,shared:Option<PathBuf>,epoch:u32)->Fixture{
    let root=tempfile::tempdir().unwrap();let source=shared.unwrap_or_else(||root.path().join("legacy"));
    if !source.exists(){fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"heaven":options})).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();}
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
struct HeavenRun{batch:Result<crate::tasks::Batch,String>,trace:HeavenTrace,root:tempfile::TempDir,source:PathBuf,settings:Store}
#[inline(never)]
fn run_heaven(fixture:Fixture,world:HeavenWorld,fault:HeavenFault)->std::pin::Pin<Box<dyn std::future::Future<Output=HeavenRun>>>{Box::pin(run_heaven_inner(fixture,world,fault))}
async fn run_heaven_inner(fixture:Fixture,mut world:HeavenWorld,fault:HeavenFault)->HeavenRun{
    let Fixture{root,source,accounts:_,settings,authority,actor,peer,native_started}=fixture;let(service,execution,http)=authority.arena315_into_service().await;let mut peer=peer.unwrap();let rid=world.rid;
    let work=async{assert!(service.run_tasks(vec!["heaven".into()],7,rid,"ns_300".into(),execution.reward_admission().clone()).await.is_err());
        let result=service.run_admitted_tasks(vec!["heaven".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;result};
    let(batch,(),trace)=tokio::join!(Box::pin(work),actor.unwrap().run(),Box::pin(heaven_peer(&mut peer,&mut world,fault,native_started)));
    assert_eq!(http.completed().0,if batch.is_ok(){0}else{2});HeavenRun{batch,trace,root,source,settings}
}
fn heaven_rows(path:&Path)->Vec<Value>{if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='heaven_attempts_v1')",[],|r|r.get(0)).unwrap();if !present{return vec![];}
    let mut statement=db.prepare("SELECT record_json FROM heaven_attempts_v1 ORDER BY rowid").unwrap();let rows=statement.query_map([],|r|r.get::<_,String>(0)).unwrap().map(|raw|serde_json::from_str(&raw.unwrap()).unwrap()).collect();rows}
fn only_heaven(phase:&str)->Value{let mut value=heaven_options();value["claim"]=json!(phase=="chapter");value["claim_progress"]=json!(phase=="progress");value["free_draw"]=json!(phase=="draw");value["sweep"]=json!(phase=="sweep");value["max_sweep"]=json!(1);value}

const LOCAL_HEAVEN_ACCOUNTS: [&str; 2] = ["heaven-local-primary", "heaven-local-alias"];

pub(in crate::transport) fn lobby_heaven_options() -> Value {
    only_heaven("chapter")
}

pub(in crate::transport) fn lobby_ruins_options() -> Value {
    json!({"claim_award": false, "claim_progress": false, "free_draw": false, "sweep": true, "max_sweep": 1})
}

pub(in crate::transport) fn lobby_element_options() -> Value {
    json!({"challenge": false, "max_fight": 0, "sweep": true, "max_sweep": 1, "buy_count": false, "buy_limit": 0})
}

pub(in crate::transport) async fn lobby_element_heaven_boss_ruins_peer(
    peer: &mut TcpStream, started: Instant, source: &Path, rid: u32, now: u32, wallet: Value,
    finish_with_sign: bool,
) -> Value {
    use super::{bossrealm_native_tests as boss, element_native_tests as element};

    let gold = wallet["gold"].as_u64().unwrap();
    let coin = wallet["coin"].as_u64().unwrap();
    let mut world = HeavenWorld::new(rid);
    world.now = now;
    world.assets.as_object_mut().unwrap().extend(wallet.as_object().unwrap().clone());
    let ordinary = world.bags.get_mut(&10500).unwrap();
    element::lobby_element_sweep_peer(peer, started, source, rid, now, world.assets.clone(), ordinary).await;

    let heaven = heaven_peer_until(peer, &mut world, HeavenFault::None, started, HeavenPeerTail::Handoff).await;
    assert_eq!(heaven.writes.iter().map(|(cmd, _)| *cmd).collect::<Vec<_>>(), [25215]);
    assert_eq!(world.chapters[0]["award_info"][0]["flag"], 2);

    boss::lobby_bossrealm_fight_and_claim_peer(peer, started, source, rid, now,
        &mut world.assets, &world.bags[&10500]).await;
    assert_eq!(world.assets["gold"], gold + 500);
    assert_eq!(world.assets["coin"], coin + 1_000_000);

    let (tail, writes) = if finish_with_sign {
        (HeavenPeerTail::Sign, &[25208, 14101][..])
    } else {
        (HeavenPeerTail::Handoff, &[25208][..])
    };
    let ruins = heaven_peer_until(peer, &mut world, HeavenFault::None, started, tail).await;
    assert_eq!(ruins.writes.iter().map(|(cmd, _)| *cmd).collect::<Vec<_>>(), writes);
    assert_eq!(world.count, 1);
    world.assets
}

pub(in crate::transport) fn assert_lobby_element_heaven_boss_ruins_receipts(path: &Path) {
    let element = super::element_native_tests::element_rows(path);
    assert_eq!(element.len(), 1);
    assert_eq!(element[0]["state"], "complete");
    let boss = super::bossrealm_native_tests::rows(path);
    assert_eq!(boss.len(), 2);
    assert!(boss.iter().all(|r| r["state"] == "complete" && r["before"]["schema"] == 3));
    let heaven = heaven_rows(path);
    assert_eq!(heaven.len(), 2);
    assert!(heaven.iter().all(|r| r["state"] == "complete"));
    assert_eq!(heaven[1]["before"]["route"], "ruins");
    for row in element.iter().chain(&boss).chain(&heaven) {
        assert_eq!(row["known"]["facts"]["diamondSpent"], 0);
    }
}

fn local_heaven_workspace() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let settings = Store::new(root.path().join("settings.protected"));
    let saved = settings.create_local_workspace(None).unwrap();
    let saved = settings.save_task(saved.revision.as_deref(), "heaven", lobby_heaven_options()).unwrap();
    settings.save_task(saved.revision.as_deref(), "heavenruins", lobby_ruins_options()).unwrap();
    let source = settings.legacy_source().unwrap().unwrap();
    let accounts = AccountStore::new(root.path().join("accounts.protected"));
    let mut revision = None;
    for account in LOCAL_HEAVEN_ACCOUNTS {
        let mut row = NewAccount::temporary(account.into(), "synthetic-password".into(), Channel::Gjx);
        row.binding = Some(Binding { rid: 7, server_id: "ns_300".into(), name: "Fixture".into() });
        revision = accounts.add(revision.as_deref(), row).unwrap().revision;
    }
    assert!(!source.join("task_params.json").exists());
    (root, source)
}

#[inline(never)]
fn run_local_heaven_lobby<'a>(
    root: &'a Path, account: &'static str, task: &'static str, mut world: HeavenWorld, fault: HeavenFault,
) -> std::pin::Pin<Box<dyn std::future::Future<Output=(crate::tasks::Batch, HeavenTrace)> + 'a>> {
    Box::pin(async move {
        let settings = Store::new(root.join("settings.protected"));
        let saved = settings.snapshot().unwrap();
        let accounts = AccountStore::new(root.join("accounts.protected"));
        let library = accounts.snapshot().unwrap();
        let id = library.accounts.iter().find(|row| row.account == account).unwrap().id.clone();
        let selected = accounts.select_batch(library.revision.as_deref(), &[id.clone()]).unwrap();
        let guard = selected.guard_for(&id).unwrap().unwrap();
        let execution = ExecutionAdmission::load(&settings, saved.revision.as_deref(), &root.join("free-rewards-v1.sqlite3"))
            .unwrap().for_daily_dungeon_lobby();
        let (session, mut actor, mut peer, scope, _) =
            crate::transport::close_diagnostic_tests::seeded_actor274(world.rid, world.now).await;
        actor.heartbeat_interval = Duration::from_secs(600);
        let started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
        let clock = actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
        let rid = world.rid;
        let role = crate::login::gateway::Role { rid, server_id: "ns_300".into(), name: "Fixture".into(), level: 80 };
        let authority = Authority::selected_account274(&root.join("leases"), session, scope, clock,
            Constraints::role_day(), execution, guard, Purpose::Manual, role, account).await;
        let (service, execution, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let caller = async {
            let batch = service.run_prepared_tasks(vec![task.into()], 7, rid, "ns_300".into(), execution).await;
            service.disconnect().await;
            batch.unwrap()
        };
        let (batch, (), trace) = tokio::join!(Box::pin(caller), actor.run(), Box::pin(heaven_peer(&mut peer, &mut world, fault, started)));
        assert_eq!(http.completed().0, 0);
        (batch, trace)
    })
}

#[tokio::test]
async fn heaven_local_workspace_lobby_confirms_each_route_in_the_same_zero_spend_ledger() {
    let (root, source) = local_heaven_workspace();
    let settings = fs::read(root.path().join("settings.protected")).unwrap();
    let accounts = fs::read(root.path().join("accounts.protected")).unwrap();
    let path = source.join("diamond_spending.sqlite3");
    for (task, command) in [("heaven", 25215), ("heavenruins", 25208)] {
        let (batch, trace) = run_local_heaven_lobby(root.path(), LOCAL_HEAVEN_ACCOUNTS[0], task, HeavenWorld::new(7), HeavenFault::None).await;
        let row = &batch.results[0];
        assert_eq!(row.task, task);
        assert_eq!(row.kind, Kind::Completed, "{}", row.detail);
        assert_eq!(row.done, 1);
        assert_eq!(trace.writes.iter().map(|(cmd, _)| *cmd).collect::<Vec<_>>(), [command]);
    }
    let rows = heaven_rows(&path);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["before"]["schema"], 1);
    assert_eq!(rows[0]["before"]["options"], only_heaven("chapter"));
    assert_eq!(rows[1]["before"]["schema"], 2);
    assert_eq!(rows[1]["before"]["route"], "ruins");
    assert_eq!(rows[1]["before"]["options"]["claim_award"], false);
    assert_eq!(rows[1]["before"]["options"]["max_sweep"], 1);
    assert!(rows.iter().all(|row| row["state"] == "complete" && row["before"]["derived"].is_null()
        && row["known"]["facts"]["diamondSpent"] == 0));
    let identity = crate::spending::identity(LOCAL_HEAVEN_ACCOUNTS[0], Channel::Gjx.id(), 7, "ns_300").unwrap();
    assert!(!crate::economic::Journal::for_role(&path, &identity, 7, "ns_300").unwrap().heaven_pending().unwrap());
    let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries", [], |r| r.get(0)).unwrap(), 0);
    assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(), settings);
    assert_eq!(fs::read(root.path().join("accounts.protected")).unwrap(), accounts);
    assert!(!source.join("task_params.json").exists());
}

#[tokio::test]
async fn dungeon_lobby_local_workspace_runs_element_heaven_bossrealm_ruins_and_sign_in_order() {
    let keys = ["element", "heaven", "bossrealm", "heavenruins", "sign"];
    assert!(crate::plan(&keys.map(str::to_owned)).unwrap().runnable);
    let (root, source) = local_heaven_workspace();
    let settings = Store::new(root.path().join("settings.protected"));
    let saved = settings.snapshot().unwrap();
    let saved = settings.save_task(saved.revision.as_deref(), "element", lobby_element_options()).unwrap();
    let saved_bytes = fs::read(root.path().join("settings.protected")).unwrap();
    let accounts = AccountStore::new(root.path().join("accounts.protected"));
    let account_bytes = fs::read(root.path().join("accounts.protected")).unwrap();
    let lock_bytes = fs::read(source.join("unattended.lock")).unwrap();
    let library = accounts.snapshot().unwrap();
    let account = LOCAL_HEAVEN_ACCOUNTS[0];
    let id = library.accounts.iter().find(|row| row.account == account).unwrap().id.clone();
    let chosen = accounts.select_batch(library.revision.as_deref(), std::slice::from_ref(&id)).unwrap();
    let guard = chosen.guard_for(&id).unwrap().unwrap();
    let free_path = root.path().join("free-rewards-v1.sqlite3");
    let execution = ExecutionAdmission::load(&settings, saved.revision.as_deref(), &free_path)
        .unwrap().for_daily_dungeon_lobby();
    let rid = 7;
    let (session, mut actor, mut peer, _, _) =
        crate::transport::close_diagnostic_tests::seeded_actor274(rid, NOW).await;
    actor.heartbeat_interval = Duration::from_secs(600);
    let started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
    let clock = actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role = crate::login::gateway::Role { rid, server_id: "ns_300".into(), name: "Fixture".into(), level: 120 };
    let scope = crate::run_scope::RunScope::new(&session, &role, i64::from(NOW)).unwrap();
    let authority = Authority::selected_account274(&root.path().join("leases"), session, scope, clock,
        Constraints::role_day(), execution, guard, Purpose::Manual, role, account).await;
    let (service, execution, http) = authority.arena315_into_service().await;
    http.repeat_first_pending_for_fixture(1);

    let run = async {
        let batch = service.run_prepared_tasks(keys.map(str::to_owned).to_vec(), 7, rid, "ns_300".into(), execution).await;
        service.disconnect().await;
        batch
    };
    let server = async {
        let wallet = json!({"lev": 120, "gold": 10_000, "coin": 50_000});
        lobby_element_heaven_boss_ruins_peer(&mut peer, started, &source, rid, NOW, wallet, true).await;
    };
    let (batch, actor_exit, ()) = tokio::join!(Box::pin(run), tokio::spawn(actor.run()), Box::pin(server));
    actor_exit.unwrap();
    assert_eq!(http.completed().0, 0);
    let batch = batch.unwrap();
    let actual = batch.results.iter().map(|r| (r.task, &r.kind, r.done, &r.detail)).collect::<Vec<_>>();
    assert!(batch.stop_reason.is_none() && batch.remaining.is_empty(), "{actual:?}");
    assert_eq!(batch.results.iter().map(|r| r.task).collect::<Vec<_>>(), keys);
    assert!(batch.results.iter().all(|r| r.kind == Kind::Completed), "{actual:?}");
    assert_eq!(batch.results.iter().map(|r| r.done).collect::<Vec<_>>(), [1, 1, 2, 1, 1]);
    assert!(batch.history_error.is_none());

    let path = source.join("diamond_spending.sqlite3");
    assert_lobby_element_heaven_boss_ruins_receipts(&path);
    let ledger = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(ledger.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries", [], |r| r.get(0)).unwrap(), 0);
    let free = Connection::open_with_flags(free_path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let sign: String = free.query_row(
        "SELECT state FROM free_reward_receipts WHERE task = 'sign'", [], |r| r.get(0),
    ).unwrap();
    assert_eq!(sign, "confirmed");

    let history = crate::history::Store::new(&root.path().join("run-history-v1.sqlite3"))
        .list(&crate::history::Query { limit: 5, ..Default::default() }).unwrap();
    assert_eq!(history.rows.len(), 1);
    let record = &history.rows[0];
    assert_eq!(Some(&record.id), batch.history_id.as_ref());
    assert!(record.remaining.is_empty());
    assert_eq!(record.results.iter().map(|r| r.task.as_str()).collect::<Vec<_>>(), keys);
    assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(), saved_bytes);
    assert_eq!(fs::read(root.path().join("accounts.protected")).unwrap(), account_bytes);
    assert_eq!(fs::read(source.join("unattended.lock")).unwrap(), lock_bytes);
    assert!(!source.join("task_params.json").exists());
}

#[tokio::test]
async fn heaven_local_workspace_lobby_unknown_blocks_both_routes_after_reopen_with_role_alias() {
    let (root, source) = local_heaven_workspace();
    let path = source.join("diamond_spending.sqlite3");
    let (batch, trace) = run_local_heaven_lobby(root.path(), LOCAL_HEAVEN_ACCOUNTS[0], "heaven", HeavenWorld::new(7), HeavenFault::MissingAck).await;
    assert_eq!(batch.results[0].kind, Kind::Pending, "{}", batch.results[0].detail);
    assert_eq!(batch.results[0].done, 0);
    assert_eq!(trace.writes.iter().map(|(cmd, _)| *cmd).collect::<Vec<_>>(), [25215]);
    let rows = heaven_rows(&path);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["state"], "wire_entered");
    assert_eq!(rows[0]["before"]["account"], LOCAL_HEAVEN_ACCOUNTS[0]);
    let original = fs::read(&path).unwrap();
    for task in ["heavenruins", "heaven"] {
        let mut world = HeavenWorld::new(7);
        world.now = NOW + 86400;
        let (batch, trace) = run_local_heaven_lobby(root.path(), LOCAL_HEAVEN_ACCOUNTS[1], task, world, HeavenFault::None).await;
        assert_eq!(batch.results[0].kind, Kind::Pending, "{}", batch.results[0].detail);
        assert_eq!(batch.results[0].done, 0);
        assert!(trace.commands.is_empty());
        assert_eq!(fs::read(&path).unwrap(), original);
    }
}

#[tokio::test]
async fn heaven_local_workspace_lobby_ignores_equal_byte_owner_lock_replacement() {
    let (root, source) = local_heaven_workspace();
    let mut world = HeavenWorld::new(7);
    let lock = source.join("unattended.lock");
    world.bag_delay = Some(Duration::ZERO);
    world.bag_source_change = Some(lock.clone());
    let (batch, trace) = run_local_heaven_lobby(root.path(), LOCAL_HEAVEN_ACCOUNTS[0], "heavenruins", world, HeavenFault::None).await;
    assert_eq!(batch.results[0].kind, Kind::Failed, "{}", batch.results[0].detail);
    assert_eq!(batch.results[0].done, 0);
    assert!(trace.commands.contains(&10500));
    assert!(trace.writes.is_empty());
    assert!(lock.with_extension("recruit111-original").exists());
    assert!(!source.join("diamond_spending.sqlite3").exists());
}

#[tokio::test]
async fn heaven_complete_four_branches_confirm_every_reward_and_original_zero_spend_chain(){
    let options=heaven_options();let fixture=heaven_fixture(options.clone(),7,None,NOW).await;let config=fs::read(fixture.source.join("task_params.json")).unwrap();let protected=fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let run=run_heaven(fixture,HeavenWorld::new(7),HeavenFault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,7);
    assert_eq!(run.trace.writes.iter().map(|r|r.0).collect::<Vec<_>>(),vec![25215,25231,25231,25217,25217,25208,25208]);
    let rows=heaven_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),7);assert!(rows.iter().all(|r|r["state"]=="complete"&&r["before"]["options"]==options&&r["known"]["facts"]["diamondSpent"]==0));
    assert_ne!(rows[1]["before"]["attempt"],rows[2]["before"]["attempt"]);assert_eq!(rows[6]["before"]["plan"]["progress"]["sweeps"],1);
    let db=Connection::open_with_flags(run.source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|r|r.get(0)).unwrap(),0);
    assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),config);assert_eq!(fs::read(run.root.path().join("settings.protected")).unwrap(),protected);
}
#[tokio::test]
async fn heaven_preview_zero_false_and_hidden_parameters_create_no_native_attempt(){
    for options in [json!({"dry_run":true,"buy_count":true,"do_challenge":true}),json!({"claim":false,"claim_progress":false,"free_draw":false,"sweep":false,"hidden":[0,false]}),json!({"max_claim":0,"max_draw":0,"max_sweep":0,"sweep":true})]{
        let fixture=heaven_fixture(options,7,None,NOW).await;let saved=fs::read(fixture.root.path().join("settings.protected")).unwrap();let run=run_heaven(fixture,HeavenWorld::new(7),HeavenFault::None).await;
        assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(heaven_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());assert!(!run.source.join("diamond_spending.sqlite3").exists());assert_eq!(fs::read(run.root.path().join("settings.protected")).unwrap(),saved);
    }
}
#[tokio::test]
async fn heaven_original_unreachable_purchase_challenge_and_boolean_number_refuse_before_any_query(){
    for options in [json!({"buy_count":true}),json!({"do_challenge":true}),json!({"sweep":1}),json!({"max_draw":true}),json!({"max_sweep":21})]{
        let run=run_heaven(heaven_fixture(options,7,None,NOW).await,HeavenWorld::new(7),HeavenFault::None).await;assert!(run.batch.is_err());assert!(run.trace.commands.is_empty());assert!(run.trace.writes.is_empty());assert!(!run.source.join("diamond_spending.sqlite3").exists());
    }
}
#[tokio::test]
async fn heaven_ack_only_missing_duplicate_partial_or_foreign_role_never_settles_or_replays(){
    for fault in [HeavenFault::AckOnly,HeavenFault::MissingAck,HeavenFault::DoubleAck,HeavenFault::Partial,HeavenFault::ForeignRole,HeavenFault::WrongIdentity,HeavenFault::NoReward,HeavenFault::GoldRefund,HeavenFault::LateState]{
        let run=run_heaven(heaven_fixture(only_heaven("chapter"),7,None,NOW).await,HeavenWorld::new(7),fault).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending,"{fault:?}");assert_eq!(batch.results[0].done,0,"{fault:?}");assert_eq!(run.trace.writes.len(),1);
        let rows=heaven_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");
    }
}
#[tokio::test]
async fn heaven_free_prayer_requires_real_instance_delivery_and_no_transient_gold_debit(){
    for fault in [HeavenFault::NoReward,HeavenFault::GoldRefund,HeavenFault::AckOnly,HeavenFault::TokenRefund]{
        let run=run_heaven(heaven_fixture(only_heaven("draw"),7,None,NOW).await,HeavenWorld::new(7),fault).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.writes[0].0,25217);assert_eq!(run.trace.writes.len(),1);
        assert_ne!(heaven_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");
    }
}
#[tokio::test]
async fn heaven_sweep_requires_exact_counter_and_configuration_rewards_not_only_ack(){
    for fault in [HeavenFault::WrongCount,HeavenFault::AckOnly,HeavenFault::NoReward]{let run=run_heaven(heaven_fixture(only_heaven("sweep"),7,None,NOW).await,HeavenWorld::new(7),fault).await;
        assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);assert_eq!(run.trace.writes[0].0,25208);assert_ne!(heaven_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");}
}
#[tokio::test]
async fn heaven_duplicate_or_malformed_read_closes_before_any_attempt(){for fault in [HeavenFault::MalformedRead,HeavenFault::ReadDuplicate]{
    let run=run_heaven(heaven_fixture(heaven_options(),7,None,NOW).await,HeavenWorld::new(7),fault).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Failed);assert!(run.trace.writes.is_empty());assert!(!run.source.join("diamond_spending.sqlite3").exists());}}
#[tokio::test]
async fn heaven_unknown_keeps_original_attempt_across_new_day_alias_source_switch_and_other_role(){
    let run=run_heaven(heaven_fixture(only_heaven("sweep"),7,None,NOW).await,HeavenWorld::new(7),HeavenFault::MissingAck).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);
    let path=run.source.join("diamond_spending.sqlite3");let old=heaven_rows(&path);let alias=crate::spending::identity("another-heaven-account","other",7,"ns_300").unwrap();assert!(crate::economic::Journal::for_role(&path,&alias,7,"ns_300").unwrap().heaven_pending().unwrap());
    assert!(run.settings.guildboss_replacement_guard().is_err());let target=run.root.path().join("new-source");fs::create_dir(&target).unwrap();fs::write(target.join("task_params.json"),b"{}").unwrap();let saved=run.settings.snapshot().unwrap();assert!(run.settings.import_folder(saved.revision.as_deref(),&target).is_err());
    let mut world=HeavenWorld::new(7);world.now=NOW+86400;let retry=run_heaven(heaven_fixture(only_heaven("sweep"),7,Some(run.source.clone()),NOW+86400).await,world,HeavenFault::None).await;
    assert_eq!(retry.batch.unwrap().results[0].kind,Kind::Pending);assert!(retry.trace.commands.is_empty());assert_eq!(heaven_rows(&path),old);
    let other=run_heaven(heaven_fixture(only_heaven("sweep"),9,Some(run.source.clone()),NOW).await,HeavenWorld::new(9),HeavenFault::None).await;assert_eq!(other.batch.unwrap().results[0].kind,Kind::Completed);
    let rows=heaven_rows(&path);assert_eq!(rows.len(),2);assert_eq!(rows[0],old[0]);assert_eq!(rows[1]["state"],"complete");
}
#[tokio::test]
async fn heaven_complete_native_rows_allow_actual_store_update_guard_and_preserve_one_db_lock(){
    let run=run_heaven(heaven_fixture(only_heaven("sweep"),7,None,NOW).await,HeavenWorld::new(7),HeavenFault::None).await;assert_eq!(run.batch.unwrap().results[0].done,1);
    let path=run.source.join("diamond_spending.sqlite3");let raw=fs::read(&path).unwrap();let guard=run.settings.guildboss_replacement_guard().unwrap();guard.recheck().unwrap();
    let second=Connection::open(&path).unwrap();second.busy_timeout(Duration::ZERO).unwrap();assert!(second.execute_batch("BEGIN IMMEDIATE").is_err());drop(second);guard.recheck().unwrap();drop(guard);assert_eq!(fs::read(path).unwrap(),raw);
}
#[tokio::test]
async fn heaven_after_handed_and_final_socket_cancellation_prove_original_not_sent(){for point in ["after-handed","before-socket-enter","at-socket-enter"]{
    crate::transport::heaven_native::set_test_hook(point,Box::new(|cancel|cancel.cancel()));let run=run_heaven(heaven_fixture(only_heaven("sweep"),7,None,NOW).await,HeavenWorld::new(7),HeavenFault::None).await;
    assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());let rows=heaven_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"not_sent");assert!(rows[0]["wire"].is_null());}}
#[tokio::test]
async fn heaven_real_wire_sql_wait_rechecks_cancel_and_equal_byte_source_before_socket(){for change in [false,true]{
    let fixture=heaven_fixture(only_heaven("sweep"),7,None,NOW).await;let path=fixture.source.join("diamond_spending.sqlite3");let source=fixture.source.clone();let(done,wait)=std::sync::mpsc::channel();
    crate::transport::heaven_native::set_test_hook("wire-sql",Box::new(move|cancel|{let db=Connection::open(&path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));if change{equal_replace(&source.join("task_params.json"));}else{cancel.cancel();}db.execute_batch("ROLLBACK").unwrap();done.send(()).unwrap();});}));
    let run=run_heaven(fixture,HeavenWorld::new(7),HeavenFault::None).await;wait.recv_timeout(Duration::from_secs(5)).unwrap();assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert_eq!(heaven_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"not_sent");
}}
#[tokio::test]
async fn heaven_each_actual_commit_boundary_recovers_without_duplicate_confirmed_prefix(){for phase in ["reserved","handed","wire_entered","ack","complete"]{
    crate::transport::heaven_native::set_test_hook("before-journal-create",Box::new(move|cancel|{crate::transport::heaven_native::set_commit_fixture(phase,Box::new(move||cancel.cancel()));}));
    let run=run_heaven(heaven_fixture(only_heaven("sweep"),7,None,NOW).await,HeavenWorld::new(7),HeavenFault::None).await;let batch=run.batch.unwrap();let rows=heaven_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1,"{phase}");
    match phase{"reserved"|"handed"|"wire_entered"=>{assert!(run.trace.writes.is_empty());assert_eq!(rows[0]["state"],"not_sent");assert_eq!(batch.results[0].done,0);},"ack"=>{assert_eq!(rows[0]["state"],"ack");assert_eq!(batch.results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);},_=>{assert_eq!(rows[0]["state"],"complete");assert_eq!(batch.results[0].done,1);assert_eq!(run.trace.writes.len(),1);}}
}}
#[tokio::test]
async fn heaven_generic_session_without_sealed_owner_rejects_all_four_writes(){for command in [25215,25231,25217,25208]{
    let(session,mut actor,mut peer,_,_)=crate::transport::close_diagnostic_tests::seeded_actor274(7,NOW).await;actor.heartbeat_interval=Duration::from_secs(600);
    let body=match command{25215=>json!({"id":1,"award_id":1}),25231=>json!({"group_id":1,"id":1}),25217=>json!({"group_id":2,"times":1,"recruit_type":1}),_=>json!({"id":1,"order_id":10})};
    let caller=async{let error=session.request(Codec::bundled().unwrap(),crate::transport::RequestSpec{command,expected:command,effect:crate::transport::Effect::Mutation,timeout:Duration::from_secs(6)},&body,&CancellationToken::new()).await.unwrap_err();assert_eq!(error.outcome,crate::transport::Outcome::NotSent);session.close().await;};
    let observed=async{let mut bytes=Vec::new();peer.read_to_end(&mut bytes).await.unwrap();bytes};let((),(),bytes)=tokio::join!(Box::pin(caller),actor.run(),Box::pin(observed));assert!(bytes.is_empty());
}}
#[tokio::test]
async fn heaven_normal_saved_batch_uses_prepared_source_and_original_native_actor(){
    let _entry=crate::tasks::recruit_entry180_fixture::HeavenEntry::enter();let fixture=heaven_fixture(only_heaven("sweep"),7,None,NOW).await;
    let Fixture{root,source,accounts,settings:_,authority,actor,peer,native_started}=fixture;let store=AccountStore::new(accounts);let saved=store.snapshot().unwrap();let selected=store.select_batch(saved.revision.as_deref(),&[saved.accounts[0].id.clone()]).unwrap();
    let(service,admission,http)=authority.recruit180_into_service();http.repeat_first_pending_for_fixture(1);let controller=crate::batch::Controller::connected_recruit180_fixture(service);
    let id=controller.start(crate::batch::Request{accounts:selected,mode:crate::batch::Mode::Tasks,concurrency:1,keys:vec!["heaven".into()],admission}).unwrap();let mut peer=peer.unwrap();let mut world=HeavenWorld::new(7);
    let work=async{tokio::time::timeout(Duration::from_secs(95),async{loop{if !controller.snapshot().await.active{break;}tokio::time::sleep(Duration::from_millis(20)).await;}}).await.unwrap();controller.disconnect_all(&id).await.unwrap();};
    let((),(),trace)=tokio::join!(Box::pin(work),actor.unwrap().run(),Box::pin(heaven_peer(&mut peer,&mut world,HeavenFault::None,native_started)));let state=controller.snapshot().await;
    assert_eq!(state.rows[0].status,crate::batch::Status::Completed);assert_eq!(state.rows[0].results[0].done,1);assert!(state.rows[0].remaining.is_empty());assert_eq!(trace.writes.len(),1);assert_eq!(http.completed().0,0);assert_eq!(heaven_rows(&source.join("diamond_spending.sqlite3")).len(),1);drop(root);
}

async fn heaven_first_read_lifecycle(cancel:bool){
    let _entry=crate::tasks::recruit_entry180_fixture::HeavenEntry::enter();let mut options=heaven_options();options["dry_run"]=json!(true);let fixture=heaven_fixture(options,7,None,NOW).await;
    let before=fs::read(fixture.source.join("task_params.json")).unwrap();let saved=fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let Fixture{root,source,accounts:_,settings:_,authority,actor,peer,native_started}=fixture;let(service,execution,http)=authority.arena315_into_service().await;let actor=actor.unwrap();
    let observer=Observer{connected:actor.status.subscribe(),stop:actor.stop.clone(),activity_epoch:actor.activity_epoch.clone(),inventory_epoch:actor.inventory_epoch.clone(),diagnostic:actor.diagnostic.clone()};
    let seen=Arc::new(tokio::sync::Notify::new());let release=Arc::new(tokio::sync::Notify::new());let mut world=HeavenWorld::new(7);world.read_seen=Some(seen.clone());world.late_release=Some(release.clone());let mut peer=peer.unwrap();
    let caller=async{let first=service.run_admitted_tasks(vec!["heaven".into()],7,7,"ns_300".into(),execution.clone());tokio::pin!(first);
        let result=if cancel{tokio::select!{biased;_=seen.notified()=>{},result=&mut first=>panic!("first read returned before real cancellation: {result:?}"),};service.cancel();first.await}else{first.await};
        assert_eq!(result.unwrap().results[0].done,0);tokio::time::timeout(Duration::from_secs(1),async{while observer.is_connected(){tokio::task::yield_now().await;}}).await.unwrap();
        release.notify_one();assert!(service.run_admitted_tasks(vec!["heaven".into()],7,7,"ns_300".into(),execution).await.is_err());service.disconnect().await;};
    let((),(),trace)=tokio::join!(Box::pin(caller),actor.run(),Box::pin(heaven_peer(&mut peer,&mut world,if cancel{HeavenFault::ReadCancel}else{HeavenFault::ReadTimeout},native_started)));
    assert!(trace.writes.is_empty());assert_eq!(trace.commands.iter().filter(|c|**c==25200).count(),1);assert!(heaven_rows(&source.join("diamond_spending.sqlite3")).is_empty());assert_eq!(http.completed().0,0);
    assert_eq!(fs::read(source.join("task_params.json")).unwrap(),before);assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),saved);
}
#[tokio::test]
async fn heaven_first_read_timeout_closes_original_socket_before_late_reply_or_second_service_execution(){heaven_first_read_lifecycle(false).await;}
#[tokio::test]
async fn heaven_actual_service_cancel_after_sent_read_closes_before_late_same_command(){heaven_first_read_lifecycle(true).await;}
#[tokio::test]
async fn heaven_two_completed_previews_keep_same_original_connection_without_attempt_or_parameters_change(){
    let _entry=crate::tasks::recruit_entry180_fixture::HeavenEntry::enter();let mut options=heaven_options();options["dry_run"]=json!(true);let fixture=heaven_fixture(options,7,None,NOW).await;
    let params=fs::read(fixture.source.join("task_params.json")).unwrap();let saved=fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let Fixture{root,source,accounts:_,settings:_,authority,actor,peer,native_started}=fixture;let(service,execution,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(1);let actor=actor.unwrap();
    let observer=Observer{connected:actor.status.subscribe(),stop:actor.stop.clone(),activity_epoch:actor.activity_epoch.clone(),inventory_epoch:actor.inventory_epoch.clone(),diagnostic:actor.diagnostic.clone()};let mut peer=peer.unwrap();let mut world=HeavenWorld::new(7);
    let caller=async{for _ in 0..2{let batch=service.run_admitted_tasks(vec!["heaven".into()],7,7,"ns_300".into(),execution.clone()).await.unwrap();assert_eq!(batch.results[0].done,0);assert_eq!(batch.results[0].kind,Kind::Queried);assert!(observer.is_connected());}service.disconnect().await;};
    let((),(),trace)=tokio::join!(Box::pin(caller),actor.run(),Box::pin(heaven_peer(&mut peer,&mut world,HeavenFault::None,native_started)));let(remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),3);assert_eq!(requests[0],requests[2]);assert_ne!(requests[0],requests[1]);
    assert!(trace.writes.is_empty());assert!(!source.join("diamond_spending.sqlite3").exists());assert_eq!(fs::read(source.join("task_params.json")).unwrap(),params);assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),saved);
}

#[tokio::test]
async fn heaven_explicit_rejection_is_terminal_only_after_independent_unchanged_state_and_resources(){for phase in ["chapter","progress","sweep"]{for debit in [false,true]{
    let run=run_heaven(heaven_fixture(only_heaven(phase),7,None,NOW).await,HeavenWorld::new(7),if debit{HeavenFault::RejectedDebit}else{HeavenFault::Rejected}).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,0);assert_eq!(run.trace.writes.len(),1);
    let rows=heaven_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);if debit{assert_eq!(batch.results[0].kind,Kind::Pending);assert_ne!(rows[0]["state"],"complete");}else{assert_eq!(batch.results[0].kind,Kind::Failed);assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["known"]["facts"]["rejected"],true);}
}}}

#[tokio::test]
async fn heaven_no_confirmed_three_star_target_preserves_count_without_auto_challenge_or_attempt(){
    let mut world=HeavenWorld::new(7);world.weak_stars=true;world.chapters[0]["all_star"]=json!(10);world.chapters[0]["award_info"]=json!([{"id":1,"flag":2},{"id":2,"flag":0},{"id":3,"flag":0}]);
    let run=run_heaven(heaven_fixture(only_heaven("sweep"),7,None,NOW).await,world,HeavenFault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Failed);assert_eq!(batch.results[0].done,0);assert!(run.trace.writes.is_empty());assert!(!run.trace.commands.contains(&25205));assert!(!run.trace.commands.contains(&25207));assert!(!run.source.join("diamond_spending.sqlite3").exists());
}
#[tokio::test]
async fn heaven_actual_shared_free_cooldown_consumes_one_group_without_an_invented_second_draw(){
    let mut world=HeavenWorld::new(7);world.shared_cooldown=true;for row in world.prayer["recruit_list"].as_array_mut().unwrap(){row["reset_time"]=json!(0);}
    let run=run_heaven(heaven_fixture(only_heaven("draw"),7,None,NOW).await,world,HeavenFault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(run.trace.writes[0],(25217,json!({"group_id":2,"times":1,"recruit_type":1})));
    let rows=heaven_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["known"]["facts"]["after"]["prayer"]["recruit_list"][0]["day_count"],0);assert_eq!(rows[0]["known"]["facts"]["after"]["prayer"]["recruit_list"][0]["all_award_count"],40);
}

#[tokio::test]
async fn heaven_native_zero_instance_asset_prayer_reward_confirms_actual_holy_equipment_currency(){
    let run=run_heaven(heaven_fixture(only_heaven("draw"),7,None,NOW).await,HeavenWorld::new(7),HeavenFault::AssetReward).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,2);assert_eq!(run.trace.writes.len(),2);
    for row in heaven_rows(&run.source.join("diamond_spending.sqlite3")){assert_eq!(row["state"],"complete");assert_eq!(row["known"]["facts"]["rewards"]["28"],3);assert_eq!(row["known"]["facts"]["after"]["assets"]["holy_eqm_coin"].as_u64().unwrap()-row["known"]["facts"]["before"]["assets"]["holy_eqm_coin"].as_u64().unwrap(),3);}
}

#[tokio::test]
async fn heaven_old_shared_heavenruins_unknown_fence_is_preserved_without_new_native_attempt(){
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"heaven":heaven_options()})).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();let original=serde_json::to_vec(&json!({"schema":1,"enabled":false,"roles":{(identity):{"daily_state":"done","daily_blocked":{"heavenruins":"original unknown result"}}}})).unwrap();fs::write(source.join("unattended.json"),&original).unwrap();
    let run=run_heaven(heaven_fixture(heaven_options(),7,Some(source.clone()),NOW).await,HeavenWorld::new(7),HeavenFault::None).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Failed);assert!(run.trace.writes.is_empty());assert!(!source.join("diamond_spending.sqlite3").exists());assert_eq!(fs::read(source.join("unattended.json")).unwrap(),original);
}

#[tokio::test]
async fn combination_heaven_unknown_blocks_all_real_reserve_and_foreign_checks_across_role_alias(){
    let run=run_heaven(heaven_fixture(only_heaven("sweep"),7,None,NOW).await,HeavenWorld::new(7),HeavenFault::MissingAck).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);
    let path=run.source.join("diamond_spending.sqlite3");let before=fs::read(&path).unwrap();
    crate::economic::assert_combination_pending_original(&path,7,"ns_300",true);
    crate::economic::assert_combination_pending_original(&path,9,"ns_300",false);
    assert_eq!(fs::read(&path).unwrap(),before);assert!(run.settings.guildboss_replacement_guard().is_err());
}

#[tokio::test]
async fn combination_heaven_real_free_prayer_replays_equipment_home_and_pet_pushes_with_full_metadata(){
    for(fault,command)in[(HeavenFault::EquipmentPush,10501u16),(HeavenFault::EquipmentUpdate,10501),(HeavenFault::HomePush,10502),(HeavenFault::PetPush,10503)]{
        let mut options=only_heaven("draw");options["max_draw"]=json!(1);
        let run=run_heaven(heaven_fixture(options,7,None,NOW).await,HeavenWorld::new(7),fault).await;
        let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed,"{fault:?}: {}",batch.results[0].detail);assert_eq!(batch.results[0].done,1);assert_eq!(run.trace.writes.len(),1);
        let rows=heaven_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");
        let items=rows[0]["known"]["facts"]["after"]["bags"][command.to_string()]["items"].as_object().unwrap();
        let row=items.values().find(|row|row["base_id"]==99110303).unwrap();if command==10501{assert_eq!(row["gemstones"],json!([{"lev":4}]));assert_eq!(row["holy_eqm_attr"],json!([{"pos":1,"attr_id":6,"attr_val":88}]));}
    }
}
#[tokio::test]
async fn combination_heaven_intermediate_equipment_metadata_or_full_wallet_bag_debit_never_heals(){
    for fault in[HeavenFault::EquipmentMetadata,HeavenFault::FullGoldRefund,HeavenFault::FullBagRefund]{
        let run=run_heaven(heaven_fixture(only_heaven("draw"),7,None,NOW).await,HeavenWorld::new(7),fault).await;
        let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending,"{fault:?}");assert_eq!(batch.results[0].done,0);assert_eq!(run.trace.writes.len(),1);
        let rows=heaven_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");
    }
}

async fn combination_heaven_daily_fixture(options:Value,rid:u32,shared:Option<PathBuf>,epoch:u32)->Fixture{
    let root=tempfile::tempdir().unwrap();let source=shared.unwrap_or_else(||root.path().join("legacy"));
    if !source.exists(){fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"heaven":options})).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();}
    let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();
    let folder=root.path().join("accounts");fs::create_dir(&folder).unwrap();let accounts=folder.join("accounts.protected");let store=AccountStore::new(accounts.clone());
    let mut row=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);row.binding=Some(Binding{rid,server_id:"ns_300".into(),name:"Fixture".into()});let saved=store.add(None,row).unwrap();
    let id=saved.accounts[0].id.clone();let selection=store.select_batch(saved.revision.as_deref(),&[id.clone()]).unwrap();let guard=selection.guard_for(&id).unwrap().unwrap();
    let saved=settings.snapshot().unwrap();let mut care=saved.care;
    care["daily"]["enabled"]=json!(true);care["daily"]["time"]=json!("00:00");care["daily"]["catch_up"]=json!(true);
    for key in["gem","goldtouch","exploration","dispatch"]{care[key]["enabled"]=json!(false);}care["dispatch"]["idle_enabled"]=json!(false);
    settings.save_care(saved.revision.as_deref(),None,care).unwrap();
    let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,epoch).await;actor.heartbeat_interval=Duration::from_secs(600);
    let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role=crate::login::gateway::Role{rid,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    Fixture{root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}
#[inline(never)]
fn combination_heaven_service_case(unknown:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>> {Box::pin(async move{
    use crate::care::runtime_store::Store as RuntimeStore;
    let Fixture{root,source,accounts,settings,authority,actor,peer,native_started}=combination_heaven_daily_fixture(only_heaven("sweep"),7,None,NOW).await;
    let(service,admission,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(1);let account_store=AccountStore::new(accounts);let all=account_store.snapshot().unwrap();
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let day=chrono::DateTime::from_timestamp(i64::from(NOW),0).unwrap().with_timezone(&chrono::FixedOffset::east_opt(28800).unwrap()).format("%Y-%m-%d").to_string();
    let mut ledger=json!({"schema":1,"enabled":true,"roles":{}});
    ledger["roles"][&identity]=json!({"daily_day":day,"daily_state":"done","daily_next_at":NOW-1,"daily_retry":["heaven"],"daily_attempts":1,"daily_attempt_day":day,"daily_blocked":{}});
    let runtime_path=root.path().join("caretaker.protected");fs::write(&runtime_path,crate::credentials::protect(&serde_json::to_vec(&json!({"schema":1,"state":ledger,"pending":null})).unwrap()).unwrap()).unwrap();
    let runtime=RuntimeStore::new(runtime_path).unwrap();let before=runtime.snapshot().unwrap();let saved=settings.snapshot().unwrap();let original=admission.daily_complete_original().unwrap();
    let plan=before.ledger.plan_native_complete_v8(&all.accounts,&saved.care,i64::from(NOW),&original).unwrap().unwrap();assert!(plan.daily_native_keys315(&identity).unwrap().contains(&"heaven".to_owned()));
    let selection=account_store.select_batch(all.revision.as_deref(),&plan.account_ids()).unwrap();let reservation=runtime.reserve_selected(before.revision.as_deref(),&plan,&selection).unwrap();
    let execution=runtime.bind_daily190(&reservation,&plan,&admission,&selection).unwrap();let guard=selection.guard_for(&all.accounts[0].id).unwrap().unwrap();
    let role=crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};let owner=execution.select(guard,"recruit71","gjx",&role).unwrap();
    let(_,selected)=selection.into_iter().next().unwrap();service.recruit180_connected_selected_fixture(selected).await.unwrap();
    let params=fs::read(source.join("task_params.json")).unwrap();let protected=fs::read(root.path().join("settings.protected")).unwrap();
    let mut peer=peer.unwrap();let mut world=HeavenWorld::new(7);world.split_initial_role_reply=true;
    let fault=if unknown{HeavenFault::MissingAck}else{HeavenFault::None};
    let caller=async{
        
        let run=service.run_daily_complete_step_v8(7,admission.clone(),owner.clone(),"heaven".into()).await.unwrap();
        let duplicate=service.run_daily_complete_step_v8(7,admission.clone(),owner.clone(),"heaven".into()).await;assert!(duplicate.is_err());if !unknown{assert!(duplicate.err().unwrap().contains("完整日常步骤"));}service.disconnect().await;run
    };
    let(run,(),trace)=tokio::join!(Box::pin(caller),actor.unwrap().run(),Box::pin(heaven_peer(&mut peer,&mut world,fault,native_started)));
    assert!(trace.commands.contains(&10400));let(remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),3);assert_eq!(requests[0],requests[requests.len()-1]);assert_ne!(requests[0],requests[1]);assert_eq!(fs::read(source.join("task_params.json")).unwrap(),params);assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),protected);
    if unknown{assert!(run.pending);assert_eq!(run.summary.kind,Kind::Pending);assert!(owner.complete_step_reported_v8("heaven").unwrap().is_none());assert!(execution.settle(&reservation).is_err());assert!(runtime.snapshot().unwrap().has_pending());assert_eq!(trace.writes.len(),1);}
    else{assert!(!run.pending,"{}",run.summary.detail);assert!(run.summary.done>0,"{}; commands={:?}",run.summary.detail,trace.commands);assert!(!trace.writes.is_empty());let report=owner.complete_step_reported_v8("heaven").unwrap().unwrap();assert_eq!(report.disposition(),crate::daily_complete::StepDisposition::Confirmed);}

})}
#[tokio::test]
async fn combination_heaven_actual_v8_service_reports_real_private_native_facts_once(){combination_heaven_service_case(false).await;}
#[tokio::test]
async fn combination_heaven_actual_v8_service_unknown_preserves_started_and_store_reservation(){combination_heaven_service_case(true).await;}

/// Actual saved service + native peer donor, with its original role alias.
#[inline(never)]
pub(super) fn heaven_pending_for_bossrealm(rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=(tempfile::TempDir,PathBuf)>>>{Box::pin(heaven_pending_for_bossrealm_inner(rid))}
async fn heaven_pending_for_bossrealm_inner(rid:u32)->(tempfile::TempDir,PathBuf){
    let f=heaven_co_original_alias_fixture(only_heaven("chapter"),rid,None,NOW).await;
    let _entry=crate::tasks::recruit_entry180_fixture::HeavenEntry::enter();
    let Fixture{root,source,accounts:_,settings:_,authority,actor,peer,native_started}=f;
    let(service,execution,http)=authority.arena315_into_service().await;
    let account="heaven-combination-alias";
    // The alias fixture already holds this exact saved account and its real
    // AccountGuard/OS lease. Reacquiring the same lease here conflicts with
    // that original owner before the native donor can run.
    let mut peer=peer.unwrap();let mut world=HeavenWorld::new(rid);
    let caller=async{let batch=service.run_admitted_tasks(vec!["heaven".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;batch};
    let(batch,(),trace)=tokio::join!(Box::pin(caller),actor.unwrap().run(),Box::pin(heaven_peer(&mut peer,&mut world,HeavenFault::MissingAck,native_started)));
    let row=&batch.as_ref().unwrap().results[0];assert_eq!(row.kind,Kind::Pending,"{}; commands={:?} writes={:?}",row.detail,trace.commands,trace.writes);assert_eq!(trace.writes.len(),1);assert_eq!(http.completed().0,0);
    let identity=crate::spending::identity(account,Channel::Gjx.id(),rid,"ns_300").unwrap();let path=source.join("diamond_spending.sqlite3");
    assert!(crate::economic::Journal::for_role(&path,&identity,rid,"ns_300").unwrap().heaven_pending().unwrap());
    (root,path)
}

#[path="bossrealm_heaven_combination_tests.rs"]mod bossrealm_combination;

#[path="bossrealm_r2_heaven_post_lock_tests.rs"]mod bossrealm_r2_post_lock;

#[path="endless2_r2_heaven_post_lock_tests.rs"]mod endless2_r2_post_lock;

// Initial saved alias must precede AccountGuard/source custody capture.
async fn heaven_co_original_alias_fixture(options:Value,rid:u32,shared:Option<PathBuf>,epoch:u32)->Fixture{
    let root=tempfile::tempdir().unwrap();let source=shared.unwrap_or_else(||root.path().join("legacy"));
    if !source.exists(){fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"heaven":options})).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();}
    let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();
    let folder=root.path().join("accounts");fs::create_dir(&folder).unwrap();let accounts=folder.join("accounts.protected");let store=AccountStore::new(accounts.clone());
    let mut row=NewAccount::temporary("heaven-combination-alias".into(),"synthetic-password".into(),Channel::Gjx);row.binding=Some(Binding{rid,server_id:"ns_300".into(),name:"Fixture".into()});let saved=store.add(None,row).unwrap();
    let id=saved.accounts[0].id.clone();let selection=store.select_batch(saved.revision.as_deref(),&[id.clone()]).unwrap();let guard=selection.guard_for(&id).unwrap().unwrap();
    let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,epoch).await;actor.heartbeat_interval=Duration::from_secs(600);
    let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role=crate::login::gateway::Role{rid,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    let authority=authority.economic_combination_saved_account(&root.path().join("leases"),"heaven-combination-alias").await;
    Fixture{root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}

#[path="heavenruins_native_tests.rs"]mod ruins_route;

#[tokio::test]
async fn heaven_slow_native_resource_boundary_keeps_current_full_delivery_and_canonical_reads(){
    let f=heaven_fixture(only_heaven("chapter"),7,None,NOW).await;let mut world=HeavenWorld::new(7);world.bag_delay=Some(Duration::from_millis(2700));
    let run=run_heaven(f,world,HeavenFault::None).await;let row=&run.batch.as_ref().unwrap().results[0];assert_eq!(row.kind,Kind::Completed,"{}; commands={:?}",row.detail,run.trace.commands);assert_eq!(row.done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(run.trace.writes[0].0,25215);
    let records=heaven_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records.len(),1);assert_eq!(records[0]["state"],"complete");
    for reads in [&records[0]["before"]["reads"],&records[0]["known"]["reads"]]{let commands=reads.as_array().unwrap().iter().map(|r|r["command"].as_u64().unwrap()as u16).collect::<Vec<_>>();assert!(commands.windows(4).any(|v|v==[1199,10500,10501,1199]));assert!(commands.windows(4).any(|v|v==[10502,10503,10300,1199]));}
    let identity=crate::spending::identity("recruit71",Channel::Gjx.id(),7,"ns_300").unwrap();assert!(!crate::economic::Journal::for_role(&run.source.join("diamond_spending.sqlite3"),&identity,7,"ns_300").unwrap().heaven_pending().unwrap());
}
#[tokio::test]
async fn heaven_slow_native_resource_source_replacement_refuses_before_reservation_or_write(){
    let f=heaven_fixture(only_heaven("chapter"),7,None,NOW).await;let mut world=HeavenWorld::new(7);world.bag_delay=Some(Duration::from_millis(2700));world.bag_source_change=Some(f.source.join("task_params.json"));
    let run=run_heaven(f,world,HeavenFault::None).await;let row=&run.batch.as_ref().unwrap().results[0];assert_eq!(row.kind,Kind::Failed,"{}",row.detail);assert_eq!(row.done,0);assert!(run.trace.writes.is_empty());assert!(!run.source.join("diamond_spending.sqlite3").exists());
}
#[tokio::test]
async fn heaven_original_alias_donor_reaches_one_native_unknown_before_boss_handoff(){
    let(_root,path)=heaven_pending_for_bossrealm(7).await;let records=heaven_rows(&path);assert_eq!(records.len(),1);assert_eq!(records[0]["state"],"wire_entered");assert_eq!(records[0]["before"]["account"],"heaven-combination-alias");assert_eq!(records[0]["before"]["role"]["rid"],7);assert!(records[0]["known"].is_null());
}
