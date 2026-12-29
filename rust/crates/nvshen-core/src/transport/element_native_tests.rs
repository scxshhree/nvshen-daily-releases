//! Real saved AccountStore/Store/Actor TCP/temporary SQLite definitions: UNCOMPILED/UNRUN.
use super::*;
use crate::free_rewards::Kind;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum ElementFault{None,MissingAck,SecondMissingAck,Rejected,RejectedDebit,MissingSettlement,ForeignBattle,ForeignBattleTeam,DuplicateInit,DuplicateAck,Loss,
    WrongCount,MissingReward,WrongReward,ExtraDebit,Refund,ForeignRole,SourceAfterAck,MalformedBefore,PartialBefore,LateWallet,Closed,InsufficientCamp,PrimarySilent,PrimaryPartial,PrimaryMalformed,PrimaryEof,PrimaryLateTail,AnimatedSecondInit,RewardVia10512,ClockRollbackRefresh,ClockNextDayRefresh,FallbackPreparedChanged,FinalStateChanged}
struct ElementWorld{rid:u32,element:Value,wallet:Value,heroes:Vec<Value>,items:Vec<Value>,fights:u32,sweeps:u32,buys:u32,skip:bool,now:u32}
fn element_row(command:u16,bid:u32,quantity:u32,id:u32)->Value{let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv[&command.to_string()].iter().find(|f|f.name=="item_list").unwrap().fields;
    let mut row=defaults(fields);row["id"]=json!(id);row["base_id"]=json!(bid);row["quantity"]=json!(quantity);row["pos"]=json!(id);row}
impl ElementWorld{
    fn new(rid:u32)->Self{
        let codec=Codec::bundled().unwrap();let rules:Value=serde_json::from_str(include_str!("../../../../data/element-native-rules.json")).unwrap();
        let camps=rules["partnerCamp"].as_object().unwrap();let mut bids=Vec::new();for camp in [3,3,1,2,4,5]{bids.push(camps.iter().find(|(bid,c)|**c==camp&&!bids.contains(&bid.parse::<u32>().unwrap())).unwrap().0.parse::<u32>().unwrap());}
        let fields=&codec.schema.recv["11025"].iter().find(|f|f.name=="partners").unwrap().fields;
        let heroes=bids.into_iter().enumerate().map(|(i,bid)|{let mut row=defaults(fields);row["partner_id"]=json!(i+1);row["bid"]=json!(bid);row["lev"]=json!(100);row["star"]=json!(5);row["power"]=json!(10000-i);row}).collect();
        let mut wallet=ArenaWorld235::new(1).wallet;wallet["lev"]=json!(100);wallet["gold"]=json!(10000);wallet["red_gold"]=json!(400);
        Self{rid,element:json!({"day":6,"num":2,"buy_num":0,"pr_buy_num":0,"refresh_time":0,"list":(1..=5).map(|t|json!({"type":t,"group":if t==1{1}else{0},"boss_id":0,"endtime":if t==1{NOW+600}else{0}})).collect::<Vec<_>>()}),wallet,heroes,items:vec![],fights:0,sweeps:0,buys:0,skip:true,now:NOW}
    }
    fn role(&self,fault:ElementFault)->Value{json!({"rid":if fault==ElementFault::ForeignRole{self.rid+1}else{self.rid},"srv_id":"ns_300","name":"Fixture","lev":self.wallet["lev"],"vip_lev":0})}
    fn reward(&mut self,boss:u32,sweep:bool,fault:ElementFault)->Vec<Value>{
        let rules:Value=serde_json::from_str(include_str!("../../../../data/element-native-rules.json")).unwrap();let rows=rules["groups"]["1"][boss.to_string()][if sweep{"auto_reward"}else{"first_reward"}].as_array().unwrap();
        let mut result=Vec::new();for pair in rows{let bid=pair[0].as_u64().unwrap()as u32;let qty=pair[1].as_u64().unwrap()as u32;
            let id=800+bid;let quantity=self.items.iter().find(|r|r["base_id"]==bid).map_or(0,|r|r["quantity"].as_u64().unwrap()as u32)+qty+u32::from(fault==ElementFault::WrongReward);
            if fault!=ElementFault::MissingReward{self.items.retain(|r|r["base_id"]!=bid);self.items.push(element_row(10500,bid,quantity,id));}
            result.push(json!({"bid":bid,"is_bind":0,"num":qty,"id":id}));}result
    }
}
#[derive(Default)]struct ElementTrace{commands:Vec<u16>,writes:Vec<(u16,Value)>,controls:Vec<u16>}
async fn element_peer(peer:&mut TcpStream,w:&mut ElementWorld,fault:ElementFault,started:Instant,source:&Path)->ElementTrace{
    element_peer_until(peer,w,fault,started,source,false).await
}
async fn element_peer_until(peer:&mut TcpStream,w:&mut ElementWorld,fault:ElementFault,started:Instant,source:&Path,handoff_after_sweep:bool)->ElementTrace{
    let mut trace=ElementTrace::default();let mut target=1u32;
    loop{
        let mut head=[0;4];if tokio::time::timeout(Duration::from_secs(95),peer.read_exact(&mut head)).await.expect("original90s watchdog").is_err(){break;}
        let size=u32::from_be_bytes(head)as usize;assert!((2..16*1024*1024).contains(&size));let mut raw=vec![0;size];if peer.read_exact(&mut raw).await.is_err(){break;}
        let command=u16::from_be_bytes(raw[..2].try_into().unwrap());if command==1197{continue;}let request=Request111{command,body:raw[2..].to_vec(),complete:true,signature:needs_signature(command)};let value=decoded(&request);trace.commands.push(command);
        let changed=!trace.writes.is_empty();let mut reply=match command{
            10400=>frame(10400,json!({"quest_list":crate::tasks::daily_task_ids().into_iter().map(|id|json!({"id":id,"finish":0,"accept_time":10,"progress":[]})).collect::<Vec<_>>()})),
            20300=>frame(20300,json!({"activity_box":([25,50,75,100].map(|activity|json!({"activity":activity})).to_vec())})),
            1199=>{let sampled=w.now+started.elapsed().as_secs()as u32;
                let sampled=if trace.commands.contains(&10503)&&!trace.commands.contains(&11025){
                    match fault{ElementFault::ClockRollbackRefresh=>w.now-30,ElementFault::ClockNextDayRefresh=>w.now+86400,_=>sampled}
                }else{sampled};frame(1199,json!({"time":sampled}))},
            10300=>{let mut out=frame(10301,w.role(if changed{fault}else{ElementFault::None}));out.extend(frame(10302,w.wallet.clone()));if changed&&fault==ElementFault::LateWallet{out.extend(frame(10305,json!({"assets":[{"label":3,"val":9999}]})));}out},
            25000=>{let mut state=w.element.clone();if fault==ElementFault::Closed{state["list"][0]["endtime"]=json!(NOW-1);}
                if matches!(fault,ElementFault::FallbackPreparedChanged|ElementFault::FinalStateChanged)&&trace.commands.iter().filter(|command|**command==25000).count()>1{state["num"]=json!(state["num"].as_u64().unwrap()+1);}frame(25000,state)},
            10500=>frame(10500,json!({"volume":100,"open_times":0,"item_list":w.items})),
            10501|10502|10503=>frame(command,json!({"volume":100,"open_times":0,"item_list":[]})),
            11025=>{
                if matches!(fault,ElementFault::PrimarySilent|ElementFault::FallbackPreparedChanged) {continue;}
                if !changed {
                    match fault {
                        ElementFault::PrimarySilent=>continue,
                        ElementFault::PrimaryEof=>{let _=peer.shutdown().await;break;},
                        ElementFault::PrimaryPartial|ElementFault::PrimaryLateTail=>{
                            let complete=frame(11025,json!({"sort_type":0,"num":100,"buy_num":0,"partners":w.heroes.clone()}));
                            let split=complete.len()-1;if peer.write_all(&complete[..split]).await.is_err(){break;}
                            if fault==ElementFault::PrimaryLateTail {tokio::time::sleep(Duration::from_secs(11)).await;let _=peer.write_all(&complete[split..]).await;}continue;
                        },
                        ElementFault::PrimaryMalformed=>{if peer.write_all(&codec::frame(11025,&[0]).unwrap()).await.is_err(){break;}continue;},
                        _=>{},
                    }
                }
                frame(11025,json!({"sort_type":0,"num":100,"buy_num":0,"partners":if fault==ElementFault::InsufficientCamp{vec![]}else{w.heroes.clone()}}))
            },
            11000=>{
                let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["11000"].iter().find(|field|field.name=="partners").unwrap().fields;
                let heroes=w.heroes.iter().map(|hero|{let mut row=defaults(fields);for field in fields {if let Some(value)=hero.get(&field.name){row[&field.name]=value.clone();}}row}).collect::<Vec<_>>();
                frame(11000,json!({"sort_type":0,"num":100,"buy_num":0,"partners":heroes}))
            },
            11211=>frame(11211,json!({"type":value["type"],"formation_type":11,"pos_info":[],"hallows_id":4})),
            20030=>frame(20030,json!({"is_in_combat":0})),
            25003=>{trace.writes.push((command,value));if fault==ElementFault::Rejected{frame(command,json!({"code":0,"msg":"rejected"}))}else{
                let rules:Value=serde_json::from_str(include_str!("../../../../data/element-native-rules.json")).unwrap();let next=w.element["buy_num"].as_u64().unwrap()+1;let normal=next<=2;
                let cost=if normal{rules["buy"][next.to_string()]["cost"].as_u64().unwrap()}else{rules["privilegeCost"][(w.element["pr_buy_num"].as_u64().unwrap()+1).to_string()].as_u64().unwrap()};
                w.wallet["gold"]=json!(w.wallet["gold"].as_u64().unwrap()-cost-u64::from(fault==ElementFault::ExtraDebit));let key=if normal{"buy_num"}else{"pr_buy_num"};w.element[key]=json!(w.element[key].as_u64().unwrap()+1);w.element["num"]=json!(1);w.buys+=1;
                if fault==ElementFault::MissingAck{continue;}let mut out=frame(command,json!({"code":1,"msg":""}));if fault==ElementFault::Refund{out.extend(frame(10305,json!({"assets":[{"label":3,"val":w.wallet["gold"].as_u64().unwrap()-1}]})));out.extend(frame(10305,json!({"assets":[{"label":3,"val":w.wallet["gold"]}]})));}out}},
            25001=>{target=value["boss_id"].as_u64().unwrap()as u32;assert_eq!(value["type"],1);assert_eq!(value["pos_info"].as_array().unwrap().len(),6);assert_eq!(value["hallows_id"],4);trace.writes.push((command,value.clone()));
                if fault==ElementFault::SourceAfterAck{equal_replace(&source.join("task_params.json"));}if fault==ElementFault::MissingAck{continue;}
                if matches!(fault,ElementFault::Rejected|ElementFault::RejectedDebit){if fault==ElementFault::RejectedDebit{w.wallet["gold"]=json!(9999);}frame(command,json!({"code":0,"msg":"rejected"}))}else{
                    let mut out=frame(command,json!({"code":1,"msg":""}));if fault==ElementFault::DuplicateAck{out.extend(out.clone());}
                    let codec=Codec::bundled().unwrap();let init_command=if w.skip{20013}else{20027};let fields=&codec.schema.recv[&init_command.to_string()].iter().find(|f|f.name=="objects").unwrap().fields;
                    let objects=value["pos_info"].as_array().unwrap().iter().map(|slot|{let mut row=defaults(fields);row["group"]=json!(1);row["owner_id"]=json!(if fault==ElementFault::ForeignBattleTeam{w.rid+1}else{w.rid});row["owner_srv_id"]=json!("ns_300");row["object_id"]=slot["id"].clone();row}).collect::<Vec<_>>();
                    let init=frame(init_command,json!({"combat_type":if fault==ElementFault::ForeignBattle{9}else{25},"objects":objects}));out.extend(&init);if fault==ElementFault::DuplicateInit{out.extend(init);}out}},
            25002=>{target=value["boss_id"].as_u64().unwrap()as u32;trace.writes.push((command,value));w.sweeps+=1;w.element["num"]=json!(w.element["num"].as_u64().unwrap()-1);w.reward(target,true,fault);
                if fault==ElementFault::MissingAck||fault==ElementFault::SecondMissingAck&&w.sweeps==2{continue;}frame(command,json!({"code":1,"msg":""}))},
            20001|20028=>{trace.controls.push(command);let mut out=frame(command,json!({"code":1,"msg":""}));out.extend(frame(20002,json!({"combat_type":25})));out},
            20019=>{trace.controls.push(command);if fault==ElementFault::AnimatedSecondInit&&trace.controls.iter().filter(|command|**command==20019).count()==1{
                let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["20020"].iter().find(|field|field.name=="objects").unwrap().fields;
                let request=&trace.writes[0].1;let objects=request["pos_info"].as_array().unwrap().iter().map(|slot|{let mut row=defaults(fields);row["group"]=json!(1);row["owner_id"]=json!(w.rid);row["owner_srv_id"]=json!("ns_300");row["object_id"]=slot["id"].clone();row}).collect::<Vec<_>>();frame(20020,json!({"combat_type":25,"objects":objects}))
            }else{frame(20004,json!({"combat_type":25}))}},
            20062|20005=>{trace.controls.push(command);if fault==ElementFault::MissingSettlement{if command==20062{if peer.write_all(&frame(20062,json!({"code":1,"msg":""}))).await.is_err(){break;}}continue;}
                let loss=fault==ElementFault::Loss;let rewards=if loss{vec![]}else{w.element["list"][0]["boss_id"]=json!(target);w.element["num"]=json!(w.element["num"].as_u64().unwrap()-1+u64::from(fault==ElementFault::WrongCount));w.fights+=1;w.reward(target,false,fault)};
                let mut out=if command==20062{frame(20062,json!({"code":1,"msg":""}))}else{vec![]};out.extend(frame(20006,json!({"combat_type":25,"result":if loss{2}else{1},"item_rewards":rewards})));
                if fault==ElementFault::RewardVia10512&&!loss{
                    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["10512"].iter().find(|field|field.name=="item_list").unwrap().fields;
                    let items=w.items.iter().map(|row|{let mut pushed=defaults(fields);for field in fields{if let Some(value)=row.get(&field.name){pushed[&field.name]=value.clone();}}pushed["storage"]=json!(1);pushed}).collect::<Vec<_>>();out.extend(frame(10512,json!({"item_list":items})));
                }out},
            _=>panic!("unowned Element command {command}"),
        };
        if !changed&&command==25000 {if fault==ElementFault::MalformedBefore{reply.push(0);let size=u32::from_be_bytes(reply[..4].try_into().unwrap())+1;reply[..4].copy_from_slice(&size.to_be_bytes());}if fault==ElementFault::PartialBefore{reply.truncate(3);}}
        if peer.write_all(&reply).await.is_err(){break;}
        if handoff_after_sweep&&w.sweeps==1&&trace.commands.ends_with(&[10300,1199]){break;}
    }trace
}

