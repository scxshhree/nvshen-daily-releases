//! Original saved service, sole Actor, encoded loopback packets and durable SQLite.
use super::*;
#[path="labyrinth_caretaker_proof_tests.rs"]mod caretaker_proof;
use crate::free_rewards::Kind;
use std::collections::BTreeMap;

fn native(command:u16,value:Value)->Value{
    fn fill(fields:&[Field],value:&Value)->Value{fields.iter().map(|field|{
        let supplied=value.get(&field.name);let value=if field.kind=="array"{Value::Array(supplied.and_then(Value::as_array).map(|rows|rows.iter().map(|row|fill(&field.fields,row)).collect()).unwrap_or_default())}
            else{supplied.cloned().unwrap_or_else(||if field.kind=="string"{json!("")}else{json!(0)})};(field.name.clone(),value)
    }).collect()}
    fill(&Codec::bundled().unwrap().schema.recv[&command.to_string()],&value)
}
fn frame(command:u16,value:Value)->Vec<u8>{let codec=Codec::bundled().unwrap();let value=native(command,value);let body=codec::encode_fields(&codec.schema.recv[&command.to_string()],&value,0).unwrap();assert_eq!(codec.decode(command,&body).unwrap().data,value);codec::frame(command,&body).unwrap()}
fn options()->Value{json!({"advance":true,"claim_box":false,"max_rooms":8,"mora_bet":0,"dry_run":false})}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Fault{None,PreviewAckOnly,PreviewOnly,PreviewReset,PreviewCombatChanged,MissingAck,PartialWrite,WrongRoom,NoState,WrongRole,NoSettlement,NoCredit,LongBattle,ResumeBattle,SecondUnknown,MerchantPrice,MerchantAck,InterruptedReady,NativeReady}
struct World{rid:u32,epoch:u32,base:Value,rooms:Vec<Value>,team:Value,roster:Value,wallet:Value,bags:BTreeMap<u16,Vec<Value>>,chests:Value,merchant:Vec<Value>,merchant_reads:usize,mutations:u32,battle:bool,battle_at:Option<Instant>,turn:u32,portal:bool,question:u32,guess_return:u64}
impl World{
    fn new(rid:u32)->Self{let hero=native(20604,json!({"partners":[{"partner_id":7,"bid":1001,"lev":120,"star":10,"hp":100,"now_hp":100,"power":1000}]}))["partners"][0].clone();
        Self{rid,epoch:NOW,base:native(20600,json!({"pass_id":100,"id":100,"room":1,"map_id":1,"current_id":100,"start_time":NOW-100,"end_time":NOW+172800})),
            rooms:vec![native(20602,json!({"room_list":[{"id":1,"status":2,"evt_id":110018}]}))["room_list"][0].clone()],
            team:native(20604,json!({"id":7,"combat_num":0,"partners":[hero.clone()]})),roster:native(11000,json!({"num":100,"sort_type":0,"buy_num":0,"partners":[hero]})),wallet:native(10302,json!({"lev":120,"coin":50000,"gold":10000,"red_gold":400})),
            bags:BTreeMap::from([(10500,vec![]),(10501,vec![]),(10502,vec![]),(10503,vec![])]),chests:native(20634,json!({"kill_mon":0,"list":(1..=5).map(|id|json!({"id":id,"status":0})).collect::<Vec<_>>()})),merchant:vec![],merchant_reads:0,mutations:0,battle:false,battle_at:None,turn:1,portal:false,question:0,guess_return:220}
    }
    fn role(&self,fault:Fault)->Value{native(10301,json!({"rid":if fault==Fault::WrongRole&&self.mutations>0{self.rid+1}else{self.rid},"srv_id":"ns_300","name":"Fixture","lev":120}))}
    fn complete_room(&mut self){self.rooms[0]["status"]=json!(3);self.base["pass_num"]=json!(self.base["pass_num"].as_u64().unwrap()+1);if !self.portal{self.base["is_all_finish"]=json!(1);}}
    fn awards(&mut self,awards:&BTreeMap<u32,u64>,fault:Fault)->Vec<u8>{if fault==Fault::NoCredit{return vec![];}let labels:BTreeMap<u32,String>=serde_json::from_str(include_str!("../../../../data/asset-labels.json")).unwrap();let mut assets=vec![];let mut items=vec![];
        for(bid,num)in awards{if let Some(label)=labels.get(bid){let value=self.wallet[label].as_u64().unwrap()+num;self.wallet[label]=json!(value);assets.push(json!({"label":bid,"val":value}));}
            else{let id=100000+bid;let list=self.bags.get_mut(&10500).unwrap();let row=if let Some(at)=list.iter().position(|row|row["id"]==id){list[at]["quantity"]=json!(list[at]["quantity"].as_u64().unwrap()+num);list[at].clone()}else{let mut row=ordinary(id,*bid,u32::try_from(*num).unwrap());row["pos"]=json!(list.len()+1);list.push(row.clone());row};let mut row=row;row["storage"]=json!(1);items.push(row);}}
        let mut out=vec![];if !assets.is_empty(){out.extend(frame(10305,json!({"assets":assets})));}if !items.is_empty(){out.extend(frame(10510,json!({"item_list":items})));}out
    }
    fn settle(&mut self,fault:Fault)->Vec<u8>{self.battle=false;if fault!=Fault::NoState{self.complete_room();self.base["is_kill_boss"]=json!(1);self.rooms[0]["evt_id"]=json!(99999);}
        let awards=BTreeMap::from([(1,100)]);let mut out=frame(20006,json!({"result":1,"combat_type":6,"room_id":if fault==Fault::WrongRoom{99}else{0},"item_rewards":[{"bid":1,"num":100}]}));out.extend(self.awards(&awards,fault));out}
    fn query(&mut self,command:u16,started:Instant,fault:Fault)->Vec<u8>{match command{
        1199=>frame(command,json!({"time":self.epoch+started.elapsed().as_secs() as u32})),
        10300=>{let mut out=frame(10301,self.role(fault));out.extend(frame(10302,self.wallet.clone()));out},
        10500..=10503=>{
            let mut reply=vec![];
            if command==10501 && self.portal {for cmd in [13301,27227,27222] {reply.extend(frame(cmd,json!({})));}}
            reply.extend(frame(command,json!({"volume":100,"item_list":self.bags[&command]})));
            reply
        },
        11000=>{
            let mut packets=frame(11007,json!({}));
            packets.extend(frame(command,self.roster.clone()));
            packets
        },
        20600=>frame(command,self.base.clone()),20602=>frame(command,json!({"room_list":self.rooms})),20604=>frame(command,self.team.clone()),
        20601=>frame(command,json!({"buff_list":[],"holiday_buff_list":[]})),20609=>frame(command,json!({"skill_list":[]})),
        20632=>{self.merchant_reads+=1;if fault==Fault::MerchantPrice&&self.merchant_reads==2{self.merchant[0]["pay_val"]=json!(11);}frame(command,json!({"list":self.merchant}))},
        20634=>frame(command,self.chests.clone()),
        20030=>frame(command,json!({"is_in_combat":u8::from(self.battle)})),_=>panic!("unowned maze query {command}"),
    }}
    fn mutate(&mut self,command:u16,value:&Value,fault:Fault)->Vec<u8>{self.mutations+=1;let mut ack=match command{20608=>frame(command,json!({"code":1,"room_id":value["room_id"]})),20620=>frame(command,json!({"code":1,"room_id":value["room_id"],"action":value["action"]})),_=>frame(command,json!({"code":1}))};
        if fault==Fault::MissingAck||fault==Fault::SecondUnknown&&self.mutations==2{return vec![];}
        match command{
            20608=>{assert_eq!(self.rooms[0]["status"],1);if fault!=Fault::NoState{self.rooms[0]["status"]=json!(2);self.rooms[0]["evt_id"]=json!(110018);}},
            20605=>{let ids=value["plist"].as_array().unwrap();assert!(!ids.is_empty());let heroes=self.roster["partners"].as_array().unwrap().iter().filter(|hero|ids.iter().any(|id|id["id"]==hero["partner_id"])).cloned().map(|mut hero|{hero["now_hp"]=json!(100);hero}).collect::<Vec<_>>();self.team=native(20604,json!({"id":heroes[0]["partner_id"],"combat_num":0,"partners":heroes}));self.base["is_all_finish"]=json!(0);self.rooms=vec![native(20602,json!({"room_list":[{"id":1,"status":2,"evt_id":110018}]}))["room_list"][0].clone()];},
            20610=>self.team["id"]=value["id"].clone(),
            20633=>{
                let index=self.merchant.iter().position(|row|row["id"]==value["id"]&&row["is_buy"]==0).unwrap();
                let row=self.merchant[index].clone();self.merchant[index]["is_buy"]=json!(1);
                let price=row["pay_val"].as_u64().unwrap();
                let currency=match row["pay_type"].as_u64().unwrap(){1=>"coin",3=>"gold",_=>panic!("unexpected test currency")};
                let balance=self.wallet[currency].as_u64().unwrap()-price;
                self.wallet[currency]=json!(balance);
                ack=frame(20633,json!({"code":1,"id":if fault==Fault::MerchantAck{99}else{row["id"].as_u64().unwrap()}}));
                ack.extend(frame(10305,json!({"assets":[{"label":row["pay_type"],"val":balance}]})));
                ack.extend(self.awards(&BTreeMap::from([(row["bid"].as_u64().unwrap() as u32,row["num"].as_u64().unwrap())]),fault));
            },
            20635=>{let id=value["id"].as_u64().unwrap();self.chests["list"][id as usize-1]["status"]=json!(2);let rules=crate::labyrinth::Rules::bundled().unwrap();ack.extend(self.awards(&rules.chest(id as u32).unwrap().1,fault));},
            20620=>{let target=self.rooms.iter().find(|room|room["id"]==value["room_id"]).unwrap();let event=target["evt_id"].as_u64().unwrap();match event{
                99999=>{assert!(self.portal);self.base["id"]=json!(100);self.base["current_id"]=json!(100);self.base["pass_num"]=json!(0);self.base["is_all_finish"]=json!(1);self.portal=false;
                    let mut summary=frame(20606,json!({"items_list":[{"bid":3,"num":200}]}));
                    summary.extend(ack);ack=summary;
                },
                110000=>{self.battle=true;self.battle_at=Some(Instant::now());let object=json!({"combat_type":6,"objects":[{"object_id":7,"group":1,"owner_id":self.rid,"owner_srv_id":"ns_300","hp":100,"hp_max":100}]});
                    if matches!(fault,Fault::InterruptedReady|Fault::NativeReady) {
                        ack=frame(20620,json!({"code":2,"room_id":value["room_id"],"action":value["action"]}));
                        if fault==Fault::NativeReady {ack.extend(frame(20027,object));}
                    } else {ack.extend(frame(20013,object));}
                },
                110005=>{
                    self.complete_room();
                    let mut items=self.awards(&BTreeMap::from([(10450,120)]),Fault::None);
                    if fault==Fault::NoCredit {self.bags.get_mut(&10500).unwrap().clear();}
                    items.extend(ack);ack=items;
                },
                109215=>{
                    if value["action"]==0 {
                        return frame(20627,json!({"evt_id":if fault==Fault::WrongRoom{109214}else{109215},"id":1}));
                    }
                    self.complete_room();
                    ack.extend(frame(20628,json!({"items":[]})));
                },
                110009=>{let bid=50001;let selected=value["ext_list"].as_array().unwrap().first().map(|row|row["val"].clone()).unwrap_or(json!(0));if value["action"]==0{self.question=1;if fault==Fault::PreviewReset{self.team["combat_num"]=json!(0);return frame(20623,json!({"num":1,"max":1,"bid":bid,"ret":0,"sel_val":0,"ret_items":[]}));}if fault==Fault::PreviewAckOnly{return ack;}if matches!(fault,Fault::PreviewOnly|Fault::PreviewCombatChanged){ack.clear();self.team["partners"].as_array_mut().unwrap().reverse();if fault==Fault::PreviewCombatChanged{self.team["combat_num"]=json!(1);}}ack.extend(frame(20623,json!({"num":1,"max":1,"bid":bid})));}else{self.question=0;self.complete_room();ack.extend(frame(20623,json!({"ret":1,"sel_val":selected,"num":1,"max":1,"bid":0})));}},
                110022=>{
                    self.wallet["gold"]=json!(self.wallet["gold"].as_u64().unwrap()-200);
                    let debit=frame(10302,self.wallet.clone());
                    self.complete_room();
                    let credit=self.awards(&BTreeMap::from([(3,self.guess_return)]),fault);
                    let result=frame(20621,json!({"sel_val":1,"ret_val":3,
                        "ret":match self.guess_return {200=>2,220=>0,_=>1},
                        "items":[{"bid":3,"num":self.guess_return,"move_to":2}]}));
                    if self.guess_return==220 {
                        let mut pushes=debit;
                        pushes.extend(ack);pushes.extend(result);pushes.extend(credit);ack=pushes;
                    } else {
                        // Observed live: final wallet, room update and result,
                        // optionally a floor push, with no separate event ack.
                        let mut pushes=frame(10302,self.wallet.clone());
                        let mut changed=self.rooms[0].clone();
                        if fault==Fault::NoState {changed["id"]=json!(9);}
                        pushes.extend(frame(20603,json!({"room_list":[changed]})));
                        pushes.extend(result);
                        if self.guess_return==200 {pushes.extend(frame(20600,self.base.clone()));}
                        ack=pushes;
                    }
                },
                _=>{if fault!=Fault::NoState{self.complete_room();}let awards=crate::labyrinth::reward_pairs(&crate::labyrinth::Rules::bundled().unwrap().event(event as u32).unwrap()["items"]).unwrap();ack.extend(self.awards(&awards,fault));if self.portal{self.rooms.push(native(20602,json!({"room_list":[{"id":2,"status":3,"evt_id":99999}]}))["room_list"][0].clone());}},
            }},
            _=>panic!("unexpected maze mutation {command}"),
        }ack
    }
}
#[derive(Default)]struct Trace{commands:Vec<u16>,writes:Vec<(u16,Value)>,controls:Vec<u16>,partial:bool,accepted:Option<Instant>,settled:Option<Instant>}
async fn serve(peer:&mut TcpStream,world:&mut World,fault:Fault,started:Instant)->Trace{
    serve_until(peer,world,fault,started,false).await
}
async fn serve_until(peer:&mut TcpStream,world:&mut World,fault:Fault,started:Instant,handoff:bool)->Trace{let mut trace=Trace::default();loop{
    let mut head=[0;4];if tokio::time::timeout(Duration::from_secs(95),peer.read_exact(&mut head)).await.expect("original maze90/20 watchdog").is_err(){break;}
    let size=u32::from_be_bytes(head)as usize;assert!((2..16*1024*1024).contains(&size));let mut body=vec![0;size];let mut have=0;while have<size{match peer.read(&mut body[have..]).await{Ok(0)|Err(_)=>break,Ok(size)=>have+=size}}if have<size{trace.partial=true;break;}
    let command=u16::from_be_bytes(body[..2].try_into().unwrap());if command==1197{continue;}trace.commands.push(command);let value=decoded(&Request111{command,body:body[2..].to_vec(),complete:true,signature:needs_signature(command)});
    let reply=match command{
        20605|20608|20610|20620|20635=>{trace.writes.push((command,value.clone()));let out=world.mutate(command,&value,fault);if world.battle{trace.accepted=world.battle_at;}out},
        20028|20001=>{trace.controls.push(command);let mut out=frame(command,json!({"code":1}));out.extend(frame(20002,json!({"combat_type":6,"action_count":1})));out},
        20019=>{trace.controls.push(command);frame(20004,json!({"combat_type":6,"action_count":world.turn}))},
        20005=>{trace.controls.push(command);if fault==Fault::NoSettlement{continue;}if fault==Fault::ResumeBattle&&world.turn==1{world.turn=2;frame(20013,json!({"combat_type":6,"objects":[{"object_id":7,"group":1,"owner_id":world.rid,"owner_srv_id":"ns_300","hp":100,"hp_max":100}]}))}else if fault==Fault::LongBattle&&world.battle_at.unwrap().elapsed()<Duration::from_secs(22){tokio::time::sleep(Duration::from_secs(2)).await;world.turn+=1;frame(20002,json!({"combat_type":6,"action_count":world.turn}))}else{trace.settled=Some(Instant::now());world.settle(fault)}},
        20633 if !world.merchant.is_empty()=>{trace.writes.push((command,value.clone()));world.mutate(command,&value,fault)},
        20633|20607|20611|20062=>panic!("maze sent unselected purchase/restart/skip {command}"),
        _=>world.query(command,started,fault),
    };if !reply.is_empty()&&peer.write_all(&reply).await.is_err(){break;}
    if handoff && world.mutations == 1 && trace.commands.ends_with(&[20030,20600,1199]){break;}
}trace}
pub(in crate::transport) async fn lobby_labyrinth_peer(
    peer: &mut TcpStream, started: Instant, rid: u32, now: u32, wallet: Value, bag: Vec<Value>,
) -> (Value, Vec<Value>) {
    let mut world = World::new(rid);
    world.epoch = now;
    world.base["start_time"] = json!(now - 100);
    world.base["end_time"] = json!(now + 172800);
    world.wallet.as_object_mut().unwrap().extend(wallet.as_object().unwrap().clone());
    world.bags.insert(10500, bag);
    let trace = serve_until(peer, &mut world, Fault::None, started, true).await;
    assert_eq!(trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(), [20620]);
    assert_eq!(world.base["is_all_finish"], 1);
    (world.wallet, world.bags.remove(&10500).unwrap())
}
struct Fixture{root:tempfile::TempDir,source:PathBuf,settings:Store,authority:Authority,actor:Actor,peer:TcpStream,started:Instant}
async fn fixture(options:Value,rid:u32,shared:Option<PathBuf>,epoch:u32,alias:&str)->Fixture{
    let root=tempfile::Builder::new().prefix("迷宫 原始 % ").tempdir().unwrap();let source=shared.unwrap_or_else(||root.path().join("legacy"));if !source.exists(){fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"labyrinth":options})).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();}
    let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();
    add_accounts(root.path(),rid,&["recruit71",alias]);
    selected_fixture(root,source,settings,rid,epoch,alias).await
}
fn add_accounts(root:&Path,rid:u32,names:&[&str]){
    let directory=root.join("accounts");fs::create_dir_all(&directory).unwrap();
    let store=AccountStore::new(directory.join("accounts.protected"));let mut saved=store.snapshot().unwrap();
    for &name in names{
        if saved.accounts.iter().any(|row|row.account==name){continue;}
        let mut row=NewAccount::temporary(name.into(),"fixture-password".into(),Channel::Gjx);
        row.binding=Some(Binding{rid,server_id:"ns_300".into(),name:"Fixture".into()});
        saved=store.add(saved.revision.as_deref(),row).unwrap();
    }
}
#[inline(never)]
fn selected_fixture(root:tempfile::TempDir,source:PathBuf,settings:Store,rid:u32,epoch:u32,alias:&str)
    ->std::pin::Pin<Box<dyn std::future::Future<Output=Fixture>+'_>>{
    Box::pin(async move{
        let store=AccountStore::new(root.path().join("accounts").join("accounts.protected"));
        let library=store.snapshot().unwrap();
        let id=library.accounts.iter().find(|row|row.account==alias).unwrap().id.clone();
        let guard=store.select_batch(library.revision.as_deref(),&[id.clone()]).unwrap().guard_for(&id).unwrap().unwrap();
        let saved=settings.snapshot().unwrap();
        let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
        let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,epoch).await;
        actor.heartbeat_interval=Duration::from_secs(600);
        let started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();
        let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
        let role=crate::login::gateway::Role{rid,server_id:"ns_300".into(),name:"Fixture".into(),level:120};
        let authority=Authority::selected_account274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role,alias).await;
        Fixture{root,source,settings,authority,actor,peer,started}
    })
}
fn workspace(options:Value,names:&[&str])->(tempfile::TempDir,PathBuf,Store){
    let root=tempfile::tempdir().unwrap();
    let settings=Store::new(root.path().join("settings.protected"));
    let saved=settings.create_local_workspace(None).unwrap();
    settings.save_task(saved.revision.as_deref(),"labyrinth",options).unwrap();
    let source=settings.legacy_source().unwrap().unwrap();
    add_accounts(root.path(),7,names);
    (root,source,settings)
}
fn protected_maze_options(raw:&[u8])->Value{
    let plain=crate::credentials::unprotect(std::str::from_utf8(raw).unwrap()).unwrap();
    serde_json::from_slice::<Value>(&plain).unwrap()["params"]["labyrinth"].clone()
}
struct Run{batch:Result<crate::tasks::Batch,String>,trace:Trace,_root:tempfile::TempDir,source:PathBuf,settings:Store}
#[inline(never)]fn execute(f:Fixture,world:World,fault:Fault)->std::pin::Pin<Box<dyn std::future::Future<Output=Run>>>{Box::pin(run(f,world,fault))}
async fn run(f:Fixture,mut world:World,fault:Fault)->Run{let _reset=crate::transport::labyrinth_native::HookReset;if fault==Fault::PartialWrite{crate::transport::labyrinth_native::partial_next();}let Fixture{root,source,settings,authority,actor,mut peer,started}=f;let(service,execution,http)=authority.arena315_into_service().await;let rid=world.rid;
    let caller=async{assert!(service.run_tasks(vec!["labyrinth".into()],7,rid,"ns_300".into(),execution.reward_admission().clone()).await.is_err());let batch=service.run_admitted_tasks(vec!["labyrinth".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;batch};
    let(batch,(),trace)=tokio::join!(caller,actor.run(),serve(&mut peer,&mut world,fault,started));assert_eq!(http.completed().0,0);eprintln!("[labyrinth-native-trace] commands={:?} writes={:?} controls={:?} partial={}",trace.commands,trace.writes,trace.controls,trace.partial);eprintln!("[labyrinth-native-result] batch={batch:?}");Run{batch,trace,_root:root,source,settings}
}
fn result(run:&Run)->&crate::free_rewards::ResultSummary{&run.batch.as_ref().unwrap().results[0]}
fn records(path:&Path)->Vec<Value>{if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();if !db.query_row::<bool,_,_>("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='labyrinth_attempts_v1')",[],|r|r.get(0)).unwrap(){return vec![];}let mut query=db.prepare("SELECT record_json FROM labyrinth_attempts_v1 ORDER BY rowid").unwrap();let result=query.query_map([],|r|r.get::<_,String>(0)).unwrap().map(|raw|serde_json::from_str(&raw.unwrap()).unwrap()).collect();result}

fn merchant_world(epoch:u32)->World {
    let mut world=World::new(7);
    world.epoch=epoch;
    world.merchant=vec![
        json!({"id":1,"bid":72001,"num":2,"pay_type":3,"pay_val":10,"is_buy":0,"discount":5}),
        json!({"id":2,"bid":72002,"num":1,"pay_type":1,"pay_val":200,"is_buy":0,"discount":10}),
        json!({"id":3,"bid":72003,"num":1,"pay_type":1,"pay_val":200,"is_buy":1,"discount":10}),
        json!({"id":256,"bid":72004,"num":1,"pay_type":1,"pay_val":200,"is_buy":0,"discount":10}),
    ];
    world
}

struct MerchantRun {
    trace:Trace, result:Option<crate::login::service::LabyrinthMerchantPurchase>,
    history_path:PathBuf, journal:PathBuf, _root:tempfile::TempDir,
}

#[inline(never)]
fn run_merchant(
    f:Fixture,mut world:World,fault:Fault,buy:bool,eligible:bool,
)->std::pin::Pin<Box<dyn std::future::Future<Output=MerchantRun>>>{
    Box::pin(async move{
        let Fixture{root,source,settings:_,authority,actor,mut peer,started}=f;
        let journal=source.join("diamond_spending.sqlite3");
        let history_path=root.path().join("run-history-v1.sqlite3");
        let history_before=fs::read(&history_path).ok();
        let journal_before=fs::read(&journal).ok();
        let (service,execution,http)=authority.arena315_into_service().await;
        if buy {http.repeat_first_pending_for_fixture(1);}
        let caller=Box::pin(async {
            let shelf=service.labyrinth_merchant_snapshot(7,7,"ns_300".into(),execution.clone(),service.operation_revision()).await.unwrap();
            assert_eq!(shelf.rows.iter().map(|row|(row.id,row.sold,row.buyable)).collect::<Vec<_>>(),
                [(1,false,eligible),(2,false,eligible),(3,true,false),(256,false,false)]);
            assert_eq!(fs::read(&history_path).ok(),history_before);
            assert_eq!(fs::read(&journal).ok(),journal_before);
            let result=if buy {
                let purchased=service.labyrinth_merchant_buy(7,7,"ns_300".into(),execution.clone(),service.operation_revision(),shelf.offer_id,1).await.unwrap();
                assert!(service.labyrinth_merchant_buy(7,7,"ns_300".into(),execution,service.operation_revision(),shelf.offer_id,1).await.is_err());
                Some(purchased)
            } else {
                assert!(service.labyrinth_merchant_buy(7,7,"ns_300".into(),execution,service.operation_revision(),shelf.offer_id,1).await.is_err());
                None
            };
            service.disconnect().await;
            result
        });
        let(result,(),trace)=tokio::join!(caller,Box::pin(actor.run()),Box::pin(serve(&mut peer,&mut world,fault,started)));
        assert_eq!(http.completed().0,0);
        assert!(trace.commands.iter().all(|command|*command==20633||crate::labyrinth::MERCHANT_READ_COMMANDS.contains(command)));
        assert!(trace.controls.is_empty());
        MerchantRun{trace,result,history_path,journal,_root:root}
    })
}

#[tokio::test]
async fn labyrinth_merchant_reads_purchases_one_row_and_does_not_replay() {
    let mut saved=options();saved["advance"]=json!(false);saved["dry_run"]=json!(true);
    let (root,source,settings)=workspace(saved,&["recruit71"]);
    let current=settings.snapshot().unwrap();
    let mut care=current.care.clone();
    care["spending"]["day_limit"]=json!(100);
    care["spending"]["reserve"]=json!(100);
    care["spending"]["categories"]["merchant"]=json!(100);
    settings.save_care(current.revision.as_deref(),None,care).unwrap();
    let f=selected_fixture(root,source,settings,7,NOW,"recruit71").await;
    let run=run_merchant(f,merchant_world(NOW),Fault::None,true,true).await;
    assert_eq!(run.trace.writes,[(20633,json!({"id":1}))]);
    let bought=run.result.unwrap();
    assert_eq!((bought.outcome.kind,bought.outcome.done),(Kind::Completed,1),"{}",bought.outcome.detail);
    let record=crate::history::Store::new(&run.history_path).get(&bought.history_id.unwrap()).unwrap().unwrap();
    assert_eq!(record.results[0].task,"labyrinth_merchant");
    assert!(record.verification.is_empty());
    let rows=records(&run.journal);
    assert_eq!(rows.len(),1);
    assert_eq!(rows[0]["state"],"complete");
    let db=Connection::open_with_flags(&run.journal,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row("SELECT category,reserved,spent,state FROM entries",[],|r|
        Ok((r.get::<_,String>(0)?,r.get::<_,u32>(1)?,r.get::<_,u32>(2)?,r.get::<_,String>(3)?))).unwrap(),
        ("merchant".into(),10,10,"confirmed".into()));
}

#[tokio::test]
async fn labyrinth_merchant_price_change_never_sends_or_creates_receipt() {
    let f=Box::pin(fixture(options(),7,None,NOW,"recruit71")).await;
    let run=run_merchant(f,merchant_world(NOW),Fault::MerchantPrice,true,true).await;
    assert!(run.trace.writes.is_empty());
    assert_eq!(run.result.unwrap().outcome.kind,Kind::Failed);
    assert!(!run.journal.exists());
    assert!(!run.history_path.exists());
}

#[tokio::test]
async fn labyrinth_merchant_wrong_ack_keeps_pending_across_account_alias_and_day() {
    let f=Box::pin(fixture(options(),7,None,NOW,"recruit71")).await;
    let source=f.source.clone();
    let mut world=merchant_world(NOW);world.merchant[0]["pay_type"]=json!(1);
    let first=run_merchant(f,world,Fault::MerchantAck,true,true).await;
    assert_eq!(first.trace.writes,[(20633,json!({"id":1}))]);
    let pending=first.result.unwrap();
    assert_eq!(pending.outcome.kind,Kind::Pending);
    assert_eq!(serde_json::to_value(&pending.outcome).unwrap()["writeResultUnknown"],true);
    let saved=records(&first.journal);
    assert_eq!(saved.len(),1);assert_eq!(saved[0]["state"],"ack");
    let f=Box::pin(fixture(options(),7,Some(source),NOW+86400,"merchant-next-alias")).await;
    let second=run_merchant(f,merchant_world(NOW+86400),Fault::None,false,false).await;
    assert!(second.trace.writes.is_empty());
    assert_eq!(records(&second.journal),saved);
}

pub(in crate::transport) fn assert_lobby_labyrinth_receipt(path: &Path) {
    let rows = records(path);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["state"], "complete");
}

#[tokio::test]
async fn labyrinth_local_workspace_confirms_rooms_and_reopens_source_receipts(){
    let mut saved=options();
    saved.as_object_mut().unwrap().remove("mora_bet");
    let (root,source,settings)=workspace(saved,&["recruit71"]);
    let protected=fs::read(root.path().join("settings.protected")).unwrap();
    let accounts=fs::read(root.path().join("accounts").join("accounts.protected")).unwrap();
    let f=selected_fixture(root,source,settings,7,NOW,"recruit71").await;
    let run=execute(f,World::new(7),Fault::None).await;
    assert_eq!(result(&run).kind,Kind::Completed,"{}",result(&run).detail);
    assert_eq!(result(&run).done,1);
    assert_eq!(run.trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),[20620]);
    let path=run.source.join("diamond_spending.sqlite3");
    let rows=records(&path);
    assert_eq!(rows.len(),1);
    assert_eq!(rows[0]["state"],"complete");
    let source=&rows[0]["before"]["source"]["sourceReceipt"];
    assert!(source["raw_sources"].as_object().unwrap().values().all(Value::is_null));
    let original=protected_maze_options(&protected);
    assert_eq!(source["options"],original);
    assert_eq!(original["mora_bet"],4);
    let mut normalized=original.clone();
    normalized["mora_bet"]=json!(0);
    assert_eq!(crate::settings::labyrinth::source_record::replay(source).unwrap(),normalized);
    let mut historical=source.clone();
    historical["schema"]=json!(1);
    assert_eq!(crate::settings::labyrinth::source_record::replay(&historical).unwrap(),original);
    let id=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    assert!(!crate::economic::Journal::for_role(&path,&id,7,"ns_300").unwrap().labyrinth_pending().unwrap());
    assert_eq!(fs::read(run._root.path().join("settings.protected")).unwrap(),protected);
    assert_eq!(fs::read(run._root.path().join("accounts").join("accounts.protected")).unwrap(),accounts);
    assert!(!run.source.join("task_params.json").exists());
}

