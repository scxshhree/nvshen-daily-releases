//! Genuine saved Store / AccountGuard / Service / Actor / loopback / SQL tests.
//! Author staging only: TYPE, NATIVE and LIVE are UNRUN.
use super::*;
#[path="interstellar_caretaker_proof_tests.rs"]mod caretaker_proof;
use crate::free_rewards::Kind;
use std::collections::BTreeMap;
#[path="interstellar_gameplay_tests.rs"]mod gameplay;
#[path="interstellar_unknown_tests.rs"]mod unknown;
#[path="interstellar_boundary_tests.rs"]mod boundary;
#[path="interstellar_sql_tests.rs"]mod sql;
#[path="interstellar_controller_tests.rs"]mod controller;
#[path="interstellar_r2_tests.rs"]mod r2;

#[derive(Clone,Copy,Debug,Eq,PartialEq)]
enum Fault{None,MissingAck,DuplicateAck,Reject,CancelAfterAck,DisconnectAfterAck,PartialWrite,
    MissingResult,WrongResult,WrongCombatType,WrongTeam,NoHealthLoss,Loss,NoCredit,DebitRefund,
    MissingPostState,DuplicatePostState,PartialPostState,ChangedCycle,ForeignRole,SourceAfterAck,
    ChangedMap,WrongOffer,DuplicateOffer,MissingOffer,NoRecovery,NoBuff,WrongHire,WrongOrder,
    IdleCombat,LongBattle,Handshake,DayAfterAck,LatePostState,SecondUnknown,SignMissingAck,
    EarlyRound,EarlySkill,MissingPrepareAck,RejectPrepareAck,DuplicatePrepareAck,MultipleSkills,ResumeBattle,HealLoss}

fn native(command:u16,value:Value)->Value{
    fn fill(fields:&[Field],value:&Value)->Value{fields.iter().map(|field|{
        let supplied=value.get(&field.name);let result=if field.kind=="array"{Value::Array(supplied.and_then(Value::as_array).map(|rows|rows.iter().map(|row|fill(&field.fields,row)).collect()).unwrap_or_default())}
            else{supplied.cloned().unwrap_or_else(||if field.kind=="string"{json!("")}else{json!(0)})};(field.name.clone(),result)
    }).collect()}
    fill(&Codec::bundled().unwrap().schema.recv[&command.to_string()],&value)
}
fn frame(command:u16,value:Value)->Vec<u8>{let codec=Codec::bundled().unwrap();let value=native(command,value);let body=codec::encode_fields(&codec.schema.recv[&command.to_string()],&value,0).unwrap();assert_eq!(codec.decode(command,&body).unwrap().data,value);codec::frame(command,&body).unwrap()}
fn hero(id:u32,bid:u32,hp:u32,flag:u32,power:u32)->Value{let row=native(28613,json!({"partners":[{"flag":flag,"partner_id":id,"bid":bid,"lev":160,"star":10,"power":power,"hp_per":hp}]}));row["partners"][0].clone()}
fn tile(line:u32,index:u32,event:u32)->Value{json!({"line":line,"index":index,"evt_id":event,"is_hide":0,"is_walk":0,"combat_power":1000})}
pub(in crate::transport) fn options()->Value{json!({"floors":1,"max_rounds":8,"do_fight":true,"skip_fight":true,"claim_box":true,"claim_order":false,"next_floor":false,"dry_run":false})}
struct World{rid:u32,epoch:u32,reset:u32,role:Value,wallet:Value,map:Value,team:Value,heroes:Vec<Value>,order:Value,buffs:Vec<Value>,claimed:BTreeMap<u32,u64>,bags:BTreeMap<u16,Vec<Value>>,
    battle_awards:BTreeMap<u32,u64>,mutations:u32,fights:u32,replay:u32,pending_fight:Option<Value>,fight_at:Option<Instant>,turn:u32,shop_selected:bool,post_fault_used:bool,full_game:bool,sign_used:bool}