pub(super) async fn lobby_element_sweep_peer(
    peer:&mut TcpStream,started:Instant,source:&Path,rid:u32,now:u32,wallet:Value,items:&mut Vec<Value>,
) {
    let mut world=ElementWorld::new(rid);
    world.now=now;
    world.wallet=wallet;
    world.items=std::mem::take(items);
    world.element["list"][0]["boss_id"]=json!(10);
    world.element["list"][0]["endtime"]=json!(now+600);
    let trace=element_peer_until(peer,&mut world,ElementFault::None,started,source,true).await;
    assert_eq!(trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),[25002]);
    assert!(trace.controls.is_empty());
    assert_eq!(world.sweeps,1);
    *items=world.items;
}
async fn element_fixture(options:Value,rid:u32,shared:Option<PathBuf>,epoch:u32)->Fixture{
    let root=tempfile::tempdir().unwrap();let source=shared.unwrap_or_else(||root.path().join("legacy"));if !source.exists(){fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"element":options})).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();}
    let settings=Store::new(root.path().join("settings.protected"));let saved=settings.import_folder(None,&source).unwrap();let mut care=saved.care;care["spending"]["reserve"]=json!(0);care["spending"]["categories"]["other"]=json!(2000);settings.save_care(saved.revision.as_deref(),None,care).unwrap();
    let directory=root.path().join("accounts");fs::create_dir(&directory).unwrap();let accounts=directory.join("accounts.protected");let store=AccountStore::new(accounts.clone());
    let mut new=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);new.binding=Some(Binding{rid,server_id:"ns_300".into(),name:"Fixture".into()});let account=store.add(None,new).unwrap();let id=&account.accounts[0].id;
    let guard=store.select_batch(account.revision.as_deref(),std::slice::from_ref(id)).unwrap().guard_for(id).unwrap().unwrap();let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,epoch).await;actor.heartbeat_interval=Duration::from_secs(600);let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role=crate::login::gateway::Role{rid,server_id:"ns_300".into(),name:"Fixture".into(),level:100};let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    Fixture{root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}