#[tokio::test]
async fn labyrinth_local_workspace_guess_requires_a_saved_wager(){
    for explicitly_saved in [false,true]{
        let mut saved=options();
        if explicitly_saved{saved["mora_bet"]=json!(4);}
        else{saved.as_object_mut().unwrap().remove("mora_bet");}
        let (root,source,settings)=workspace(saved,&["recruit71"]);
        assert_eq!(settings.snapshot().unwrap().params["labyrinth"]["mora_bet"],if explicitly_saved{4}else{0});
        let mut world=World::new(7);
        world.rooms[0]["evt_id"]=json!(110022);
        let f=selected_fixture(root,source,settings,7,NOW,"recruit71").await;
        let run=execute(f,world,Fault::None).await;
        let path=run.source.join("diamond_spending.sqlite3");
        if !explicitly_saved{
            assert_eq!(result(&run).done,0);
            assert!(run.trace.writes.is_empty());
            assert!(records(&path).is_empty());
            continue;
        }
        assert_eq!(result(&run).kind,Kind::Completed,"{}",result(&run).detail);
        assert_eq!(run.trace.writes.len(),1);
        let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let values:(u32,u32)=db.query_row("SELECT spent,income FROM entries WHERE category='labyrinth'",[],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();
        assert_eq!(values,(200,220));
    }
}

#[tokio::test]
async fn labyrinth_local_workspace_same_role_alias_cannot_retry_unknown_room(){
    let (root,source,settings)=workspace(options(),&["recruit71","maze-local-alias"]);
    let f=selected_fixture(root,source,settings,7,NOW,"recruit71").await;
    let first=execute(f,World::new(7),Fault::MissingAck).await;
    assert_eq!(result(&first).kind,Kind::Pending);
    assert_eq!(first.trace.writes.len(),1);
    let path=first.source.join("diamond_spending.sqlite3");
    let original=records(&path);
    assert_eq!(original.len(),1);
    assert_eq!(original[0]["state"],"wire_entered");
    let mut world=World::new(7);world.epoch=NOW+86400;
    let f=selected_fixture(first._root,first.source,first.settings,7,world.epoch,"maze-local-alias").await;
    let retry=execute(f,world,Fault::None).await;
    assert_eq!(result(&retry).kind,Kind::Pending);
    assert!(retry.trace.commands.is_empty());
    assert_eq!(records(&path),original);
}
#[tokio::test]async fn labyrinth_native_original_open_then_event_confirms_room_without_double_counting(){let f=fixture(options(),7,None,NOW,"recruit71").await;let original=fs::read(f.source.join("task_params.json")).unwrap();let mut world=World::new(7);world.rooms[0]["status"]=json!(1);world.rooms[0]["evt_id"]=json!(0);let run=execute(f,world,Fault::None).await;assert_eq!(result(&run).kind,Kind::Completed);assert_eq!(result(&run).done,1);assert_eq!(run.trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),vec![20608,20620]);let rows=records(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),2);assert!(rows.iter().all(|row|row["state"]=="complete"));assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),original);}
#[tokio::test]async fn labyrinth_native_battle_same_owner_controls_settlement_and_generic_room_zero_readback(){let mut world=World::new(7);world.rooms[0]["evt_id"]=json!(110000);let run=execute(fixture(options(),7,None,NOW,"recruit71").await,world,Fault::None).await;assert_eq!(result(&run).kind,Kind::Completed);assert_eq!(result(&run).done,1);assert_eq!(run.trace.controls,vec![20028,20019,20005]);assert!(records(&run.source.join("diamond_spending.sqlite3")).iter().all(|row|row["state"]=="complete"));}
#[tokio::test]async fn labyrinth_native_long_fight_keeps_progress_and_refreshes_actual1199_inside_original90(){let mut world=World::new(7);world.rooms[0]["evt_id"]=json!(110000);let run=execute(fixture(options(),7,None,NOW,"recruit71").await,world,Fault::LongBattle).await;assert_eq!(result(&run).kind,Kind::Completed);let elapsed=run.trace.settled.unwrap().duration_since(run.trace.accepted.unwrap());assert!(elapsed>=Duration::from_secs(22)&&elapsed<Duration::from_secs(90));assert!(run.trace.commands.iter().filter(|c|**c==1199).count()>8);assert!(!run.trace.commands.contains(&20062));}
#[tokio::test]async fn labyrinth_native_wrong_settlement_missing_credit_and_room_noncompletion_stay_unknown(){for fault in[Fault::WrongRoom,Fault::NoState,Fault::NoCredit,Fault::NoSettlement]{let mut world=World::new(7);world.rooms[0]["evt_id"]=json!(110000);let run=execute(fixture(options(),7,None,NOW,"recruit71").await,world,fault).await;assert_eq!(result(&run).kind,Kind::Pending);assert_eq!(result(&run).done,0);assert_eq!(run.trace.writes.len(),1);assert_ne!(records(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");}}
#[tokio::test]async fn labyrinth_native_unknown_partial_and_saved_alias_next_day_never_replay_other_role_runs(){for fault in[Fault::MissingAck,Fault::PartialWrite]{let first=execute(fixture(options(),7,None,NOW,"recruit71").await,World::new(7),fault).await;assert_eq!(result(&first).kind,Kind::Pending);
        assert!(result(&first).detail.contains("结算待核实，未重发"));
        assert!(!result(&first).detail.contains("发送前角色"));
        let path=first.source.join("diamond_spending.sqlite3");let original=records(&path);assert_eq!(original.len(),1);assert_eq!(first.trace.partial,fault==Fault::PartialWrite);let mut world=World::new(7);world.epoch=NOW+86400;let next=execute(fixture(options(),7,Some(first.source.clone()),NOW+86400,"maze-new-alias").await,world,Fault::None).await;assert_eq!(result(&next).kind,Kind::Pending);assert!(next.trace.commands.is_empty());assert_eq!(records(&path),original);let other=execute(fixture(options(),9,Some(first.source.clone()),NOW,"maze-other-role").await,World::new(9),Fault::None).await;assert_eq!(result(&other).kind,Kind::Completed);assert_eq!(result(&other).done,1);assert_eq!(records(&path)[0],original[0]);}}