impl World{
    fn new(rid:u32)->Self{let mut world=Self{rid,epoch:NOW,reset:NOW+172800,role:native(10301,json!({"rid":rid,"srv_id":"ns_300","name":"Fixture","lev":160})),
        wallet:native(10302,json!({"lev":160,"gold":10000,"red_gold":100,"coin":10000,"energy":100,"energy_max":50000})),
        map:native(28603,json!({})),team:native(28612,json!({"formation_type":11,"hallows_id":77,"pos_info":[{"pos":1,"id":1,"flag":0},{"pos":2,"id":2,"flag":0}]})),
        heroes:vec![hero(1,1001,100,0,10000),hero(2,1002,100,0,9000)],order:native(28616,json!({"period":1,"cur_day":1,"end_time":NOW+172800})),buffs:vec![],claimed:BTreeMap::new(),
        bags:BTreeMap::from([(10500,vec![]),(10501,vec![]),(10502,vec![]),(10503,vec![])]),battle_awards:BTreeMap::from([(1,82400),(22,2400),(25,100)]),
        mutations:0,fights:0,replay:500,pending_fight:None,fight_at:None,turn:0,shop_selected:false,post_fault_used:false,full_game:false,sign_used:false};world.floor(1,710201);world}
    fn floor(&mut self,floor:u32,event:u32){self.map=native(28603,json!({"floor":floor,"map_id":1000+floor,"line":1,"index":1,"tile_list":[tile(1,1,0),tile(2,2,event)]}));self.map["tile_list"][0]["is_walk"]=json!(1);self.shop_selected=false;}
    fn ready_box(&mut self,floor:u32){self.floor(floor,0);self.map["is_can_reward"]=json!(1);}
    fn closed(&mut self){self.map=native(28603,json!({}));}
    fn target(&self,line:u32,index:u32)->usize{self.map["tile_list"].as_array().unwrap().iter().position(|row|row["line"]==line&&row["index"]==index).unwrap()}
    fn exchange(&mut self,request:&Value,event:u32){let line=request["line"].as_u64().unwrap() as u32;let index=request["index"].as_u64().unwrap() as u32;let at=self.target(line,index);self.map["tile_list"][at]["evt_id"]=json!(event);self.map["tile_list"][at]["is_walk"]=json!(1);self.map["line"]=json!(line);self.map["index"]=json!(index);if event==0{self.map["is_can_reward"]=json!(1);}}
    fn awards(&mut self,awards:&BTreeMap<u32,u64>,fault:Fault)->Vec<u8>{
        if fault==Fault::NoCredit{return Vec::new();}let labels: BTreeMap<u32,String>=serde_json::from_str(include_str!("../../../../data/asset-labels.json")).unwrap();let mut asset_rows=vec![];let mut item_rows=vec![];
        for(bid,amount)in awards{if let Some(label)=labels.get(bid){let value=self.wallet[label].as_u64().unwrap()+amount;self.wallet[label]=json!(value);asset_rows.push(json!({"label":bid,"val":value}));}
            else{let id=100000+bid;let bag=self.bags.get_mut(&10500).unwrap();let at=bag.iter().position(|row|row["id"]==id);let value=if let Some(at)=at{bag[at]["quantity"]=json!(bag[at]["quantity"].as_u64().unwrap()+amount);bag[at].clone()}else{let mut value=ordinary(id,*bid,u32::try_from(*amount).unwrap());value["pos"]=json!(bag.len()+1);bag.push(value.clone());value};let mut value=value;value["storage"]=json!(1);item_rows.push(value);}}
        let mut bytes=vec![];if fault==Fault::DebitRefund{bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":9999}]})));bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":10000}]})));}
        if !asset_rows.is_empty(){bytes.extend(frame(10305,json!({"assets":asset_rows})));}if !item_rows.is_empty(){bytes.extend(frame(10510,json!({"item_list":item_rows})));}bytes
    }
    fn fight_result(&mut self,fault:Fault)->Vec<u8>{let request=self.pending_fight.take().unwrap();let loss=matches!(fault,Fault::Loss|Fault::NoHealthLoss|Fault::HealLoss);self.fights+=1;self.replay+=1;
        let awards=if loss{BTreeMap::new()}else{self.battle_awards.clone()};
        if loss{if fault==Fault::HealLoss{self.heroes[0]["hp_per"]=json!(70);}else if fault!=Fault::NoHealthLoss{self.heroes[0]["hp_per"]=json!(0);self.heroes[1]["hp_per"]=json!(0);}}else{self.exchange(&request,3021);self.map["is_can_reward"]=json!(1);}
        for(bid,amount)in &awards{*self.claimed.entry(*bid).or_default()+=amount;}
        let mut bytes=Vec::new();
        if request["ext_list"].as_array().is_some_and(|rows|rows.iter().any(|v|v["type"]==10)){
            bytes.extend(frame(10302,self.wallet.clone()));
        }
        bytes.extend(frame(28608,json!({"result":if loss{2}else{1},"line":if fault==Fault::WrongResult{99}else{request["line"].as_u64().unwrap()},"index":request["index"],"replay_id":self.replay,"award_list":awards.iter().map(|(bid,num)|json!({"bid":bid,"num":num})).collect::<Vec<_>>()})));
        bytes.extend(self.awards(&awards,fault));bytes
    }
    fn initialization(&self,fault:Fault)->Vec<u8>{frame(20013,json!({"combat_type":if fault==Fault::WrongCombatType{11}else{40},"objects":self.team["pos_info"].as_array().unwrap().iter().map(|row|{let hero=self.heroes.iter().find(|hero|hero["partner_id"]==row["id"]&&hero["flag"]==row["flag"]).unwrap();json!({"object_id":if fault==Fault::WrongTeam{999}else{row["id"].as_u64().unwrap()},"object_bid":hero["bid"],"pos":row["pos"],"group":1,"owner_id":self.rid,"owner_srv_id":"ns_300","lev":hero["lev"],"star":hero["star"],"hp":hero["hp_per"],"hp_max":100})}).collect::<Vec<_>>()}))}
    fn offer(&self,request:&Value,fault:Fault)->Vec<u8>{let line=if fault==Fault::WrongOffer{99}else{request["line"].as_u64().unwrap()};let index=request["index"].as_u64().unwrap();let at=self.target(request["line"].as_u64().unwrap() as u32,index as u32);let event=self.map["tile_list"][at]["evt_id"].as_u64().unwrap();
        if event==3021{frame(28614,json!({"floor":self.map["floor"],"line":line,"index":index,"ext_list":[{"type":1,"val1":10101},{"type":1,"val1":10102}]}))}
        else if event==710205{frame(28622,json!({"line":line,"index":index,"planes_load_partner":[native(28622,json!({"planes_load_partner":[{"pos":2,"bid":1003,"power":5000,"lev":160,"star":10}]}))["planes_load_partner"][0].clone()]}))}
        else{assert_eq!(event,710206);frame(28621,json!({"line":line,"index":index,"is_select":u8::from(self.shop_selected),"item_list":[]}))}}
    fn mutate(&mut self,command:u16,request:&Value,fault:Fault)->Vec<u8>{self.mutations+=1;
        let accepted=fault!=Fault::Reject;let mut ack=if command==28600{frame(command,json!({"code":u8::from(accepted),"line":request["line"],"index":request["index"],"action":request["action"],"msg":"native"}))}else{frame(command,json!({"flag":u8::from(accepted),"msg":"native"}))};
        if fault==Fault::MissingAck{ack.clear();}if fault==Fault::DuplicateAck{ack.extend(ack.clone());}if !accepted{return ack;}
        match command{
            28601=>self.floor(1,710201),28611=>self.team=native(28612,request.clone()),
            28604=>self.floor(request["floor"].as_u64().unwrap() as u32,if self.full_game{710201}else{0}),
            28605=>{self.map["is_reward"]=json!(1);let awards=BTreeMap::from([(3,5)]);*self.claimed.entry(3).or_default()+=5;ack.extend(self.awards(&awards,fault));},
            28617=>{assert_eq!(request["id"],0);let awards=if self.order["rmb_status"]==1{BTreeMap::from([(10602,2),(10603,2),(3,1000)])}else{BTreeMap::from([(10602,2)])};if fault!=Fault::WrongOrder{self.order["list"]=json!([{"id":1,"award_status":1,"rmb_award_status":u8::from(self.order["rmb_status"]==1)}]);}ack.extend(self.awards(&awards,fault));},
            28600=>{let ext=request["ext_list"].as_array().unwrap();let first=ext.first().and_then(|row|row["type"].as_u64()).unwrap_or(0);let at=self.target(request["line"].as_u64().unwrap() as u32,request["index"].as_u64().unwrap() as u32);let event=self.map["tile_list"][at]["evt_id"].as_u64().unwrap();
                if request["action"]==0||first==6{if first==6{self.shop_selected=true;}if fault!=Fault::MissingOffer{let offered=self.offer(request,fault);ack.extend(&offered);if fault==Fault::DuplicateOffer{ack.extend(offered);}}}
                else if [710201,810201].contains(&event){self.pending_fight=Some(request.clone());self.fight_at=Some(Instant::now());let skip=ext.iter().any(|row|row["type"]==10);if fault!=Fault::MissingResult{if skip{ack.extend(self.fight_result(fault));}else if fault==Fault::Handshake{ack.extend(frame(10957,json!({})));}else{ack.extend(self.initialization(fault));}}}
                else if first==5{if fault!=Fault::NoBuff{self.buffs.push(json!({"buff_id":ext[0]["val1"]}));}self.exchange(request,0);}
                else if first==9{self.heroes.push(hero(51,if fault==Fault::WrongHire{9999}else{1003},100,1,5000));self.exchange(request,0);}
                else if first==8{self.exchange(request,0);}
                else if [710203,710204].contains(&event){if fault!=Fault::NoRecovery{if event==710203{for hero in &mut self.heroes{let hp=hero["hp_per"].as_u64().unwrap();if hp>0{hero["hp_per"]=json!((hp+30).min(100));}}}else{let at=self.heroes.iter().position(|hero|hero["hp_per"]==0).unwrap_or(0);self.heroes[at]["hp_per"]=json!(if self.heroes[at]["hp_per"]==0{70}else{100});}}self.exchange(request,0);}
                else{panic!("unowned original event {event} ext {ext:?}")}
            },_=>panic!("unowned mutation {command}"),
        }ack
    }
    fn query(&mut self,command:u16,started:Instant,fault:Fault)->Vec<u8>{let post=self.mutations>0;match command{
        1199=>frame(1199,json!({"time":self.epoch+started.elapsed().as_secs() as u32})),
        10300=>{let mut role=self.role.clone();if post&&fault==Fault::ForeignRole{role["rid"]=json!(999);}let mut bytes=frame(10301,role);bytes.extend(frame(10302,self.wallet.clone()));bytes},
        10500..=10503=>{let mut bytes=frame(command,json!({"volume":100,"item_list":self.bags[&command]}));if [10500,10501].contains(&command){bytes.extend(frame(if command==10500{10504}else{10505},json!({"item_list":[]})));}bytes},
        11025=>frame(11025,json!({"sort_type":0,"num":100,"buy_num":0,"partners":[]})),
        28602=>frame(28602,json!({"update_time":if post&&fault==Fault::ChangedCycle{self.reset+86400}else{self.reset},"look_id":1,"is_holiday":0,"list":[]})),
        28603=>{let mut map=self.map.clone();if post&&fault==Fault::ChangedMap{map["tile_list"][0]["evt_id"]=json!(710204);}let bytes=frame(command,map);if post&&fault==Fault::DuplicatePostState{let mut duplicate=bytes.clone();duplicate.extend(bytes);duplicate}else{bytes}},
        28612=>frame(command,self.team.clone()),28613=>frame(command,json!({"partners":self.heroes})),28616=>frame(command,self.order.clone()),28620=>frame(command,json!({"buffs":self.buffs})),
        28625=>frame(command,json!({"item_list":self.claimed.iter().map(|(bid,num)|json!({"base_id":bid,"num":num})).collect::<Vec<_>>() })),
        20030=>frame(command,json!({"is_in_combat":u8::from(fault==Fault::IdleCombat)})),_=>panic!("unowned original query {command}"),
    }}
}
#[derive(Default)]
struct Trace{commands:Vec<u16>,writes:Vec<(u16,Value)>,free_writes:Vec<u16>,controls:Vec<u16>,partial:bool,clocks:u32}
async fn serve(peer:&mut TcpStream,world:&mut World,fault:Fault,started:Instant,source:&Path,cancel:&CancellationToken)->Trace{
    serve_until(peer,world,fault,started,source,cancel,false).await
}
async fn serve_until(peer:&mut TcpStream,world:&mut World,fault:Fault,started:Instant,source:&Path,cancel:&CancellationToken,handoff_after_chest:bool)->Trace{let mut trace=Trace::default();loop{
    let mut header=[0u8;4];if tokio::time::timeout(Duration::from_secs(95),peer.read_exact(&mut header)).await.expect("original90s fight watchdog").is_err(){break;}
    let length=u32::from_be_bytes(header) as usize;assert!((2..16*1024*1024).contains(&length));let mut bytes=vec![0;length];let mut count=0;
    while count<length{match peer.read(&mut bytes[count..]).await{Ok(0)|Err(_)=>break,Ok(size)=>count+=size}}
    if count<2{break;}let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197{assert_eq!(count,length);continue;}trace.commands.push(command);
    if count<length{assert_eq!(fault,Fault::PartialWrite);assert!(matches!(command,28600|28601|28604|28605|28611|28617));trace.partial=true;break;}
    let value=decoded(&Request111{command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)});
    if command==1199{trace.clocks+=1;}
    let mutation=matches!(command,28600|28601|28604|28605|28611|28617);
    let reply=if command==14100{frame(14100,json!({"day":7+u32::from(world.sign_used),"status":u8::from(world.sign_used)}))}
        else if command==14101{assert!(!world.sign_used);world.sign_used=true;trace.free_writes.push(command);if fault==Fault::SignMissingAck{Vec::new()}else{frame(14101,json!({"code":1,"day":8,"status":1}))}}
        else if mutation{trace.writes.push((command,value.clone()));let applied=if fault==Fault::SecondUnknown{if trace.writes.len()==2{Fault::MissingAck}else{Fault::None}}else{fault};world.mutate(command,&value,applied)}
        else if [10958,20028,20001,20019,20005].contains(&command){trace.controls.push(command);match command{
            10958=>{assert_eq!(value,json!({"combat_msg":"[fight_type:40]"}));world.initialization(fault)},
            20028|20001=>{let ack=frame(command,json!({"code":u8::from(fault!=Fault::RejectPrepareAck),"msg":""}));
                if fault==Fault::MissingPrepareAck{world.fight_result(Fault::None)}
                else if fault==Fault::RejectPrepareAck{ack}
                else if matches!(fault,Fault::EarlyRound|Fault::EarlySkill){let mut bytes=frame(if fault==Fault::EarlyRound{20002}else{20004},json!({"combat_type":40,"action_count":1}));bytes.extend(ack);bytes}
                else{let mut bytes=ack.clone();if fault==Fault::DuplicatePrepareAck{bytes.extend(ack);}bytes.extend(frame(20002,json!({"combat_type":40,"action_count":1})));bytes}},
            20019=>{let mut bytes=frame(20004,json!({"combat_type":40,"action_count":world.turn}));if fault==Fault::MultipleSkills{bytes.extend(frame(20004,json!({"combat_type":40,"action_count":world.turn+1})));}bytes},
            20005=>{if fault==Fault::MultipleSkills&&world.turn==0{world.turn+=1;Vec::new()}else if fault==Fault::ResumeBattle&&world.turn==0{world.turn+=1;world.initialization(fault)}else if fault==Fault::LongBattle&&world.fight_at.unwrap().elapsed()<Duration::from_secs(11){tokio::time::sleep(Duration::from_secs(2)).await;world.turn+=1;frame(20002,json!({"combat_type":40,"action_count":world.turn}))}else{world.fight_result(fault)}},_=>unreachable!(),}}
        else{assert!(![10515,28610,28623,28626,23100,23101].contains(&command));if world.mutations>0&&command==28603{
            if fault==Fault::MissingPostState{continue;}if fault==Fault::LatePostState&&!world.post_fault_used{world.post_fault_used=true;tokio::time::sleep(Duration::from_millis(6100)).await;}
        }world.query(command,started,fault)};
    if mutation&&fault==Fault::SourceAfterAck{equal_replace(&source.join("task_params.json"));}
    if mutation&&fault==Fault::DayAfterAck{world.epoch+=86400;}
    if world.mutations>0&&command==28603&&fault==Fault::PartialPostState{peer.write_all(&reply[..reply.len()-1]).await.unwrap();let _=peer.shutdown().await;break;}
    if peer.write_all(&reply).await.is_err(){break;}
    if mutation&&fault==Fault::CancelAfterAck{cancel.cancel();}
    if mutation&&fault==Fault::DisconnectAfterAck{let _=peer.shutdown().await;break;}
    if handoff_after_chest&&world.map["is_reward"]==1&&trace.commands.ends_with(&[20030,28602,1199]){break;}
}trace}