struct ElementRun{batch:Result<crate::tasks::Batch,String>,trace:ElementTrace,root:tempfile::TempDir,source:PathBuf,settings:Store}
#[inline(never)]
fn run_element(f:Fixture,world:ElementWorld,fault:ElementFault)->std::pin::Pin<Box<dyn std::future::Future<Output=ElementRun>>>{Box::pin(run_element_inner(f,world,fault))}
async fn run_element_inner(f:Fixture,mut world:ElementWorld,fault:ElementFault)->ElementRun{
    let Fixture{root,source,accounts:_,settings,authority,actor,peer,native_started}=f;
    let(service,execution,_http)=authority.arena315_into_service().await;let mut peer=peer.unwrap();let rid=world.rid;
    let work=async{assert!(service.run_tasks(vec!["element".into()],7,rid,"ns_300".into(),execution.reward_admission().clone()).await.is_err());let result=service.run_admitted_tasks(vec!["element".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;result};
    let(batch,(),trace)=tokio::join!(Box::pin(work),actor.unwrap().run(),Box::pin(element_peer(&mut peer,&mut world,fault,native_started,&source)));ElementRun{batch,trace,root,source,settings}
}
fn element_options()->Value{json!({"challenge":true,"max_fight":1,"max_challenge":5,"sweep":false,"max_sweep":0,"buy_count":false,"buy_limit":0,"temple":1,"dry_run":false})}
pub(super) fn element_rows(path:&Path)->Vec<Value>{if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='element_attempts_v1')",[],|r|r.get(0)).unwrap();if !exists{return vec![];}let mut q=db.prepare("SELECT record_json FROM element_attempts_v1 ORDER BY rowid").unwrap();q.query_map([],|r|r.get::<_,String>(0)).unwrap().map(|s|serde_json::from_str(&s.unwrap()).unwrap()).collect()}

const ELEMENT_LOCAL_ACCOUNTS: [&str;2] = ["element-local-primary","element-local-alias"];

fn element_local_workspace(sweep:bool)->(tempfile::TempDir,PathBuf) {
    let root=tempfile::tempdir().unwrap();
    let settings=Store::new(root.path().join("settings.protected"));
    let saved=settings.create_local_workspace(None).unwrap();
    settings.save_task(saved.revision.as_deref(),"element",json!({
        "challenge":!sweep,"max_fight":1,"sweep":sweep,"max_sweep":1,"buy_count":false,"buy_limit":0
    })).unwrap();
    let source=settings.legacy_source().unwrap().unwrap();
    let accounts=AccountStore::new(root.path().join("accounts.protected"));
    let mut revision=None;
    for name in ELEMENT_LOCAL_ACCOUNTS {
        let mut row=NewAccount::temporary(name.into(),"synthetic-password".into(),Channel::Gjx);
        row.binding=Some(Binding {rid:7,server_id:"ns_300".into(),name:"Fixture".into()});
        revision=accounts.add(revision.as_deref(),row).unwrap().revision;
    }
    (root,source)
}

#[inline(never)]
fn run_element_local<'a>(
    root:&'a Path,source:&'a Path,name:&'static str,mut world:ElementWorld,fault:ElementFault,
)->std::pin::Pin<Box<dyn std::future::Future<Output=(Result<crate::tasks::Batch,String>,ElementTrace)>+'a>> {
    Box::pin(async move {
        let _entry=crate::tasks::recruit_entry180_fixture::ElementEntry::enter();
        let settings=Store::new(root.join("settings.protected"));
        let accounts=AccountStore::new(root.join("accounts.protected"));
        let saved=settings.snapshot().unwrap();
        let library=accounts.snapshot().unwrap();
        let id=library.accounts.iter().find(|row|row.account==name).unwrap().id.clone();
        let selection=accounts.select_batch(library.revision.as_deref(),std::slice::from_ref(&id)).unwrap();
        let guard=selection.guard_for(&id).unwrap().unwrap();
        let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.join("free-rewards-v1.sqlite3"))
            .unwrap().for_daily_dungeon_lobby();
        let (session,mut actor,mut peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(world.rid,world.now).await;
        actor.heartbeat_interval=Duration::from_secs(600);
        let started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();
        let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
        let role=crate::login::gateway::Role {rid:world.rid,server_id:"ns_300".into(),name:"Fixture".into(),level:100};
        let authority=Authority::selected_account274(&root.join("leases"),session,scope,clock,
            Constraints::role_day(),execution,guard,Purpose::Manual,role,name).await;
        let (service,execution,http)=authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let rid=world.rid;
        let caller=async {
            let result=service.run_prepared_tasks(vec!["element".into()],7,rid,"ns_300".into(),execution).await;
            service.disconnect().await;
            result
        };
        let (batch,closed,trace)=tokio::join!(Box::pin(caller),tokio::spawn(actor.run()),
            Box::pin(element_peer(&mut peer,&mut world,fault,started,source)));
        closed.unwrap();
        assert_eq!(http.completed().0,0,"{batch:?}");
        (batch,trace)
    })
}

#[tokio::test]
async fn element_local_workspace_completes_free_challenge_and_sweep() {
    for sweep in [false,true] {
        let (root,source)=element_local_workspace(sweep);
        let settings=fs::read(root.path().join("settings.protected")).unwrap();
        let accounts=fs::read(root.path().join("accounts.protected")).unwrap();
        let mut world=ElementWorld::new(7);
        if sweep {world.element["list"][0]["boss_id"]=json!(10);}
        let (batch,trace)=run_element_local(root.path(),&source,ELEMENT_LOCAL_ACCOUNTS[0],world,ElementFault::None).await;
        let batch=batch.unwrap();
        assert_eq!(batch.results[0].kind,Kind::Completed,"{}",batch.results[0].detail);
        assert_eq!(batch.results[0].done,1);
        assert_eq!(trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),[if sweep {25002}else{25001}]);
        let rows=element_rows(&source.join("diamond_spending.sqlite3"));
        assert_eq!(rows.len(),1);
        assert_eq!(rows[0]["state"],"complete");
        assert_eq!(rows[0]["known"]["facts"]["diamondSpent"],0);
        assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),settings);
        assert_eq!(fs::read(root.path().join("accounts.protected")).unwrap(),accounts);
        assert!(!source.join("task_params.json").exists());
    }
}

#[tokio::test]
async fn element_local_workspace_same_role_alias_cannot_replay_unknown_sweep() {
    let (root,source)=element_local_workspace(true);
    let mut world=ElementWorld::new(7);
    world.element["list"][0]["boss_id"]=json!(10);
    let (batch,trace)=run_element_local(root.path(),&source,ELEMENT_LOCAL_ACCOUNTS[0],world,ElementFault::MissingAck).await;
    assert_eq!(batch.unwrap().results[0].kind,Kind::Pending);
    assert_eq!(trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),[25002]);
    let path=source.join("diamond_spending.sqlite3");
    let original=element_rows(&path);
    assert_eq!(original.len(),1);
    assert_eq!(original[0]["state"],"wire_entered");
    let before=fs::read(&path).unwrap();
    let mut world=ElementWorld::new(7);
    world.now=NOW+86400;
    world.element["list"][0]["endtime"]=json!(world.now+600);
    world.element["list"][0]["boss_id"]=json!(10);
    let (batch,trace)=run_element_local(root.path(),&source,ELEMENT_LOCAL_ACCOUNTS[1],world,ElementFault::None).await;
    assert_eq!(batch.unwrap().results[0].kind,Kind::Pending);
    assert!(trace.writes.is_empty());
    assert_eq!(fs::read(&path).unwrap(),before);
}