#[tokio::test]async fn labyrinth_native_room_limit_preserves_confirmed_prefix_and_does_not_mark_whole_maze_complete(){let mut value=options();value["max_rooms"]=json!(1);let mut world=World::new(7);world.portal=true;world.base["id"]=json!(99);world.base["current_id"]=json!(99);let run=execute(fixture(value,7,None,NOW,"recruit71").await,world,Fault::None).await;assert_eq!(result(&run).done,1);assert_eq!(result(&run).kind,Kind::Failed);assert_eq!(run.trace.writes.len(),1);assert_eq!(records(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");}
fn guess_before_portal(income: u64) -> World {
    let mut world = World::new(7);
    world.portal = true;
    world.base["id"] = json!(99);
    world.base["current_id"] = json!(99);
    world.base["is_kill_boss"] = json!(1);
    world.guess_return = income;
    world.rooms[0]["evt_id"] = json!(110022);
    world.rooms.push(native(20602, json!({"room_list":[{"id":2,"status":3,"evt_id":99999}]}))["room_list"][0].clone());
    world
}

#[tokio::test]
async fn labyrinth_native_guess_uses_saved200_gross_debit_and_independent220_income() {
    for income in [200, 220, 260] {
        let mut value = options();
        value["mora_bet"] = json!(4);
        let run = execute(fixture(value, 7, None, NOW, "recruit71").await, guess_before_portal(income), Fault::None).await;
        assert_eq!(result(&run).kind, Kind::Completed, "{}", result(&run).detail);
        assert!(result(&run).detail.contains(&format!("钻石净变动+{}", income - 200)));
        assert_eq!(run.trace.writes.len(), 2);
        assert_eq!(run.trace.writes[0].1["ext_list"], json!([{"type":1,"val":1},{"type":2,"val":4}]));
        assert_eq!(run.trace.writes[1].1["room_id"], 2);
        let db = Connection::open_with_flags(run.source.join("diamond_spending.sqlite3"), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let values: (u64, u64) = db.query_row("SELECT SUM(spent),SUM(income) FROM entries WHERE category='labyrinth'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(values, (200, income));
    }
}

#[tokio::test]
async fn labyrinth_free_chest_requires_matching_inventory_and_recovers_without_reopening() {
    let chest=||{
        let mut world=World::new(7);
        world.rooms[0]["evt_id"]=json!(110005);
        world
    };
    let run=execute(fixture(options(),7,None,NOW,"recruit71").await,chest(),Fault::None).await;
    assert_eq!(result(&run).kind,Kind::Completed);
    let stored=records(&run.source.join("diamond_spending.sqlite3"));
    assert_eq!(stored[0]["known"]["facts"]["resources"]["observedCredits"]["10450"],120);
    let partial=execute(fixture(options(),7,None,NOW,"recruit71").await,chest(),Fault::NoCredit).await;
    assert_eq!(result(&partial).kind,Kind::Pending);
    let mut current=chest();
    current.complete_room();
    current.epoch=NOW+120;
    current.awards(&BTreeMap::from([(10450,120)]),Fault::None);
    let reopened=execute(fixture(options(),7,Some(partial.source.clone()),current.epoch,"recruit71").await,current,Fault::None).await;
    assert!(reopened.trace.writes.is_empty());
    assert_eq!(result(&reopened).kind,Kind::Completed);
}

#[tokio::test]
async fn labyrinth_battle_accepts_code_two_and_native_ready_before_quiet_wait() {
    let mut world=World::new(7);
    world.rooms[0]["evt_id"]=json!(110000);
    let run=execute(fixture(options(),7,None,NOW,"recruit71").await,world,Fault::NativeReady).await;
    assert_eq!(result(&run).kind,Kind::Completed);
    assert_eq!(run.trace.writes.len(),1);
    assert_eq!(run.trace.controls,vec![20001,20019,20005]);
}

#[tokio::test]
async fn labyrinth_interrupted_battle_checks_idle_hp_and_no_replay_of_finished_room() {
    check_interrupted_room_at(NOW+120).await;
}

#[tokio::test]
async fn labyrinth_interrupted_battle_next_day_same_map_requires_completion() {
    check_interrupted_room_at(NOW+86400).await;
}

async fn check_interrupted_room_at(read_time:u32) {
    let battle=||{
        let mut w=World::new(7);
        w.rooms[0]["evt_id"]=json!(110000);
        w
    };
    {
        let first=execute(fixture(options(),7,None,NOW,"recruit71").await,battle(),Fault::InterruptedReady).await;
        assert_eq!(result(&first).kind,Kind::Pending);
        let path=first.source.join("diamond_spending.sqlite3");
        let original=records(&path);
        assert_eq!(original[0]["state"],"ack");
        for variant in 0..4 {
            let mut next=battle();
            next.epoch=read_time;
            next.team["combat_num"]=json!(1);
            if variant==0 {next.battle=true;}
            if variant==1 {next.team["partners"][0]["now_hp"]=json!(80);}
            if variant==3 {next.complete_room();}
            let f=fixture(options(),7,Some(first.source.clone()),next.epoch,"recruit71").await;
            let run=execute(f,next,Fault::NativeReady).await;
            if variant<3 {
                assert_eq!(result(&run).kind,Kind::Pending);
                assert!(run.trace.writes.is_empty());
                assert_eq!(records(&path),original);
            } else {
                assert_eq!(result(&run).kind,Kind::Completed,"{}",result(&run).detail);
                assert!(run.trace.writes.is_empty());
                let mut recovered=records(&path)[0].clone();
                assert_eq!(recovered.as_object_mut().unwrap().remove("readback").unwrap()["income"],0);
                assert_eq!(recovered,original[0]);
            }
        }
    }
}

#[tokio::test]
async fn labyrinth_interrupted_guess_rechecks_the_room_and_never_rebets() {
    let mut value=options();
    value["mora_bet"]=json!(4);
    let first=execute(fixture(value.clone(),7,None,NOW,"recruit71").await,
        guess_before_portal(260),Fault::MissingAck).await;
    assert_eq!(result(&first).kind,Kind::Pending);
    let path=first.source.join("diamond_spending.sqlite3");
    let proof=records(&path);
    assert_eq!(proof[0]["state"],"wire_entered");
    for step in 0..5 {
        let mut world=guess_before_portal(260);
        world.epoch=NOW+90;
        if step!=0 {world.complete_room();}
        if step==1 {world.rooms[0]["evt_id"]=json!(110018);}
        world.wallet["gold"]=json!(if step==2 {10061} else {10060});
        let alias=if step==3 {"different-alias"} else {"recruit71"};
        let run=execute(fixture(value.clone(),7,Some(first.source.clone()),NOW+90,alias).await,world,Fault::None).await;
        if step<4 {
            assert_eq!(result(&run).kind,Kind::Pending);
            assert!(run.trace.writes.is_empty());
            assert_eq!(records(&path),proof);
            continue;
        }
        assert_eq!(result(&run).kind,Kind::Completed,"{}",result(&run).detail);
        assert_eq!(run.trace.writes.len(),1);
        assert_eq!(run.trace.writes[0].1["room_id"],2);
        let mut recovered=records(&path)[0].clone();
        assert_eq!(recovered.as_object_mut().unwrap().remove("readback").unwrap()["income"],260);
        assert_eq!(recovered,proof[0]);
        let db=Connection::open(&path).unwrap();
        let row:(u64,u64,String)=db.query_row("SELECT spent,income,state FROM entries WHERE category='labyrinth'",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!(row,(200,260,"confirmed".into()));
    }
}

#[tokio::test]
async fn labyrinth_result_push_for_wrong_room_never_settles_or_advances() {
    let mut value=options();value["mora_bet"]=json!(4);
    let run=execute(fixture(value,7,None,NOW,"recruit71").await,guess_before_portal(260),Fault::NoState).await;
    assert_eq!(result(&run).kind,Kind::Pending);
    assert_eq!(run.trace.writes.len(),1);
    let rows=records(&run.source.join("diamond_spending.sqlite3"));
    assert_eq!(rows[0]["ack"]["command"],20621);
    assert_ne!(rows[0]["state"],"complete");
}

#[tokio::test]
async fn labyrinth_native_guess_explicitly_off_after_boss_uses_only_the_portal() {
    let run = execute(fixture(options(), 7, None, NOW, "recruit71").await, guess_before_portal(220), Fault::None).await;
    assert_eq!(run.trace.writes.len(), 1);
    assert_eq!(run.trace.writes[0].1, json!({"room_id":2,"action":1,"ext_list":[]}));
    assert_eq!(result(&run).kind, Kind::Completed, "{}", result(&run).detail);
    assert!(!result(&run).detail.contains("钻石净变动"));
}
#[tokio::test]async fn labyrinth_native_closed_cycle_and_explicit_zero_room_limit_send_no_mutation(){for mode in 0..2{let mut value=options();let mut world=World::new(7);if mode==0{world.base["end_time"]=json!(NOW-1);}else{value["max_rooms"]=json!(0);}let run=execute(fixture(value,7,None,NOW,"recruit71").await,world,Fault::None).await;assert!(run.trace.writes.is_empty());assert_eq!(result(&run).done,0);assert!(records(&run.source.join("diamond_spending.sqlite3")).is_empty());if mode==0{assert_eq!(result(&run).kind,Kind::Ready);}else{assert!(run.trace.commands.is_empty());assert_eq!(result(&run).kind,Kind::Skipped);}}}

#[tokio::test]
async fn labyrinth_native_empty_current_cycle_selects_original_roster_then_progresses_without_hidden_restart(){
    let mut world=World::new(7);world.team=native(20604,json!({}));world.rooms.clear();world.base["is_all_finish"]=json!(1);
    let run=execute(fixture(options(),7,None,NOW,"recruit71").await,world,Fault::None).await;
    assert_eq!(result(&run).kind,Kind::Completed);assert_eq!(result(&run).done,1);
    assert_eq!(run.trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),vec![20605,20620]);
    assert_eq!(run.trace.writes[0].1,json!({"plist":[{"id":7}]}));
    assert!(records(&run.source.join("diamond_spending.sqlite3")).iter().all(|row|row["state"]=="complete"));
}

#[tokio::test]
async fn labyrinth_native_question_preview_only_requires_separate_answer(){
    let mut world=World::new(7);
    world.rooms[0]["evt_id"]=json!(110009);
    let mut second=world.team["partners"][0].clone();
    second["partner_id"]=json!(8);
    second["bid"]=json!(1002);
    world.team["partners"].as_array_mut().unwrap().push(second.clone());
    world.roster["partners"].as_array_mut().unwrap().push(second);
    let run=execute(fixture(options(),7,None,NOW,"recruit71").await,world,Fault::PreviewOnly).await;
    assert_eq!(result(&run).kind,Kind::Completed,"{}",result(&run).detail);
    assert_eq!(result(&run).done,1);
    assert_eq!(run.trace.writes.len(),2);
    let rows=records(&run.source.join("diamond_spending.sqlite3"));
    assert_eq!(rows[0]["ack"]["command"],20623);
    assert_eq!(rows[1]["ack"]["command"],20620);
}
#[tokio::test]
async fn labyrinth_native_question_detail_and_answer_each_keep_original_push_and_distinct_attempt(){
    let mut world=World::new(7);world.rooms[0]["evt_id"]=json!(110009);
    let run=execute(fixture(options(),7,None,NOW,"recruit71").await,world,Fault::None).await;
    assert_eq!(result(&run).kind,Kind::Completed);assert_eq!(result(&run).done,1);assert_eq!(run.trace.writes.len(),2);
    assert_eq!(run.trace.writes[0].1,json!({"room_id":1,"action":0,"ext_list":[]}));
    assert_eq!(run.trace.writes[1].1,json!({"room_id":1,"action":1,"ext_list":[{"type":1,"val":1}]}));
    let rows=records(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),2);assert!(rows.iter().all(|row|row["state"]=="complete"));assert_ne!(rows[0]["before"]["attempt"],rows[1]["before"]["attempt"]);
}

#[tokio::test]
async fn labyrinth_native_real_final_sql_busy_rechecks_cancellation_before_any_socket_byte(){
    use std::sync::{Arc,atomic::{AtomicUsize,Ordering},mpsc};
    let _reset=crate::economic::labyrinth_sql_observer::Reset;
    let reached=Arc::new(AtomicUsize::new(0));let observed=reached.clone();
    crate::transport::labyrinth_native::set_test_hook("before-socket",Box::new(move|owner|{
        let target=owner.path().to_owned();let holder_path=target.clone();let cancel=owner.admission().cancel().clone();
        crate::economic::labyrinth_sql_observer::arm_busy(target,Box::new(move|production|{
            assert!(production.is_autocommit());let holder=Connection::open(holder_path).unwrap();holder.execute_batch("BEGIN EXCLUSIVE").unwrap();
            let(release,wait)=mpsc::channel();let(done,joined)=mpsc::channel();
            std::thread::spawn(move||{wait.recv_timeout(Duration::from_secs(5)).unwrap();cancel.cancel();holder.execute_batch("COMMIT").unwrap();done.send(()).unwrap();});
            Box::new(move|remaining|{assert_eq!(observed.fetch_add(1,Ordering::SeqCst),0);release.send(()).unwrap();joined.recv_timeout(remaining).unwrap();})
        }),Box::new(|production|assert!(!production.is_autocommit())));
    }));
    let run=execute(fixture(options(),7,None,NOW,"recruit71").await,World::new(7),Fault::None).await;
    assert_eq!(reached.load(Ordering::SeqCst),1);assert_eq!(result(&run).done,0);assert!(run.trace.writes.is_empty());assert!(!run.trace.partial);
    let rows=records(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"not_sent");
}

#[tokio::test]
async fn labyrinth_native_confirmed_room_prefix_survives_second_unknown_open_without_replaying_first(){
    let mut world=World::new(7);world.portal=true;world.base["id"]=json!(99);world.base["current_id"]=json!(99);
    let run=execute(fixture(options(),7,None,NOW,"recruit71").await,world,Fault::SecondUnknown).await;
    assert_eq!(result(&run).kind,Kind::Pending);assert_eq!(result(&run).done,1);assert_eq!(run.trace.writes.len(),2);
    let rows=records(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),2);assert_eq!(rows[0]["state"],"complete");assert_ne!(rows[1]["state"],"complete");
}