pub(in crate::transport) async fn lobby_interstellar_peer(
    peer: &mut TcpStream, started: Instant, source: &Path, rid: u32, now: u32, wallet: Value,
) -> Value {
    let mut world = World::new(rid);
    world.epoch = now;
    world.reset = now + 172_800;
    assert_eq!(wallet["lev"], 120);
    world.role["lev"] = wallet["lev"].clone();
    world.wallet = wallet;
    world.battle_awards = BTreeMap::from([(1, 74_160), (22, 2_160), (25, 100)]);
    let trace = serve_until(peer, &mut world, Fault::None, started, source, &CancellationToken::new(), true).await;
    assert_eq!(world.fights, 1);
    assert!(trace.writes.iter().any(|(command, _)| *command == 28600));
    assert_eq!(trace.writes.last().map(|(command, _)| *command), Some(28605));
    assert!(trace.free_writes.is_empty());
    world.wallet
}

async fn fixture(value:Value,rid:u32,shared:Option<PathBuf>,epoch:u32)->Fixture{fixture_account(value,rid,shared,epoch,"recruit71").await}
async fn fixture_account(value:Value,rid:u32,shared:Option<PathBuf>,epoch:u32,account:&str)->Fixture{
    let root=tempfile::Builder::new().prefix("星际 源 % ").tempdir().unwrap();let source=shared.unwrap_or_else(||root.path().join("legacy"));if !source.exists(){fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"interstellar":value,"future":{"false":false,"zero":0,"null":null}})).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();}
    let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();
    Box::pin(saved_fixture(root,source,settings,rid,epoch,account)).await
}
async fn saved_fixture(root:tempfile::TempDir,source:PathBuf,settings:Store,rid:u32,epoch:u32,account:&str)->Fixture{
    let directory=root.path().join("accounts");fs::create_dir(&directory).unwrap();let accounts=directory.join("accounts.protected");let store=AccountStore::new(accounts.clone());
    let mut row=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);row.binding=Some(Binding{rid,server_id:"ns_300".into(),name:"Fixture".into()});let mut saved=store.add(None,row).unwrap();if account!="recruit71"{let mut row=NewAccount::temporary(account.into(),"synthetic-password".into(),Channel::Gjx);row.binding=Some(Binding{rid,server_id:"ns_300".into(),name:"Fixture".into()});saved=store.add(saved.revision.as_deref(),row).unwrap();}
    let id=saved.accounts.last().unwrap().id.clone();let guard=store.select_batch(saved.revision.as_deref(),&[id.clone()]).unwrap().guard_for(&id).unwrap().unwrap();let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,epoch).await;actor.heartbeat_interval=Duration::from_secs(600);let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role=crate::login::gateway::Role{rid,server_id:"ns_300".into(),name:"Fixture".into(),level:160};let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    let authority=if account=="recruit71"{authority}else{authority.festivalclaim_fixture_account(&root.path().join("leases"),account).await};
    Fixture{root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}