#[tokio::test]
async fn element_native_challenge_six_camp_team_independent_combat25_and_four_bags_confirm(){
    let options=element_options();let f=element_fixture(options.clone(),7,None,NOW).await;let protected=fs::read(f.root.path().join("settings.protected")).unwrap();let params=fs::read(f.source.join("task_params.json")).unwrap();
    let run=run_element(f,ElementWorld::new(7),ElementFault::None).await;let result=&run.batch.unwrap().results[0];assert_eq!(result.kind,Kind::Completed);assert_eq!(result.done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(run.trace.writes[0].0,25001);assert_eq!(run.trace.controls,vec![20028,20062]);
    let rows=element_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["before"]["options"],options);assert_eq!(rows[0]["known"]["facts"]["fights"],1);
    for command in [10500,10501,10502,10503]{assert!(run.trace.commands.iter().filter(|c|**c==command).count()>=2);}assert_eq!(fs::read(run.root.path().join("settings.protected")).unwrap(),protected);assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),params);
}
#[tokio::test]
async fn element_native_non_skip_animation_retains_original_prepare_round_continue_and_final_settlement(){
    let mut options=element_options();options["skip_animation"]=json!(false);let mut world=ElementWorld::new(7);world.skip=false;
    let run=run_element(element_fixture(options,7,None,NOW).await,world,ElementFault::None).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Completed);assert_eq!(run.trace.controls,vec![20001,20019,20005]);
}
#[tokio::test]
async fn element_native_sweep_two_repetitions_exact_progress_resource_rewards_and_distinct_attempts(){
    let mut options=element_options();options["challenge"]=json!(false);options["sweep"]=json!(true);options["max_sweep"]=json!(2);let mut world=ElementWorld::new(7);world.element["list"][0]["boss_id"]=json!(10);
    let run=run_element(element_fixture(options,7,None,NOW).await,world,ElementFault::None).await;assert_eq!(run.batch.unwrap().results[0].done,2);assert_eq!(run.trace.writes.iter().map(|w|w.0).collect::<Vec<_>>(),vec![25002,25002]);assert!(run.trace.controls.is_empty());
    let rows=element_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),2);assert_ne!(rows[0]["before"]["attempt"],rows[1]["before"]["attempt"]);assert!(rows.iter().all(|r|r["state"]=="complete"));
}
#[tokio::test]
async fn element_native_optional_purchase_exact_gold_debit_then_challenge_separate_same_db_attempts(){
    let mut options=element_options();options["buy_count"]=json!(true);options["buy_limit"]=json!(1);let mut world=ElementWorld::new(7);world.element["num"]=json!(0);
    let run=run_element(element_fixture(options,7,None,NOW).await,world,ElementFault::None).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Completed);assert_eq!(run.trace.writes.iter().map(|w|w.0).collect::<Vec<_>>(),vec![25003,25001]);
    let rows=element_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),2);assert_eq!(rows[0]["known"]["facts"]["diamondSpent"],50);assert_eq!(rows[0]["before"]["plan"]["phase"],"Buy");let db=Connection::open(run.source.join("diamond_spending.sqlite3")).unwrap();assert_eq!(db.query_row("SELECT category,spent,state FROM entries",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?))).unwrap(),("other".into(),50,"confirmed".into()));
}
#[tokio::test]
async fn element_native_preview_false_zero_closed_and_no_purchase_cap_never_write(){
    for mode in 0..4{let mut options=element_options();let mut world=ElementWorld::new(7);let fault=if mode==2{ElementFault::Closed}else{ElementFault::None};
        if mode==0{options["dry_run"]=json!(true);}if mode==1{options["max_fight"]=json!(0);}if mode==3{world.element["num"]=json!(0);}
        let run=run_element(element_fixture(options,7,None,NOW).await,world,fault).await;assert!(run.trace.writes.is_empty());assert!(element_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());assert_eq!(run.batch.unwrap().results[0].done,0);}
}
#[tokio::test]
async fn element_native_insufficient_camp_or_incomplete_team_refuses_before_attempt_or_wire(){
    let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::InsufficientCamp).await;assert!(run.trace.writes.is_empty());assert!(element_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());assert_eq!(run.batch.unwrap().results[0].kind,Kind::Failed);
}
#[tokio::test]
async fn element_native_missing_ack_settlement_malformed_foreign_duplicate_reward_count_are_durable_unknown(){
    for fault in [ElementFault::MissingAck,ElementFault::MissingSettlement,ElementFault::ForeignBattle,ElementFault::DuplicateInit,ElementFault::DuplicateAck,ElementFault::WrongCount,ElementFault::MissingReward,ElementFault::WrongReward,ElementFault::RejectedDebit,ElementFault::ForeignRole,ElementFault::SourceAfterAck,ElementFault::LateWallet]{
        let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),fault).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending,"{fault:?}");assert_eq!(run.trace.writes.len(),1,"{fault:?}");let rows=element_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");assert_ne!(rows[0]["state"],"not_sent");}
}
#[tokio::test]
async fn element_native_loss_and_explicit_refusal_record_unchanged_state_zero_rewards_and_stop(){
    for fault in [ElementFault::Loss,ElementFault::Rejected]{let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),fault).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Failed);assert_eq!(run.trace.writes.len(),1);let rows=element_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["known"]["facts"]["done"],0);assert_eq!(rows[0]["known"]["facts"]["diamondSpent"],0);}
}
#[tokio::test]
async fn element_native_buy_extra_debit_or_gross_refund_keeps_pending_without_challenge(){
    for fault in [ElementFault::ExtraDebit,ElementFault::Refund]{let mut options=element_options();options["buy_count"]=json!(true);options["buy_limit"]=json!(1);let mut world=ElementWorld::new(7);world.element["num"]=json!(0);let run=run_element(element_fixture(options,7,None,NOW).await,world,fault).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.iter().map(|r|r.0).collect::<Vec<_>>(),vec![25003]);}
}
#[tokio::test]
async fn element_native_unknown_restart_alias_new_day_update_source_switch_fence_and_other_role_is_independent(){
    let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::MissingAck).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);let path=run.source.join("diamond_spending.sqlite3");let original=element_rows(&path);
    let alias=crate::spending::identity("another-name","another-channel",7,"ns_300").unwrap();assert!(crate::economic::Journal::for_role(&path,&alias,7,"ns_300").unwrap().element_pending().unwrap());assert!(crate::economic::guildboss::replacement_guard(&path).is_err());
    let newsource=run.root.path().join("new-source");fs::create_dir(&newsource).unwrap();fs::write(newsource.join("task_params.json"),b"{}").unwrap();let saved=run.settings.snapshot().unwrap();assert!(run.settings.import_folder(saved.revision.as_deref(),&newsource).is_err());
    let retry=run_element(element_fixture(element_options(),7,Some(run.source.clone()),NOW+86400).await,ElementWorld::new(7),ElementFault::None).await;assert_eq!(retry.batch.unwrap().results[0].kind,Kind::Pending);assert!(retry.trace.writes.is_empty());assert_eq!(element_rows(&path),original);
    let other=run_element(element_fixture(element_options(),9,Some(run.source),NOW).await,ElementWorld::new(9),ElementFault::None).await;assert_eq!(other.batch.unwrap().results[0].kind,Kind::Completed);assert_eq!(element_rows(&path).len(),2);assert_eq!(element_rows(&path)[0],original[0]);
}
#[tokio::test]
async fn element_native_partial_and_malformed_before_have_no_mutation_or_attempt(){
    for fault in [ElementFault::PartialBefore,ElementFault::MalformedBefore]{let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),fault).await;assert!(run.trace.writes.is_empty());assert!(run.batch.is_ok());assert!(element_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());}
}
async fn element_read_lifecycle(cancel_after_read:bool){
    let _entry=crate::tasks::recruit_entry180_fixture::ElementEntry::enter();
    let Fixture{root:_root,source,accounts:_,settings:_,authority,actor,peer,native_started}=element_fixture(element_options(),7,None,NOW).await;let(service,execution,_http)=authority.arena315_into_service().await;let actor=actor.unwrap();
    let observer=Observer{connected:actor.status.subscribe(),stop:actor.stop.clone(),activity_epoch:actor.activity_epoch.clone(),inventory_epoch:actor.inventory_epoch.clone(),diagnostic:actor.diagnostic.clone()};let mut peer=peer.unwrap();
    let active=async{let batch=service.run_admitted_tasks(vec!["element".into()],7,7,"ns_300".into(),execution.clone()).await.unwrap();assert_eq!(batch.results[0].done,0);assert_eq!(batch.results[0].kind,Kind::Failed);
        tokio::time::timeout(Duration::from_secs(3),async{while observer.is_connected(){tokio::task::yield_now().await;}}).await.unwrap();assert!(!observer.is_connected());assert!(service.run_admitted_tasks(vec!["element".into()],7,7,"ns_300".into(),execution).await.is_err());service.disconnect().await;};
    let scripted=async{let started=Instant::now();let world=ElementWorld::new(7);let mut commands=Vec::new();let mut awaited=false;
        loop{let mut head=[0;4];if tokio::time::timeout(Duration::from_secs(12),peer.read_exact(&mut head)).await.unwrap().is_err(){break;}let size=u32::from_be_bytes(head)as usize;let mut bytes=vec![0;size];if peer.read_exact(&mut bytes).await.is_err(){break;}let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197{continue;}commands.push(command);
            let reply=match command{10300=>{let mut out=frame(10301,world.role(ElementFault::None));out.extend(frame(10302,world.wallet.clone()));out},1199=>frame(1199,json!({"time":world.now+native_started.elapsed().as_secs()as u32})),25000=>{
                if cancel_after_read{service.cancel();}else{tokio::time::sleep(Duration::from_secs(7)).await;}let _=peer.write_all(&frame(25000,world.element)).await;let mut one=[0;1];assert!(tokio::time::timeout(Duration::from_secs(3),peer.read(&mut one)).await.unwrap().map_or(true,|n|n==0));awaited=true;break;},_=>panic!("unexpected pre-mutation command {command}")};if peer.write_all(&reply).await.is_err(){break;}}
        assert!(awaited);assert_eq!(commands.iter().filter(|c|**c==25000).count(),1);assert!(!commands.iter().any(|c|matches!(*c,25001|25002|25003)));assert!(started.elapsed()<Duration::from_secs(20));};
    let((),(),())=tokio::join!(Box::pin(active),actor.run(),Box::pin(scripted));assert!(element_rows(&source.join("diamond_spending.sqlite3")).is_empty());
}
#[tokio::test]
async fn element_native_read_timeout_closes_original_socket_and_late_reply_cannot_enter_next_invocation(){element_read_lifecycle(false).await;}
#[tokio::test]
async fn element_native_read_cancellation_closes_original_socket_before_any_mutation(){element_read_lifecycle(true).await;}
#[tokio::test]
async fn element_native_cancel_after_handed_is_proven_not_sent_on_original_live_owner(){
    crate::transport::element_native::set_test_hook("after-handed",Box::new(|cancel|cancel.cancel()));let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::None).await;
    assert!(run.trace.writes.is_empty());let rows=element_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"not_sent");
}
#[tokio::test]
async fn element_native_sql_reservation_wire_wait_rechecks_source_and_cancellation_before_actual_socket_entry(){
    for point in ["before-journal-create","wire-sql"]{for change_source in [false,true]{let f=element_fixture(element_options(),7,None,NOW).await;let path=f.source.join("diamond_spending.sqlite3");drop(Connection::open(&path).unwrap());let source=f.source.clone();let worker=Arc::new(std::sync::Mutex::new(None));let retained=worker.clone();
        crate::transport::element_native::set_test_hook(point,Box::new(move|cancel|{let(ready,receive)=std::sync::mpsc::channel();let job=std::thread::spawn(move||{let db=Connection::open(&path).unwrap();db.busy_timeout(Duration::from_secs(5)).unwrap();db.execute_batch("BEGIN IMMEDIATE").unwrap();ready.send(()).unwrap();std::thread::sleep(Duration::from_millis(150));if change_source{equal_replace(&source.join("task_params.json"));}else{cancel.cancel();}db.execute_batch("ROLLBACK").unwrap();});receive.recv().unwrap();*retained.lock().unwrap()=Some(job);}));
        let run=run_element(f,ElementWorld::new(7),ElementFault::None).await;worker.lock().unwrap().take().unwrap().join().unwrap();assert!(run.trace.writes.is_empty(),"{point}/{change_source}");let rows=element_rows(&run.source.join("diamond_spending.sqlite3"));assert!(rows.is_empty()||rows.iter().all(|r|r["state"]=="not_sent"));}}
}
#[tokio::test]
async fn element_native_every_commit_boundary_recovers_original_attempt_and_terminal_prefix_exactly_once(){
    for phase in ["reserved","handed","wire_entered","ack","complete"]{
        crate::transport::element_native::set_test_hook("before-journal-create",Box::new(move|cancel|{crate::transport::element_native::set_commit_fixture(phase,Box::new(move||cancel.cancel()));}));
        let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::None).await;let result=&run.batch.unwrap().results[0];let rows=element_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1,"{phase}");
        match phase{"reserved"|"handed"|"wire_entered"=>{assert!(run.trace.writes.is_empty());assert_eq!(rows[0]["state"],"not_sent");assert_eq!(result.done,0);},"ack"=>{assert_eq!(run.trace.writes.len(),1);assert_eq!(rows[0]["state"],"ack");assert_eq!(result.kind,Kind::Pending);},_=>{assert_eq!(run.trace.writes.len(),1);assert_eq!(rows[0]["state"],"complete");assert_eq!(result.done,1);}}
    }
}
#[tokio::test]
async fn element_native_complete_commit_source_identity_change_keeps_confirmed_prefix_and_strict_terminal_replay(){
    let f=element_fixture(element_options(),7,None,NOW).await;let source=f.source.clone();crate::transport::element_native::set_test_hook("before-journal-create",Box::new(move|_|{crate::transport::element_native::set_commit_fixture("complete",Box::new(move||equal_replace(&source.join("task_params.json"))));}));
    let run=run_element(f,ElementWorld::new(7),ElementFault::None).await;assert_eq!(run.batch.unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);let path=run.source.join("diamond_spending.sqlite3");let rows=element_rows(&path);assert_eq!(rows[0]["state"],"complete");let guard=crate::economic::guildboss::replacement_guard(&path).unwrap();guard.current().unwrap();drop(guard);
    let db=Connection::open(&path).unwrap();let mut changed=rows[0].clone();changed["known"]["facts"]["fights"]=json!(2);db.execute("UPDATE element_attempts_v1 SET record_json=?",[serde_json::to_string(&changed).unwrap()]).unwrap();drop(db);assert!(crate::economic::guildboss::replacement_guard(&path).is_err());
}
#[tokio::test]
async fn element_native_record_schema_trigger_index_and_control_tamper_refuse_update_without_rewriting_rows(){
    for tamper in 0..4{let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::None).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Completed);let path=run.source.join("diamond_spending.sqlite3");let db=Connection::open(&path).unwrap();
        if tamper==0{db.execute_batch("CREATE TRIGGER foreign_element_trigger AFTER UPDATE ON element_attempts_v1 BEGIN SELECT 1; END").unwrap();}
        else if tamper==1{db.execute_batch("CREATE INDEX foreign_element_index ON element_attempts_v1(identity)").unwrap();}
        else{let raw:String=db.query_row("SELECT record_json FROM element_attempts_v1",[],|r|r.get(0)).unwrap();let mut row:Value=serde_json::from_str(&raw).unwrap();if tamper==2{row["known"]["controls"][0]["trigger"]=json!(0);}else{row["before"]["plan"]["progress"]["fights"]=json!(1);}db.execute("UPDATE element_attempts_v1 SET record_json=?",[serde_json::to_string(&row).unwrap()]).unwrap();}drop(db);
        let bytes=fs::read(&path).unwrap();assert!(crate::economic::guildboss::replacement_guard(&path).is_err());assert_eq!(fs::read(&path).unwrap(),bytes);
    }
}
#[tokio::test]
async fn element_native_other_old_boss_story_gift_pending_remains_same_connection_fence(){
    for blocker in 0..4{
        let boss=Box::pin(crate::transport::recruit_native_read::action::guildboss_native_journal_fixture(blocker==1)).await;
        let gift=Box::pin(crate::transport::recruit_native_read::action::usegift_native_journal_fixture(blocker==2)).await;
        let(story_root,story_path)=Box::pin(super::story_sweep_native_tests::native_story_journal_directory(blocker==3)).await;
        let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::None).await;let path=run.source.join("diamond_spending.sqlite3");
        for(from,table)in [(boss.path().join("legacy/diamond_spending.sqlite3"),"guildboss_attempts_v1"),(gift.path().join("legacy/diamond_spending.sqlite3"),"usegift_attempts_v1"),(story_path.clone(),"story_sweep_attempts_v1")]{
            let source=Connection::open_with_flags(from,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let sql:String=source.query_row("SELECT sql FROM sqlite_master WHERE name=?",[table],|r|r.get(0)).unwrap();let mut stmt=source.prepare(&format!("SELECT id,identity,role_key,record_json FROM {table} ORDER BY rowid")).unwrap();let rows=stmt.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();let db=Connection::open(&path).unwrap();db.execute_batch(&sql).unwrap();for row in rows{db.execute(&format!("INSERT INTO {table} VALUES (?,?,?,?)"),rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}}
        let before=fs::read(&path).unwrap();let guard=run.settings.guildboss_replacement_guard();if blocker==0{let guard=guard.unwrap();guard.recheck().unwrap();let second=Connection::open(&path).unwrap();second.busy_timeout(Duration::ZERO).unwrap();assert!(second.execute_batch("BEGIN IMMEDIATE").is_err());drop(second);guard.recheck().unwrap();drop(guard);}else{assert!(guard.is_err());}assert_eq!(fs::read(path).unwrap(),before);drop(story_root);
    }
}
#[tokio::test]
async fn element_native_normal_second_and_privilege_first_purchase_use_exact_native_prices_and_counter_owners(){
    for normal_count in [1,2]{let mut options=element_options();options["buy_count"]=json!(true);options["buy_limit"]=json!(1);let mut world=ElementWorld::new(7);world.element["num"]=json!(0);world.element["buy_num"]=json!(normal_count);
        let run=run_element(element_fixture(options,7,None,NOW).await,world,ElementFault::None).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Completed);let rows=element_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows[0]["known"]["facts"]["diamondSpent"],100);assert_eq!(rows[0]["before"]["plan"]["privileged"],normal_count==2);}
}
#[tokio::test]
async fn element_native_settings_account_or_database_equal_byte_replacement_before_wire_does_not_adopt_new_identity(){
    for which in ["settings","accounts","database"]{let f=element_fixture(element_options(),7,None,NOW).await;let target=match which{"settings"=>f.root.path().join("settings.protected"),"accounts"=>f.accounts.clone(),_=>{let path=f.source.join("diamond_spending.sqlite3");drop(Connection::open(&path).unwrap());path}};
        crate::transport::element_native::set_test_hook("after-handed",Box::new(move|_|equal_replace(&target)));let run=run_element(f,ElementWorld::new(7),ElementFault::None).await;assert!(run.trace.writes.is_empty(),"{which}");assert_eq!(run.batch.unwrap().results[0].done,0);}
}
#[tokio::test]
async fn element_native_confirmed_first_sweep_survives_second_same_command_unknown_without_dedup_loss_or_replay(){
    let mut options=element_options();options["challenge"]=json!(false);options["sweep"]=json!(true);options["max_sweep"]=json!(2);let mut world=ElementWorld::new(7);world.element["list"][0]["boss_id"]=json!(10);
    let run=run_element(element_fixture(options.clone(),7,None,NOW).await,world,ElementFault::SecondMissingAck).await;let result=&run.batch.unwrap().results[0];assert_eq!(result.kind,Kind::Pending);assert_eq!(result.done,1);assert_eq!(run.trace.writes.len(),2);
    let path=run.source.join("diamond_spending.sqlite3");let original=element_rows(&path);assert_eq!(original.len(),2);assert_eq!(original[0]["state"],"complete");assert_ne!(original[1]["state"],"complete");
    let retry=run_element(element_fixture(options,7,Some(run.source),NOW+86400).await,ElementWorld::new(7),ElementFault::None).await;assert!(retry.trace.writes.is_empty());assert_eq!(retry.batch.unwrap().results[0].kind,Kind::Pending);assert_eq!(element_rows(&path),original);
}
#[tokio::test]
async fn element_native_all_three_writers_refuse_a_generic_actor_send_without_original_typed_state(){
    let(session,mut actor,mut peer,_scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(7,NOW).await;actor.heartbeat_interval=Duration::from_secs(600);let codec=Codec::bundled().unwrap();
    for(command,value)in [(25001,json!({"type":1,"boss_id":1,"formation_type":11,"hallows_id":0,"pos_info":[]})),(25002,json!({"type":1,"boss_id":10})),(25003,json!({}))]{
        let body=codec.encode(command,&value).unwrap();let failure=actor.send(command,&body).await.unwrap_err();assert_eq!(failure.cause,Cause::ScopeChanged);}
    let mut one=[0;1];assert!(tokio::time::timeout(Duration::from_millis(20),peer.read(&mut one)).await.is_err());drop(session);
}

#[path="element_revision_tests.rs"]
mod revision;

async fn revision_daily_element_fixture()->Fixture{
    let options=element_options();let rid=7;let shared:Option<PathBuf>=None;let epoch=NOW;
    let root=tempfile::tempdir().unwrap();let source=shared.unwrap_or_else(||root.path().join("legacy"));if !source.exists(){fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"element":options})).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();}
    let settings=Store::new(root.path().join("settings.protected"));let saved=settings.import_folder(None,&source).unwrap();
    let saved=settings.snapshot().unwrap();let mut care=saved.care;
    care["daily"]["enabled"]=json!(true);care["daily"]["time"]=json!("00:00");care["daily"]["catch_up"]=json!(true);
    for key in ["gem","goldtouch","exploration","dispatch"]{care[key]["enabled"]=json!(false);}care["dispatch"]["idle_enabled"]=json!(false);
    settings.save_care(saved.revision.as_deref(),None,care).unwrap();let saved=settings.snapshot().unwrap();let mut care=saved.care;care["spending"]["reserve"]=json!(0);care["spending"]["categories"]["other"]=json!(2000);settings.save_care(saved.revision.as_deref(),None,care).unwrap();
    let directory=root.path().join("accounts");fs::create_dir(&directory).unwrap();let accounts=directory.join("accounts.protected");let store=AccountStore::new(accounts.clone());
    let mut new=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);new.binding=Some(Binding{rid,server_id:"ns_300".into(),name:"Fixture".into()});let account=store.add(None,new).unwrap();let id=&account.accounts[0].id;
    let guard=store.select_batch(account.revision.as_deref(),std::slice::from_ref(id)).unwrap().guard_for(id).unwrap().unwrap();let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,epoch).await;actor.heartbeat_interval=Duration::from_secs(600);let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role=crate::login::gateway::Role{rid,server_id:"ns_300".into(),name:"Fixture".into(),level:100};let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    Fixture{root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}