#[tokio::test]
async fn labyrinth_native_portal_follows_original_room_completion_then_independently_reads_next_floor(){
    let mut world=World::new(7);world.portal=true;world.base["id"]=json!(99);world.base["current_id"]=json!(99);
    let run=execute(fixture(options(),7,None,NOW,"recruit71").await,world,Fault::None).await;
    assert_eq!(result(&run).kind,Kind::Completed);assert_eq!(result(&run).done,1);assert_eq!(run.trace.writes.len(),2);
    assert_eq!(run.trace.writes[0].1["room_id"],1);assert_eq!(run.trace.writes[1].1,json!({"room_id":2,"action":1,"ext_list":[]}));
    let rows=records(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),2);assert!(rows.iter().all(|row|row["state"]=="complete"));
    assert_eq!(rows[1]["known"]["facts"]["after"]["base"]["floor"],100);
    assert_eq!(rows[1]["known"]["facts"]["resources"]["diamondIncome"],0);
}

#[tokio::test]
async fn labyrinth_native_owned_playback_reinitialization_continues_same_fight_without_second_challenge(){
    let mut world=World::new(7);world.rooms[0]["evt_id"]=json!(110000);
    let run=execute(fixture(options(),7,None,NOW,"recruit71").await,world,Fault::ResumeBattle).await;
    assert_eq!(result(&run).kind,Kind::Completed);assert_eq!(result(&run).done,1);assert_eq!(run.trace.writes.len(),1);
    assert_eq!(run.trace.controls,vec![20028,20019,20005,20028,20019,20005]);
    assert_eq!(records(&run.source.join("diamond_spending.sqlite3")).len(),1);
}