fn workspace(value:Value)->(tempfile::TempDir,PathBuf,Store){
    let root=tempfile::tempdir().unwrap();
    let settings=Store::new(root.path().join("settings.protected"));
    let saved=settings.create_local_workspace(None).unwrap();
    settings.save_task(saved.revision.as_deref(),"interstellar",value).unwrap();
    let source=settings.legacy_source().unwrap().unwrap();
    (root,source,settings)
}
struct Run{batch:Result<crate::tasks::Batch,String>,trace:Trace,root:tempfile::TempDir,source:PathBuf,accounts:PathBuf,settings:Store}
#[inline(never)]fn execute(f:Fixture,world:World,fault:Fault)->std::pin::Pin<Box<dyn std::future::Future<Output=Run>>>{Box::pin(run_keys_qualification(f,world,fault,false,vec!["interstellar".into()],true))}
#[inline(never)]fn execute_workspace(f:Fixture,world:World,fault:Fault)->std::pin::Pin<Box<dyn std::future::Future<Output=Run>>>{Box::pin(run_keys_qualification(f,world,fault,false,vec!["interstellar".into()],false))}
#[inline(never)]fn run_inner(f:Fixture,world:World,fault:Fault,prepared:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=Run>>>{Box::pin(run_keys_qualification(f,world,fault,prepared,vec!["interstellar".into()],true))}
#[inline(never)]fn run_keys(f:Fixture,world:World,fault:Fault,prepared:bool,keys:Vec<String>)->std::pin::Pin<Box<dyn std::future::Future<Output=Run>>>{Box::pin(run_keys_qualification(f,world,fault,prepared,keys,true))}
async fn run_keys_qualification(f:Fixture,mut world:World,fault:Fault,prepared:bool,keys:Vec<String>,closed_qualification:bool)->Run{
    let _entry=closed_qualification.then(crate::tasks::recruit_entry180_fixture::InterstellarEntry::enter);let _reset=crate::transport::interstellar_native::HookReset;
    if fault==Fault::PartialWrite{crate::transport::interstellar_native::partial_next();}
    let Fixture{root,source,accounts,settings,authority,actor,peer,native_started}=f;let(service,execution,http)=authority.arena315_into_service().await;if prepared{http.repeat_first_pending_for_fixture(1);}let mut peer=peer.unwrap();let cancel=CancellationToken::new();let rid=world.rid;
    let caller=async{assert!(service.run_tasks(vec!["interstellar".into()],7,rid,"ns_300".into(),execution.reward_admission().clone()).await.is_err());
        let operation=async{if prepared{service.run_prepared_tasks(keys,7,rid,"ns_300".into(),execution).await}else{service.run_admitted_tasks(keys,7,rid,"ns_300".into(),execution).await}};tokio::pin!(operation);
        let result=tokio::select!{biased;result=&mut operation=>result,_=cancel.cancelled()=>{service.cancel();operation.await}};service.disconnect().await;result};
    let(batch,(),trace)=tokio::join!(Box::pin(caller),Box::pin(actor.unwrap().run()),Box::pin(serve(&mut peer,&mut world,fault,native_started,&source,&cancel)));assert_eq!(http.completed().0,0);
    Run{batch,trace,root,source,accounts,settings}
}
pub(in crate::transport) fn rows(path:&Path)->Vec<(String,String)>{if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='interstellar_attempts_v1')",[],|row|row.get(0)).unwrap();if !exists{return vec![];}let mut statement=db.prepare("SELECT id,record_json FROM interstellar_attempts_v1 ORDER BY rowid").unwrap();let result=statement.query_map([],|row|Ok((row.get(0)?,row.get(1)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();result}
fn parsed(run:&Run)->Vec<Value>{rows(&run.source.join("diamond_spending.sqlite3")).iter().map(|(_,raw)|serde_json::from_str(raw).unwrap()).collect()}
fn result(run:&Run)->&crate::free_rewards::ResultSummary{&run.batch.as_ref().unwrap().results[0]}
fn no_mutation(run:&Run){assert!(run.trace.writes.is_empty());assert!(run.trace.controls.is_empty());assert!(parsed(run).is_empty());assert_eq!(result(run).done,0);}