#[path="element_daily_revision_tests.rs"]
mod daily_revision;

#[tokio::test]
async fn combination_element_unknown_blocks_all_real_reserve_and_foreign_checks_across_role_alias(){
    let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::MissingAck).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);
    let path=run.source.join("diamond_spending.sqlite3");let before=fs::read(&path).unwrap();
    crate::economic::assert_combination_pending_original(&path,7,"ns_300",true);
    crate::economic::assert_combination_pending_original(&path,9,"ns_300",false);
    assert_eq!(fs::read(&path).unwrap(),before);assert!(run.settings.guildboss_replacement_guard().is_err());
}

#[inline(never)]
fn combination_element_service_case(unknown:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>> {Box::pin(async move{
    use crate::care::runtime_store::Store as RuntimeStore;
    let Fixture{root,source,accounts,settings,authority,actor,peer,native_started}=revision_daily_element_fixture().await;
    let(service,admission,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(1);let account_store=AccountStore::new(accounts);let all=account_store.snapshot().unwrap();
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let day=chrono::DateTime::from_timestamp(i64::from(NOW),0).unwrap().with_timezone(&chrono::FixedOffset::east_opt(28800).unwrap()).format("%Y-%m-%d").to_string();
    let mut ledger=json!({"schema":1,"enabled":true,"roles":{}});
    ledger["roles"][&identity]=json!({"daily_day":day,"daily_state":"done","daily_next_at":NOW-1,"daily_retry":["element"],"daily_attempts":1,"daily_attempt_day":day,"daily_blocked":{}});
    let runtime_path=root.path().join("caretaker.protected");fs::write(&runtime_path,crate::credentials::protect(&serde_json::to_vec(&json!({"schema":1,"state":ledger,"pending":null})).unwrap()).unwrap()).unwrap();
    let runtime=RuntimeStore::new(runtime_path).unwrap();let before=runtime.snapshot().unwrap();let saved=settings.snapshot().unwrap();let original=admission.daily_complete_original().unwrap();
    let plan=before.ledger.plan_native_complete_v8(&all.accounts,&saved.care,i64::from(NOW),&original).unwrap().unwrap();assert!(plan.daily_native_keys315(&identity).unwrap().contains(&"element".to_owned()));
    let selection=account_store.select_batch(all.revision.as_deref(),&plan.account_ids()).unwrap();let reservation=runtime.reserve_selected(before.revision.as_deref(),&plan,&selection).unwrap();
    let execution=runtime.bind_daily190(&reservation,&plan,&admission,&selection).unwrap();let guard=selection.guard_for(&all.accounts[0].id).unwrap().unwrap();
    let role=crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:100};let owner=execution.select(guard,"recruit71","gjx",&role).unwrap();
    let(_,selected)=selection.into_iter().next().unwrap();service.recruit180_connected_selected_fixture(selected).await.unwrap();
    let params=fs::read(source.join("task_params.json")).unwrap();let protected=fs::read(root.path().join("settings.protected")).unwrap();
    let mut peer=peer.unwrap();let mut world=ElementWorld::new(7);let fault=if unknown{ElementFault::MissingAck}else{ElementFault::None};
    let caller=async{
        
        let run=service.run_daily_complete_step_v8(7,admission.clone(),owner.clone(),"element".into()).await.unwrap_or_else(|error|panic!("Original Element V8 first service failed: {error}"));
        let duplicate=service.run_daily_complete_step_v8(7,admission.clone(),owner.clone(),"element".into()).await;assert!(duplicate.is_err());if !unknown{assert!(duplicate.err().unwrap().contains("完整日常步骤"));}service.disconnect().await;run
    };
    let(run,(),trace)=tokio::join!(Box::pin(caller),actor.unwrap().run(),Box::pin(element_peer(&mut peer,&mut world,fault,native_started,&source)));
    assert!(trace.commands.contains(&10400));let(remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),3);assert_eq!(requests[0],requests[requests.len()-1]);assert_ne!(requests[0],requests[1]);assert_eq!(fs::read(source.join("task_params.json")).unwrap(),params);assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),protected);
    if unknown{assert!(run.pending);assert_eq!(run.summary.kind,Kind::Pending);assert!(owner.complete_step_reported_v8("element").unwrap().is_none());assert!(execution.settle(&reservation).is_err());assert!(runtime.snapshot().unwrap().has_pending());assert_eq!(trace.writes.len(),1);}
    else{assert!(!run.pending,"{}",run.summary.detail);assert!(run.summary.done>0);assert!(!trace.writes.is_empty());let report=owner.complete_step_reported_v8("element").unwrap().unwrap();assert_eq!(report.disposition(),crate::daily_complete::StepDisposition::Confirmed);}

})}
#[tokio::test]
async fn combination_element_actual_v8_service_reports_real_private_native_facts_once(){combination_element_service_case(false).await;}
#[tokio::test]
async fn combination_element_actual_v8_service_unknown_preserves_started_and_store_reservation(){combination_element_service_case(true).await;}