#[tokio::test]
async fn labyrinth_question_preview_missing_ack_reopens_without_duplicate_answer(){
    verify_preview_resume(Fault::MissingAck,"未收到应答或题目数据","wire_entered").await;
}
#[tokio::test]
async fn labyrinth_question_preview_ack_without_detail(){
    verify_preview_resume(Fault::PreviewAckOnly,"仅收到应答","ack").await;
}
async fn verify_preview_resume(fault:Fault,message:&str,state:&str){
    let mut world=World::new(7);
    world.rooms[0]["evt_id"]=json!(110009);
    let first=execute(fixture(options(),7,None,NOW,"recruit71").await,world,fault).await;
    assert_eq!(result(&first).kind,Kind::Pending);
    assert!(result(&first).detail.contains(message));
    assert_eq!(first.trace.writes.len(),1);
    assert_eq!(first.trace.writes[0].1["action"],0);
    let mut next=World::new(7);
    next.rooms[0]["evt_id"]=json!(110009);
    next.epoch=NOW+90;
    let run=execute(fixture(options(),7,Some(first.source.clone()),next.epoch,"recruit71").await,next,Fault::None).await;
    assert_eq!(result(&run).kind,Kind::Completed,"{}",result(&run).detail);
    assert_eq!(result(&run).done,1);
    assert_eq!(run.trace.writes.len(),2);
    assert_eq!(run.trace.writes[0].1["action"],0);
    assert_eq!(run.trace.writes[1].1["action"],1);
    let rows=records(&run.source.join("diamond_spending.sqlite3"));
    assert_eq!(rows.len(),3);
    assert_eq!(rows[0]["state"],state);
    assert_eq!(rows[0]["readback"]["income"],0);
}
#[tokio::test]
async fn labyrinth_native_question_preview_combat_change_blocks_answer(){
    let mut world=World::new(7);
    world.rooms[0]["evt_id"]=json!(110009);
    let run=execute(fixture(options(),7,None,NOW,"recruit71").await,world,Fault::PreviewCombatChanged).await;
    assert_eq!(result(&run).kind,Kind::Pending);
    assert_eq!(run.trace.writes.len(),1);
    assert_eq!(run.trace.writes[0].1["action"],0);
}
#[tokio::test]
async fn labyrinth_native_question_preview_counter_reset(){
    let mut world=World::new(7);
    world.rooms[0]["evt_id"]=json!(110009);
    world.team["combat_num"]=json!(1);
    let run=execute(fixture(options(),7,None,NOW,"recruit71").await,world,Fault::PreviewReset).await;
    assert_eq!(result(&run).kind,Kind::Completed,"{}",result(&run).detail);
    assert_eq!(result(&run).done,1);
    assert_eq!(run.trace.writes.len(),2);
    assert_eq!(run.trace.writes[1].1["action"],1);
}
#[tokio::test]
async fn labyrinth_dialogue_preview_lost_ack_only_reopens_view(){
    let mut world=World::new(7);
    world.rooms[0]["evt_id"]=json!(109215);
    let first=execute(fixture(options(),7,None,NOW,"recruit71").await,world,Fault::MissingAck).await;
    assert_eq!(result(&first).kind,Kind::Pending);
    assert_eq!(first.trace.writes.len(),1);
    let mut next=World::new(7);
    next.rooms[0]["evt_id"]=json!(109215);
    next.epoch=NOW+90;
    let run=execute(fixture(options(),7,Some(first.source.clone()),next.epoch,"recruit71").await,next,Fault::MissingAck).await;
    assert_eq!(run.trace.writes.len(),1,"{}",result(&run).detail);
    assert_eq!(run.trace.writes[0].1,json!({"action":0,"room_id":1,"ext_list":[]}));
    assert_eq!(result(&run).done,0);
    let rows=records(&run.source.join("diamond_spending.sqlite3"));
    assert_eq!(rows[0]["state"],"wire_entered");
    assert_eq!(rows[0]["readback"]["income"],0);
}
#[tokio::test]
async fn labyrinth_dialogue_push_checks_event_before_choice(){
    for fault in [Fault::WrongRoom,Fault::None] {
        let mut world=World::new(7);
        world.rooms[0]["evt_id"]=json!(109215);
        let run=execute(fixture(options(),7,None,NOW,"recruit71").await,world,fault).await;
        assert_eq!(run.trace.writes[0].1["action"],0);
        if fault==Fault::WrongRoom {
            assert_eq!(run.trace.writes.len(),1);
            assert_eq!(result(&run).done,0);
        }else{
            assert_eq!(run.trace.writes.len(),2,"{}",result(&run).detail);
            assert_eq!(run.trace.writes[1].1["action"],1);
            assert_eq!(result(&run).done,1,"{}",result(&run).detail);
        }
    }
}