#[tokio::test]
async fn interstellar_local_workspace_confirms_free_battle_and_reopens_source_receipts() {
    let saved=options();
    let (root,source,settings)=workspace(saved.clone());
    let f=Box::pin(saved_fixture(root,source,settings,7,NOW,"recruit71")).await;
    let settings_before=fs::read(f.root.path().join("settings.protected")).unwrap();
    let accounts_before=fs::read(&f.accounts).unwrap();
    let run=execute_workspace(f,World::new(7),Fault::None).await;
    assert_eq!(result(&run).kind,Kind::Completed,"{}",result(&run).detail);
    assert_eq!(result(&run).done,1);
    let records=parsed(&run);
    assert!(!records.is_empty());
    for row in records {
        assert_eq!(row["state"],"complete");
        let receipt=&row["before"]["source"]["sourceReceipt"];
        assert_eq!(receipt["schema"],1);
        assert!(receipt["raw_sources"].as_object().unwrap().values().all(Value::is_null));
        assert_eq!(crate::settings::interstellar::source_record::replay(receipt).unwrap(),saved);
    }
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let path=run.source.join("diamond_spending.sqlite3");
    assert!(!crate::economic::Journal::for_role(&path,&identity,7,"ns_300").unwrap().interstellar_pending().unwrap());
    assert!(ledger(&path).is_empty());
    assert!(!run.source.join("task_params.json").exists());
    assert_eq!(fs::read(run.root.path().join("settings.protected")).unwrap(),settings_before);
    assert_eq!(fs::read(&run.accounts).unwrap(),accounts_before);
}