// New real TCP/SQLite control definitions: UNAPPLIED/UNCOMPILED/UNRUN.
#[tokio::test]
async fn element_controls_each_original_skip_and_animated_wire_is_durable_with_exact_trigger() {
    for skip in [true,false] {
        let mut options=element_options();options["skip_animation"]=json!(skip);
        let mut world=ElementWorld::new(7);world.skip=skip;
        let run=run_element(element_fixture(options,7,None,NOW).await,world,ElementFault::None).await;
        assert_eq!(run.batch.unwrap().results[0].kind,Kind::Completed);
        let expected=if skip{vec![20028,20062]}else{vec![20001,20019,20005]};
        assert_eq!(run.trace.controls,expected);assert_eq!(run.trace.writes.len(),1);
        let rows=element_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);
        let record=&rows[0];assert_eq!(record["before"]["schema"],2);assert_eq!(record["state"],"complete");
        let controls=record["controls"].as_array().unwrap();assert_eq!(controls.len(),expected.len());
        let known=record["known"]["controls"].as_array().unwrap().iter().filter(|control|control["trigger"].as_u64().unwrap()>0).collect::<Vec<_>>();
        assert_eq!(known.len(),controls.len());
        for ((proof,known),command) in controls.iter().zip(known).zip(expected) {
            assert_eq!(proof["written"],true);assert_eq!(&proof["control"],known);
            let control:crate::element::Control=serde_json::from_value(proof["control"].clone()).unwrap();
            assert_eq!(control.command,command);assert_eq!(control.trigger,proof["trigger"]["sequence"].as_u64().unwrap());
            assert_eq!(control.wire,codec::frame(command,&[]).unwrap());assert!(control.body.is_empty());
            assert_eq!(control.through,control.floor);assert!(control.floor>=control.trigger);
            assert!(record["known"]["history"].as_array().unwrap().contains(&proof["trigger"]));
            let raw:Vec<u8>=serde_json::from_value(proof["trigger"]["body"].clone()).unwrap();
            let trigger=proof["trigger"]["command"].as_u64().unwrap()as u16;
            let decoded=Codec::bundled().unwrap().decode(trigger,&raw).unwrap();assert!(decoded.tail.is_empty());assert_eq!(decoded.data,proof["trigger"]["data"]);
        }
        let main:&Value=&record["wire"];let body:Vec<u8>=serde_json::from_value(main["body"].clone()).unwrap();let wire:Vec<u8>=serde_json::from_value(main["wire"].clone()).unwrap();
        assert!(crate::element::outbound(Codec::bundled().unwrap(),25001,&wire,&body).unwrap().is_some());
    }
}

#[tokio::test]
async fn element_controls_sql_and_socket_cancellation_keep_original_ack_unknown_without_control_wire() {
    for point in ["control-wire-sql","control-socket-entering","control-written-sql"] {
        crate::transport::element_native::set_test_hook(point,Box::new(|cancel|cancel.cancel()));
        let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::None).await;
        let result=&run.batch.unwrap().results[0];assert_eq!(result.kind,Kind::Pending);assert_eq!(result.done,0);
        assert_eq!(run.trace.writes.len(),1);assert_eq!(run.trace.controls.len(),usize::from(point=="control-written-sql"));
        let record=element_rows(&run.source.join("diamond_spending.sqlite3"))[0].clone();assert_eq!(record["state"],"ack");
        if point!="control-wire-sql"{assert_eq!(record["controls"].as_array().unwrap().len(),1);assert_eq!(record["controls"][0]["written"],false);}
        else{assert!(record.get("controls").is_none());}
    }
}

#[tokio::test]
async fn element_controls_post_commit_cancel_retains_each_actual_durable_state_without_resend() {
    for phase in ["control_wire","control_written"] {
        crate::transport::element_native::set_test_hook("before-journal-create",Box::new(move|cancel| {
            crate::transport::element_native::set_commit_fixture(phase,Box::new(move||cancel.cancel()));
        }));
        let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::None).await;
        let result=&run.batch.unwrap().results[0];assert_eq!(result.kind,Kind::Pending);assert_eq!(result.done,0);
        assert_eq!(run.trace.writes.len(),1);assert_eq!(run.trace.controls.len(),usize::from(phase=="control_written"));
        let record=element_rows(&run.source.join("diamond_spending.sqlite3"))[0].clone();assert_eq!(record["state"],"ack");
        assert_eq!(record["controls"].as_array().unwrap().len(),1);assert_eq!(record["controls"][0]["written"],phase=="control_written");
        assert!(record["known"].is_null());
    }
}

fn element_control_copy_box_table(from:&Path,to:&Path) {
    let source=Connection::open_with_flags(from,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let sql:String=source.query_row("SELECT sql FROM sqlite_master WHERE name='guildbox_attempts_v1'",[],|row|row.get(0)).unwrap();
    let mut query=source.prepare("SELECT id,identity,role_key,record_json FROM guildbox_attempts_v1 ORDER BY rowid").unwrap();
    let values=query.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    let target=Connection::open(to).unwrap();target.execute_batch(&sql).unwrap();
    for row in values{target.execute("INSERT INTO guildbox_attempts_v1 VALUES (?,?,?,?)",rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}
}
#[tokio::test]
async fn element_controls_late_same_role_alias_box_pending_blocks_sql_and_final_socket() {
    // Requires the parent review's complete foreign_element matrix correction.
    for point in ["control-wire-sql","control-socket-entering","control-written-sql"] {
        let(_box_root,box_source)=super::guildbox_native_tests::guildbox_real_pending_for_gift_boundary(7,true).await;
        let fixture=element_fixture(element_options(),7,None,NOW).await;
        let from=box_source.join("diamond_spending.sqlite3");let target=fixture.source.join("diamond_spending.sqlite3");
        crate::transport::element_native::set_test_hook(point,Box::new(move|_|element_control_copy_box_table(&from,&target)));
        let run=run_element(fixture,ElementWorld::new(7),ElementFault::None).await;
        assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);assert_eq!(run.trace.controls.len(),usize::from(point=="control-written-sql"));
        let record=element_rows(&run.source.join("diamond_spending.sqlite3"))[0].clone();assert_eq!(record["state"],"ack");
        if point!="control-wire-sql"{assert_eq!(record["controls"][0]["written"],false);}else{assert!(record.get("controls").is_none());}
        assert!(run.settings.guildboss_replacement_guard().is_err());
    }
}

#[tokio::test]
async fn element_controls_unknown_reopen_alias_next_day_and_update_are_fenced_other_role_is_independent() {
    crate::transport::element_native::set_test_hook("control-socket-entering",Box::new(|cancel|cancel.cancel()));
    let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::None).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);assert!(run.trace.controls.is_empty());
    let path=run.source.join("diamond_spending.sqlite3");let original=element_rows(&path);
    assert_eq!(original[0]["controls"][0]["written"],false);
    let alias=crate::spending::identity("element-control-alias","different",7,"ns_300").unwrap();
    assert!(crate::economic::Journal::for_role(&path,&alias,7,"ns_300").unwrap().element_pending().unwrap());
    assert!(crate::economic::guildboss::replacement_guard(&path).is_err());assert!(run.settings.guildboss_replacement_guard().is_err());
    let nextsource=run.root.path().join("new-source-control");fs::create_dir(&nextsource).unwrap();fs::write(nextsource.join("task_params.json"),b"{}").unwrap();
    let saved=run.settings.snapshot().unwrap();assert!(run.settings.import_folder(saved.revision.as_deref(),&nextsource).is_err());
    let retry=run_element(element_fixture(element_options(),7,Some(run.source.clone()),NOW+86400).await,ElementWorld::new(7),ElementFault::None).await;
    assert_eq!(retry.batch.unwrap().results[0].kind,Kind::Pending);assert!(retry.trace.writes.is_empty());assert!(retry.trace.controls.is_empty());assert_eq!(element_rows(&path),original);
    let other=run_element(element_fixture(element_options(),9,Some(run.source.clone()),NOW).await,ElementWorld::new(9),ElementFault::None).await;
    assert_eq!(other.batch.unwrap().results[0].kind,Kind::Completed);assert_eq!(element_rows(&path).len(),2);assert_eq!(element_rows(&path)[0],original[0]);
}