#[tokio::test]
async fn interstellar_local_workspace_same_role_alias_cannot_retry_unknown_battle() {
    let (root,source,settings)=workspace(options());
    let f=Box::pin(saved_fixture(root,source,settings,7,NOW,"interstellar-alias")).await;
    let first=execute_workspace(f,World::new(7),Fault::MissingAck).await;
    assert_eq!(result(&first).kind,Kind::Pending,"{}",result(&first).detail);
    assert_eq!(first.trace.writes.len(),1);
    let path=first.source.join("diamond_spending.sqlite3");
    let original=rows(&path);
    assert_eq!(original.len(),1);
    assert!(first.settings.guildboss_replacement_guard().is_err());

    let mut world=World::new(7);
    world.epoch+=86400;
    world.reset+=86400;
    let retry=execute_workspace(Box::pin(reopen(first,7,NOW+86400,"recruit71")).await,world,Fault::None).await;
    assert_eq!(result(&retry).kind,Kind::Pending,"{}",result(&retry).detail);
    assert!(retry.trace.commands.is_empty());
    assert_eq!(rows(&path),original);
    assert!(!retry.source.join("task_params.json").exists());
}

async fn reopen(run:Run,rid:u32,epoch:u32,account:&str)->Fixture{
    let Run{root,source,accounts,settings,..}=run;let store=AccountStore::new(accounts.clone());let snapshot=store.snapshot().unwrap();
    let id=snapshot.accounts.iter().find(|row|row.account==account).map(|row|row.id.clone()).unwrap_or_else(||snapshot.accounts[0].id.clone());
    let guard=store.select_batch(snapshot.revision.as_deref(),&[id.clone()]).unwrap().guard_for(&id).unwrap().unwrap();let snapshot=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,snapshot.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,epoch).await;actor.heartbeat_interval=Duration::from_secs(600);let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role=crate::login::gateway::Role{rid,server_id:"ns_300".into(),name:"Fixture".into(),level:160};let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    let authority=if account=="recruit71"{authority}else{authority.festivalclaim_fixture_account(&root.path().join("leases"),account).await};Fixture{root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}

pub(crate) async fn activation_interstellar_then_sign(){
    assert!(crate::tasks::ENABLED.contains(&"interstellar"));let run=Box::pin(run_keys_qualification(fixture(options(),7,None,NOW).await,World::new(7),Fault::None,false,vec!["interstellar".into(),"sign".into()],false)).await;
    let batch=run.batch.as_ref().unwrap();assert!(batch.remaining.is_empty());assert!(batch.stop_reason.is_none());assert_eq!(batch.results.iter().map(|result|result.task).collect::<Vec<_>>(),vec!["interstellar","sign"]);assert!(batch.results.iter().all(|result|result.kind==Kind::Completed));assert_eq!(run.trace.free_writes,vec![14101]);assert_eq!(batch.results[0].done,1);assert!(parsed(&run).iter().all(|row|row["state"]=="complete"));
}