#[tokio::test]
async fn element_controls_foreign_initial_team_never_receives_a_preparation_wire() {
    let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::ForeignBattleTeam).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);assert!(run.trace.controls.is_empty());
    let record=element_rows(&run.source.join("diamond_spending.sqlite3"))[0].clone();assert_eq!(record["state"],"ack");assert!(record.get("controls").is_none());
}

#[tokio::test]
async fn element_controls_complete_native_record_rejects_tampered_trigger_wire_written_and_missing_proof() {
    let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::None).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Completed);
    let path=run.source.join("diamond_spending.sqlite3");let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let raw:String=db.query_row("SELECT record_json FROM element_attempts_v1",[],|row|row.get(0)).unwrap();
    crate::economic::element::validate_native_control_record_fixture(&raw,&db).unwrap();let original:Value=serde_json::from_str(&raw).unwrap();
    for mode in 0..7 {
        let mut wrong=original.clone();
        match mode {
            0=>wrong["controls"][0]["trigger"]["data"]["combat_type"]=json!(9),
            1=>wrong["controls"][0]["control"]["wire"].as_array_mut().unwrap().push(json!(0)),
            2=>wrong["controls"][0]["written"]=json!(false),
            3=>wrong["controls"].as_array_mut().unwrap().clear(),
            4=>wrong["controls"].as_array_mut().unwrap().swap(0,1),
            5=>wrong["controls"][0]["control"]["command"]=json!(20001),
            6=>wrong["before"]["schema"]=json!(1),_=>unreachable!(),
        }
        assert!(crate::economic::element::validate_native_control_record_fixture(&serde_json::to_string(&wrong).unwrap(),&db).is_err(),"tamper mode {mode}");
    }
    assert_eq!(db.query_row::<String,_,_>("SELECT record_json FROM element_attempts_v1",[],|row|row.get(0)).unwrap(),raw);
}

#[tokio::test]
async fn element_controls_legacy_schema1_complete_and_unknown_native_records_keep_canonical_shape_and_semantics() {
    for fault in [ElementFault::None,ElementFault::MissingSettlement] {
        let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),fault).await;
        let expected=if fault==ElementFault::None{Kind::Completed}else{Kind::Pending};assert_eq!(run.batch.unwrap().results[0].kind,expected);
        let path=run.source.join("diamond_spending.sqlite3");let db=Connection::open(&path).unwrap();
        let raw:String=db.query_row("SELECT record_json FROM element_attempts_v1",[],|row|row.get(0)).unwrap();
        let legacy=crate::economic::element::legacy_schema1_fixture(&raw,&db).unwrap();
        let value:Value=serde_json::from_str(&legacy).unwrap();assert_eq!(value["before"]["schema"],1);assert!(value.get("controls").is_none());
        db.execute("UPDATE element_attempts_v1 SET record_json=?",[&legacy]).unwrap();drop(db);
        let bytes=fs::read(&path).unwrap();let alias=crate::spending::identity("element-legacy-alias","different",7,"ns_300").unwrap();
        assert_eq!(crate::economic::Journal::for_role(&path,&alias,7,"ns_300").unwrap().element_pending().unwrap(),fault!=ElementFault::None);
        if fault!=ElementFault::None{assert!(crate::economic::guildboss::replacement_guard(&path).is_err());}
        let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();assert_eq!(db.query_row::<String,_,_>("SELECT record_json FROM element_attempts_v1",[],|row|row.get(0)).unwrap(),legacy);drop(db);
        assert_eq!(fs::read(&path).unwrap(),bytes);
    }
}

#[tokio::test]
async fn combination_element_original_animated_second_initialization_stays_one_durable_attempt(){
    let mut options=element_options();options["skip_animation"]=json!(false);let mut world=ElementWorld::new(7);world.skip=false;
    let run=run_element(element_fixture(options,7,None,NOW).await,world,ElementFault::AnimatedSecondInit).await;
    let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed,"{}",batch.results[0].detail);assert_eq!(batch.results[0].done,1);assert_eq!(run.trace.writes.len(),1);
    assert_eq!(run.trace.controls,vec![20001,20019,20001,20019,20005]);let rows=element_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["controls"].as_array().unwrap().len(),5);
    assert!(rows[0]["controls"].as_array().unwrap().iter().all(|proof|proof["written"]==true));
}

#[tokio::test]
async fn combination_element_new_reward_instance_via_original_10512_commits_exact_native_delivery(){
    let mut options=element_options();options["max_fight"]=json!(1);options["max_challenge"]=json!(1);
    let run=run_element(element_fixture(options,7,None,NOW).await,ElementWorld::new(7),ElementFault::RewardVia10512).await;
    let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed,"{}",batch.results[0].detail);assert_eq!(batch.results[0].done,1);assert_eq!(run.trace.writes.len(),1);
    let rows=element_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");
    let pushes=rows[0]["known"]["history"].as_array().unwrap().iter().filter(|frame|frame["command"]==10512).collect::<Vec<_>>();assert_eq!(pushes.len(),1);assert_eq!(pushes[0]["data"]["item_list"].as_array().unwrap().len(),2);
}

#[path="element_runtime_review_tests.rs"]
mod element_runtime_review_tests;

/// Actual saved service + native peer donor, with its original role alias.
#[inline(never)]
pub(super) fn element_pending_for_bossrealm(rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=(tempfile::TempDir,PathBuf)>>>{Box::pin(element_pending_for_bossrealm_inner(rid))}
async fn element_pending_for_bossrealm_inner(rid:u32)->(tempfile::TempDir,PathBuf){
    let f=element_co_original_alias_fixture(element_options(),rid,None,NOW).await;
    let _entry=crate::tasks::recruit_entry180_fixture::ElementEntry::enter();
    let Fixture{root,source,accounts:_,settings:_,authority,actor,peer,native_started}=f;
    let(service,execution,http)=authority.arena315_into_service().await;
    let account="element-combination-alias";
    // This alias fixture already captured the exact saved guard and OS lease.
    // Keep its original owner rather than acquiring that same account again.
    let mut peer=peer.unwrap();let mut world=ElementWorld::new(rid);
    let caller=async{let batch=service.run_admitted_tasks(vec!["element".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;batch};
    let(batch,(),trace)=tokio::join!(Box::pin(caller),actor.unwrap().run(),Box::pin(element_peer(&mut peer,&mut world,ElementFault::MissingAck,native_started,&source)));
    assert_eq!(batch.as_ref().unwrap().results[0].kind,Kind::Pending);assert_eq!(trace.writes.len(),1);assert_eq!(http.completed().0,0);
    let identity=crate::spending::identity(account,Channel::Gjx.id(),rid,"ns_300").unwrap();let path=source.join("diamond_spending.sqlite3");
    assert!(crate::economic::Journal::for_role(&path,&identity,rid,"ns_300").unwrap().element_pending().unwrap());
    (root,path)
}

#[path="bossrealm_element_combination_tests.rs"]mod bossrealm_combination;

#[path="bossrealm_r2_element_post_lock_tests.rs"]mod bossrealm_r2_post_lock;

#[path="endless2_r2_element_post_lock_tests.rs"]mod endless2_r2_post_lock;

// Initial saved alias must precede AccountGuard/source custody capture.
async fn element_co_original_alias_fixture(options:Value,rid:u32,shared:Option<PathBuf>,epoch:u32)->Fixture{
    let root=tempfile::tempdir().unwrap();let source=shared.unwrap_or_else(||root.path().join("legacy"));if !source.exists(){fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"element":options})).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();}
    let settings=Store::new(root.path().join("settings.protected"));let saved=settings.import_folder(None,&source).unwrap();let mut care=saved.care;care["spending"]["reserve"]=json!(0);care["spending"]["categories"]["other"]=json!(2000);settings.save_care(saved.revision.as_deref(),None,care).unwrap();
    let directory=root.path().join("accounts");fs::create_dir(&directory).unwrap();let accounts=directory.join("accounts.protected");let store=AccountStore::new(accounts.clone());
    let mut new=NewAccount::temporary("element-combination-alias".into(),"synthetic-password".into(),Channel::Gjx);new.binding=Some(Binding{rid,server_id:"ns_300".into(),name:"Fixture".into()});let account=store.add(None,new).unwrap();let id=&account.accounts[0].id;
    let guard=store.select_batch(account.revision.as_deref(),std::slice::from_ref(id)).unwrap().guard_for(id).unwrap().unwrap();let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,epoch).await;actor.heartbeat_interval=Duration::from_secs(600);let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role=crate::login::gateway::Role{rid,server_id:"ns_300".into(),name:"Fixture".into(),level:100};let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    let authority=authority.economic_combination_saved_account(&root.path().join("leases"),"element-combination-alias").await;
    Fixture{root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}
