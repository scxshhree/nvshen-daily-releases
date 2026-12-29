//! Actual saved Store/AccountGuard/Service/Actor/TCP/SQLite windows. No live game.
use super::*;
use crate::crossarena as domain;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]enum CrossFault{None,MissingAck,DuplicateAck,MissingResult,DuplicateResult,WrongCount,NoClaimState,NoLoot,DoubleTicket,RefundTicket,GoldDip,ExtraIncome,ForeignRole,Season,Closed,Source,Malformed,Partial,MissingResume,ForeignResume,DuplicateResume,SecondMissingAck,Day,Epoch,Cancel,Disconnect,Continue,BadContinue,BlockedOpponent,PartialOpponent,Reject,UnknownCode,BeforeSocket,AfterSql,StoredTickets,Supplement,BattleDay,BattleExpiry,BattleValid,PrefixBattleDay,PrefixBattleExpiry}
struct CrossWorld{had:u32,claimed:Vec<u32>,season:u32,tickets:u32,rewards:u32,cores:u32,used:bool,pending:bool,resume:bool,teams:u8,ready:u32,form:Value,paused:bool,continued:bool,round:u32,now:u32,rid:u32,season_seconds:u32,clock_offset:u32,lobby_wallet:Option<Value>,lobby_bag:Vec<Value>}
impl CrossWorld{
    fn new(had:u32)->Self{Self{had,claimed:vec![],season:10,tickets:30,rewards:0,cores:0,used:false,pending:false,resume:false,teams:0,ready:0,form:json!({"type":1,"formations":(1..=3).map(|n|json!({"order":n,"formation_type":1,"hallows_id":0,"is_hidden":0,"pos_info":[{"pos":1,"id":n}]})).collect::<Vec<_>>() }),paused:false,continued:false,round:1,now:NOW,rid:7,season_seconds:86400,clock_offset:0,lobby_wallet:None,lobby_bag:vec![]}}
    fn bag(&self)->Value{
        let mut rows = self.lobby_bag.clone();
        if let Some(ticket) = rows.iter().position(|row| row["base_id"] == domain::TICKET) {
            if self.tickets == 0 {
                rows.remove(ticket);
            } else {
                rows[ticket]["quantity"] = json!(self.tickets);
            }
        } else if self.tickets > 0 {
            assert!(self.lobby_wallet.is_none());
            rows.push(item(10500,1,domain::TICKET,self.tickets));
        }
        if self.cores>0{rows.push(item(10500,3,10403,self.cores));}
        json!({"volume":1000,"open_times":0,"item_list":rows})
    }
    fn wallet(&self) -> Value {
        let mut wallet = self.lobby_wallet.clone().unwrap_or_else(|| native(10302,json!({
            "lev":180,"gold":10000,"red_gold":100,"coin":20000,"energy":100,"energy_max":50000,
        })));
        wallet["cluster_coin"] = json!(self.rewards);
        wallet
    }
    fn target()->Value{let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["25601"].iter().find(|f|f.name=="f_list").unwrap().fields;let mut row=defaults(fields);row["idx"]=json!(1);row["rid"]=json!(8);row["srv_id"]=json!("ns_301");row["name"]=json!("Target");row["power"]=json!(1);row["score"]=json!(1000);row}
    fn initialization(&self,command:u16,fault:CrossFault)->Vec<u8>{let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv[&command.to_string()].iter().find(|f|f.name=="objects").unwrap().fields;
        let mut own=defaults(fields);own["owner_id"]=json!(self.rid);own["owner_srv_id"]=json!("ns_300");own["group"]=json!(1);own["object_id"]=json!(1);
        let mut other=defaults(fields);other["owner_id"]=json!(8);other["owner_srv_id"]=json!("ns_301");other["group"]=json!(2);other["object_id"]=json!(2);
        let mut value=json!({"combat_type":if fault==CrossFault::ForeignResume{3}else{28},"actor_role_name":"Fixture","target_role_name":"Target","objects":[own,other]});
        if command==20013{value["action_count"]=json!(0);}
        frame(command,value)}
    fn settle(&mut self,fault:CrossFault)->Vec<u8>{if fault!=CrossFault::WrongCount{self.had+=1;self.season+=1;}self.pending=false;self.resume=false;frame(25611,json!({"result":2,"score":1000,"tar_name":"Target"}))}
}
#[derive(Default)]struct CrossTrace{commands:Vec<u16>,writes:Vec<(u16,Value)>,controls:Vec<u16>,partial:Vec<u16>,r2:Vec<revision2::BattleInjection>}
async fn cross_peer(peer:&mut TcpStream,world:&mut CrossWorld,fault:CrossFault,started:Instant,source:&Path,signal:&tokio::sync::Notify)->CrossTrace{
    let mut wallet_reads_after_chest = 0;
    let mut trace=CrossTrace::default();loop{let mut header=[0;4];if tokio::time::timeout(Duration::from_secs(930),peer.read_exact(&mut header)).await.expect("crossarena original3x300+20 watchdog").is_err(){break;}let length=u32::from_be_bytes(header)as usize;assert!((2..16*1024*1024).contains(&length));let mut bytes=vec![0;length];let mut count=0;while count<length{match peer.read(&mut bytes[count..]).await{Ok(0)|Err(_)=>break,Ok(n)=>count+=n}}
        if count<2{break;}let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197{assert_eq!(count,length);continue;}trace.commands.push(command);if count<length{trace.partial.push(command);break;}
        let values=decoded(&Request111{command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)});
        if matches!(command,25606|25608){trace.writes.push((command,values.clone()));if fault==CrossFault::MissingAck||fault==CrossFault::SecondMissingAck&&command==25606&&world.had==1{continue;}
            if matches!(fault,CrossFault::Reject|CrossFault::UnknownCode){peer.write_all(&frame(command,json!({"code":if fault==CrossFault::Reject{0}else{2},"msg":"not accepted"}))).await.unwrap();continue;}
            if command==25606{assert_eq!(values,json!({"rid":8,"srv_id":"ns_301","is_auto":u8::from(world.season>=10)}));world.pending=true;world.used=true;world.teams=0;world.ready=0;
                let debit=if fault==CrossFault::DoubleTicket{6}else{3};world.tickets-=debit;
            }else{let tier=values["num"].as_u64().unwrap()as u32;if fault!=CrossFault::NoClaimState{world.claimed.push(tier);}if fault!=CrossFault::NoLoot{world.rewards+=if tier==1{100}else{200};if tier==5{world.cores+=1;}}}
            if fault==CrossFault::Disconnect{peer.shutdown().await.unwrap();break;}
            let mut reply=frame(command,json!({"code":1,"msg":"accepted"}));if fault==CrossFault::DuplicateAck{reply.extend(reply.clone());}
            if command==25606{
                if fault==CrossFault::RefundTicket{reply.extend(frame(10500,world.bag()));world.tickets+=3;reply.extend(frame(10500,world.bag()));}
                if fault==CrossFault::GoldDip{reply.extend(frame(10305,json!({"assets":[{"label":3,"val":9999}]})));reply.extend(frame(10305,json!({"assets":[{"label":3,"val":10000}]})));}
                if fault==CrossFault::ExtraIncome{reply.extend(frame(10305,json!({"assets":[{"label":3,"val":10001}]})));reply.extend(frame(10305,json!({"assets":[{"label":3,"val":10000}]})));}
                if fault==CrossFault::Source{equal_replace(&source.join("task_params.json"));}
                if fault==CrossFault::Epoch{reply.extend(frame(16607,json!({"type":0})));}
                if !matches!(fault,CrossFault::MissingResult|CrossFault::Cancel){reply.extend(world.initialization(20027,fault));}
            }
            if fault==CrossFault::Malformed{reply.pop();}if peer.write_all(&reply).await.is_err(){break;}if fault==CrossFault::Cancel{signal.notify_one();}continue;
        }
        if matches!(command,20001|20028|20019|20005|20022|10958){trace.controls.push(command);
            let mut reply=vec![];match command{20001|20028=>{world.ready+=1;world.round=if command==20028&&world.continued{2}else{1};if let Some(bytes)=revision2::ready_reply(world,fault,started,source,&mut trace,command){reply.extend(bytes);}else{reply.extend(frame(command,json!({"code":1,"msg":"ready"})));reply.extend(frame(20002,json!({"combat_type":28,"action_count":world.round})));}},20022=>reply.extend(frame(20022,json!({"code":1,"msg":"speed"}))),20019=>reply.extend(frame(20004,json!({"combat_type":28,"action_count":world.round}))),20005=>{
                if matches!(fault,CrossFault::Continue|CrossFault::BadContinue)&&world.teams==0&&!world.continued{world.paused=true;continue;}
                world.teams+=1;reply.extend(frame(20006,json!({"combat_type":28,"result":2,"target_role_name":"Target"})));if world.teams<3{reply.extend(world.initialization(20027,fault));}else{let final_result=world.settle(fault);reply.extend(final_result.clone());if fault==CrossFault::DuplicateResult{reply.extend(final_result);}}},_=>{}}
            if !reply.is_empty()&&peer.write_all(&reply).await.is_err(){break;}continue;
        }
        let reply=match command{
            1199=>frame(1199,json!({"time":world.now+started.elapsed().as_secs()as u32+world.clock_offset+if world.used&&fault==CrossFault::Day{86400}else{0}})),
            10300=>{let wallet=world.wallet();let mut reply=frame(10301,json!({"rid":if world.used&&fault==CrossFault::ForeignRole{99}else{world.rid},"srv_id":"ns_300","name":"Fixture","lev":wallet["lev"]}));reply.extend(frame(10302,wallet));reply},
            10500=>if fault==CrossFault::Supplement{let mut bytes=frame(10500,json!({"volume":1000,"open_times":0,"item_list":[]}));bytes.extend(frame(10504,json!({"item_list":world.bag()["item_list"]})));bytes}else{frame(10500,world.bag())},
            10501 if fault==CrossFault::StoredTickets=>frame(10501,json!({"volume":1000,"open_times":0,"item_list":[item(10501,9,10103,99)]})),
            10501..=10503=>frame(command,json!({"volume":1000,"open_times":0,"item_list":[]})),
            25610=>frame(25610,json!({"code":if fault==CrossFault::Closed{0}else{1}})),
            25600=>frame(25600,json!({"rank":0,"max_rank":0,"score":1000,"start_time":world.now-86400,"end_time":world.now+world.season_seconds+if world.used&&fault==CrossFault::Season{86400}else{0},"can_combat_num":0,"buy_combat_num":0,"ref_time":0,"is_auto":0,"season_combat_num":world.season})),
            25607=>frame(25607,json!({"had_combat_num":world.had,"num_list":world.claimed.iter().map(|n|json!({"num":n})).collect::<Vec<_>>()})),
            25605=>frame(25605,world.form.clone()),25601=>{let mut target=CrossWorld::target();if fault==CrossFault::BlockedOpponent{target["name"]=json!("demo_user");}frame(25601,json!({"type":u8::from(fault==CrossFault::PartialOpponent),"f_list":[target]}))},
            20060=>{let mut bytes=frame(20060,json!({"combat_type":28,"type":u8::from(world.resume||world.paused)}));
                if world.paused{let codec=Codec::bundled().unwrap();let command=20013;let fields=&codec.schema.recv[&command.to_string()].iter().find(|f|f.name=="objects").unwrap().fields;let mut own=defaults(fields);own["owner_id"]=json!(world.rid);own["owner_srv_id"]=json!("ns_300");
                    let mut other=defaults(fields);other["owner_id"]=json!(8);other["owner_srv_id"]=json!("ns_301");
                    bytes.extend(frame(20013,json!({"combat_type":28,"actor_role_name":"Fixture","target_role_name":if fault==CrossFault::BadContinue{"foreign"}else{"Target"},"action_count":1,"objects":[own,other]})));world.paused=false;world.continued=true;
                }else if world.resume&&fault!=CrossFault::MissingResume{let init=world.initialization(20013,fault);bytes.extend(init.clone());if fault==CrossFault::DuplicateResume{bytes.extend(init);}}bytes},
            _=>panic!("unexpected crossarena command {command}"),
        };if peer.write_all(&reply).await.is_err(){break;}
        if world.lobby_wallet.is_some() && world.claimed.last() == Some(&5) && command == 10300 {
            wallet_reads_after_chest += 1;
            // One snapshot settles the chest; the next confirms the batch goal is met.
            if wallet_reads_after_chest == 2 {break;}
        }
    }trace
}

pub(in crate::transport) fn lobby_crossarena_options() -> Value {
    json!({"times":5,"dry_run":false})
}

pub(in crate::transport) async fn lobby_crossarena_peer(
    peer: &mut TcpStream, started: Instant, source: &Path, rid: u32, now: u32,
    wallet: Value, bag: Vec<Value>,
) -> (Value, Vec<Value>) {
    let mut world = CrossWorld::new(4);
    world.rid = rid;
    world.now = now;
    world.claimed = vec![1, 3];
    assert!(!bag.iter().any(|row| row["id"] == 3 || row["base_id"] == 10403));
    let ticket = bag.iter().find(|row| row["base_id"] == domain::TICKET).unwrap();
    world.tickets = u32::try_from(ticket["quantity"].as_u64().unwrap()).unwrap();
    assert_eq!((ticket["id"].as_u64().unwrap(), world.tickets), (42, 3));
    world.lobby_bag = bag;
    let original_coin = u32::try_from(wallet["cluster_coin"].as_u64().unwrap()).unwrap();
    world.rewards = original_coin;
    world.lobby_wallet = Some(wallet.clone());
    let signal = tokio::sync::Notify::new();
    let trace = cross_peer(peer, &mut world, CrossFault::None, started, source, &signal).await;
    assert_eq!(trace.writes, [
        (25606, json!({"rid":8,"srv_id":"ns_301","is_auto":1})),
        (25608, json!({"num":5})),
    ]);
    assert_eq!((world.had, world.tickets, world.cores), (5, 0, 1));
    let mut expected = wallet;
    expected["cluster_coin"] = json!(original_coin + 200);
    assert_eq!(world.wallet(), expected);
    let bag = world.bag()["item_list"].as_array().unwrap().clone();
    let mut expected_bag = world.lobby_bag;
    expected_bag.retain(|row| row["base_id"] != domain::TICKET);
    expected_bag.push(item(10500, 3, 10403, 1));
    assert_eq!(bag, expected_bag);
    (expected, bag)
}

pub(in crate::transport) fn assert_lobby_crossarena_receipts(journal: &Path) {
    let rows = cross_rows(journal);
    assert_eq!(states(&rows), ["complete", "complete"]);
    let facts = rows.iter().map(|(_, raw)| serde_json::from_str::<Value>(raw).unwrap()).collect::<Vec<_>>();
    assert_eq!(facts[0]["known"]["facts"]["delivery"]["ticketDebit"], 3);
    assert_eq!(facts[1]["known"]["facts"]["delivery"]["grossCredits"], json!({"30":200,"10403":1}));
}
#[tokio::test]async fn crossarena_actual_twenty_second_skill_idle_recovers_only_same_round_with_no_new_challenge(){for fault in [CrossFault::Continue,CrossFault::BadContinue]{let mut world=CrossWorld::new(4);world.claimed=vec![1,3];let run=cross_run(world,fault,None,false).await;assert_eq!(run.trace.writes.iter().filter(|(c,_)|*c==25606).count(),1);
    assert!(run.trace.commands.iter().filter(|c|**c==20060).count()>=2);if fault==CrossFault::Continue{assert_eq!(run.result.as_ref().unwrap().kind,Kind::Completed,"{}",run.result.as_ref().unwrap().detail);assert_eq!(run.trace.controls.iter().filter(|c|**c==20028).count(),1);assert!(states(&cross_rows(&run.path)).iter().all(|s|s=="complete"));}else{assert_eq!(run.result.as_ref().unwrap().kind,Kind::Pending);assert!(!run.trace.controls.contains(&20028));}
}}
struct CrossRun{result:Result<crate::free_rewards::ResultSummary,String>,trace:CrossTrace,root:tempfile::TempDir,source:PathBuf,path:PathBuf,battle_clocks:Vec<(u64,u16,Value)>}
#[inline(never)]fn cross_run(world:CrossWorld,fault:CrossFault,shared:Option<(PathBuf,PathBuf)>,dry:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=CrossRun>>>{Box::pin(cross_run_in(world,fault,shared,dry,false))}
async fn cross_run_in(mut world:CrossWorld,fault:CrossFault,shared:Option<(PathBuf,PathBuf)>,dry:bool,public:bool)->CrossRun{
    let account=if shared.is_some(){"crossarena-same-role-alias"}else{"recruit71"};
    let f=fixture_as(json!({"arena":options235(0),"crossarena":{"times":5,"dry_run":dry,"opaque":{"false":false,"zero":0,"null":null}}}),world.rid,world.now,shared,account).await;
    revision2::prepare_cross_fixture(&f);
    let source_original=fs::read(f.source.join("task_params.json")).unwrap();let protected_original=fs::read(f.root.path().join("settings.protected")).unwrap();
    assert_eq!(f.settings.snapshot().unwrap().params["crossarena"],json!({"times":5,"dry_run":dry,"opaque":{"false":false,"zero":0,"null":null}}));
    let Fixture{root,source,accounts:_,settings:_,authority,actor,peer,native_started}=f;let(service,execution,http)=authority.arena315_into_service().await;let mut peer=peer.unwrap();let path=source.join("diamond_spending.sqlite3");
    let _reset=crate::transport::crossarena_native::HookReset;let reached=Arc::new(AtomicBool::new(false));
    if matches!(fault,CrossFault::BeforeSocket|CrossFault::AfterSql){let path=source.join("task_params.json");let flag=reached.clone();crate::transport::crossarena_native::set_hook(if fault==CrossFault::BeforeSocket{"socket-before-lock"}else{"socket-after-lock"},Box::new(move|_|{flag.store(true,Ordering::SeqCst);equal_replace(&path);}));}
    if fault==CrossFault::Partial{crate::transport::crossarena_native::partial_next(25606);}
    let rid=world.rid;let queued=async{let result=if public{service.run_admitted_tasks(vec!["crossarena".into()],7,rid,"ns_300".into(),execution).await.map(|mut b|{assert_eq!(b.results.len(),1);b.results.remove(0)})}else{service.crossarena_original_service_fixture(execution).await};service.disconnect().await;result};
    let signal=tokio::sync::Notify::new();let cancellation=async{if fault==CrossFault::Cancel{tokio::time::timeout(Duration::from_secs(30),signal.notified()).await.expect("actual challenge wire must reach cancellation fixture");service.cancel();}};
    let(result,(),trace,())=tokio::join!(Box::pin(queued),Box::pin(actor.unwrap().run()),Box::pin(cross_peer(&mut peer,&mut world,fault,native_started,&source,&signal)),cancellation);assert_eq!(http.completed().0,0);assert_eq!(reached.load(Ordering::SeqCst),matches!(fault,CrossFault::BeforeSocket|CrossFault::AfterSql));assert_eq!(fs::read(source.join("task_params.json")).unwrap(),source_original);assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),protected_original);CrossRun{result,trace,root,source,path,battle_clocks:crate::transport::crossarena_native::take_battle_clocks()}
}
#[tokio::test]async fn crossarena_original_cancel_or_disconnect_after_wire_never_replays_unknown(){for fault in [CrossFault::Cancel,CrossFault::Disconnect]{let mut world=CrossWorld::new(4);world.claimed=vec![1,3];let run=cross_run(world,fault,None,false).await;let raw=cross_rows(&run.path);assert_eq!(raw.len(),1);assert!(states(&raw).iter().all(|s|s!="complete"&&s!="not_sent"));assert_eq!(run.trace.writes.len(),1);
    let again=cross_run(CrossWorld::new(4),CrossFault::None,Some((run.source.clone(),run.root.path().join("free-rewards-v1.sqlite3"))),false).await;assert!(again.trace.writes.is_empty());assert_eq!(cross_rows(&run.path),raw);
}}
pub(crate) async fn public_activation_fixture(){
    assert_eq!(crate::tasks::ENABLED.len(),97);assert_eq!(crate::tasks::ENABLED.get(46),Some(&"crossarena"));assert_eq!(crate::tasks::ENABLED.get(47),Some(&"interstellar"));
    let mut world=CrossWorld::new(3);world.claimed=vec![1,3];let run=cross_run_in(world,CrossFault::None,None,false,true).await;
    let result=run.result.unwrap();assert_eq!(result.task,"crossarena");assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,3);assert_eq!(run.trace.writes.iter().filter(|(c,_)|*c==25606).count(),2);assert_eq!(states(&cross_rows(&run.path)),vec!["complete","complete","complete"]);
}
fn cross_rows(path:&Path)->Vec<(String,String)>{if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='crossarena_attempts_v1')",[],|r|r.get(0)).unwrap();if !exists{return vec![];}let mut q=db.prepare("SELECT id,record_json FROM crossarena_attempts_v1 ORDER BY rowid").unwrap();let out=q.query_map([],|r|Ok((r.get(0)?,r.get(1)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();out}
fn states(rows:&[(String,String)])->Vec<String>{rows.iter().map(|(_,raw)|serde_json::from_str::<Value>(raw).unwrap()["state"].as_str().unwrap().into()).collect()}

async fn run_local_crossarena(root: &Path, account: &str, mut world: CrossWorld, fault: CrossFault) -> (crate::free_rewards::ResultSummary, CrossTrace) {
    let (authority, actor, mut peer, started) = bind_arena_workspace(root, account, world.now).await;
    let (service, execution, http) = authority.arena315_into_service().await;
    let source = root.join("legacy");
    let signal = tokio::sync::Notify::new();
    let queued = async {
        let result = service.run_admitted_tasks(vec!["crossarena".into()], 7, 7, "ns_300".into(), execution).await;
        service.disconnect().await;
        let mut result = result.unwrap();
        assert_eq!(result.results.len(), 1);
        result.results.remove(0)
    };
    let (summary, (), trace) = tokio::join!(Box::pin(queued), Box::pin(actor.run()),
        Box::pin(cross_peer(&mut peer, &mut world, fault, started, &source, &signal)));
    assert_eq!(http.completed().0, 0);
    (summary, trace)
}

#[tokio::test]
async fn crossarena_local_workspace_uses_three_existing_tickets_and_confirms_final_chest() {
    let root = create_arena_workspace("crossarena", json!({"times":5}));
    let settings = root.path().join("settings-v1.protected");
    let saved = fs::read(&settings).unwrap();
    let source = root.path().join("legacy");
    let mut world = CrossWorld::new(4);
    world.claimed = vec![1, 3];
    world.tickets = 3;
    let (summary, trace) = run_local_crossarena(root.path(), LOCAL_ARENA_ACCOUNTS[0], world, CrossFault::None).await;
    assert_eq!(summary.kind, Kind::Completed, "{}", summary.detail);
    assert_eq!(summary.done, 2);
    assert_eq!(trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(), vec![25606, 25608]);
    assert_eq!(trace.writes[1].1, json!({"num":5}));
    assert_eq!(states(&cross_rows(&source.join("diamond_spending.sqlite3"))), vec!["complete", "complete"]);
    assert!(!source.join("task_params.json").exists());
    assert_eq!(fs::read(settings).unwrap(), saved);
}

#[tokio::test]
async fn crossarena_local_workspace_does_not_replay_challenge_or_chest_after_account_alias() {
    let root = create_arena_workspace("crossarena", json!({"times":5}));
    let path = root.path().join("legacy").join("diamond_spending.sqlite3");
    let mut world = CrossWorld::new(4);
    world.claimed = vec![1, 3];
    let (summary, trace) = run_local_crossarena(root.path(), LOCAL_ARENA_ACCOUNTS[0], world, CrossFault::Disconnect).await;
    assert_eq!(summary.kind, Kind::Pending, "{}", summary.detail);
    assert_eq!(trace.writes.len(), 1);
    let rows = cross_rows(&path);
    assert_eq!(states(&rows), vec!["wire_entered"]);
    let mut world = CrossWorld::new(4);
    world.claimed = vec![1, 3];
    world.now = NOW + 86400;
    let (summary, trace) = run_local_crossarena(root.path(), LOCAL_ARENA_ACCOUNTS[1], world, CrossFault::None).await;
    assert_eq!(summary.kind, Kind::Pending, "{}", summary.detail);
    assert!(trace.writes.is_empty());
    assert_eq!(cross_rows(&path), rows);
}

#[tokio::test]
async fn crossarena_local_workspace_rejects_another_saved_own_role_as_opponent() {
    let root = create_arena_workspace("crossarena", json!({"times":5}));
    let accounts = AccountStore::new(root.path().join("accounts-v1.json"));
    let revision = accounts.snapshot().unwrap().revision;
    let mut row = NewAccount::temporary("other-local-account".into(), "synthetic-password".into(), Channel::Gjx);
    row.binding = Some(Binding { rid: 8, server_id: "ns_301".into(), name: "Different Saved Name".into() });
    accounts.add(revision.as_deref(), row).unwrap();
    let mut world=CrossWorld::new(4);
    world.claimed = vec![1, 3];
    let (summary, trace) = run_local_crossarena(root.path(), LOCAL_ARENA_ACCOUNTS[0], world, CrossFault::None).await;
    assert_eq!(summary.kind, Kind::Failed, "{}", summary.detail);
    assert!(trace.writes.is_empty());
    assert!(!root.path().join("legacy").join("diamond_spending.sqlite3").exists());
}

#[tokio::test]async fn crossarena_original_five_losses_saved_three_teams_three_ticket_debits_and_ordered_chests(){
    let run=cross_run(CrossWorld::new(0),CrossFault::None,None,false).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,8);
    assert_eq!(run.trace.writes.iter().filter(|(c,_)|*c==25606).count(),5);assert_eq!(run.trace.writes.iter().filter(|(c,_)|*c==25608).map(|(_,v)|v["num"].as_u64().unwrap()).collect::<Vec<_>>(),vec![1,3,5]);
    assert_eq!(run.trace.controls.iter().filter(|c|**c==20001).count(),15);assert_eq!(run.trace.controls.iter().filter(|c|**c==20005).count(),15);assert!(states(&cross_rows(&run.path)).iter().all(|s|s=="complete"));
    assert!(!run.trace.commands.iter().any(|c|[25604,25609,25613,13401,20008,20062,20036].contains(c)));
}
#[tokio::test]async fn crossarena_cumulative_three_only_two_new_matches_and_chest_five(){let mut world=CrossWorld::new(3);world.claimed=vec![1,3];let run=cross_run(world,CrossFault::None,None,false).await;assert_eq!(run.result.unwrap().kind,Kind::Completed);assert_eq!(run.trace.writes.iter().filter(|(c,_)|*c==25606).count(),2);assert_eq!(run.trace.writes.iter().filter(|(c,_)|*c==25608).count(),1);}
#[tokio::test]async fn crossarena_already_five_chests_no_challenge_and_preview_closed_zero_mutations(){for case in ["chests","preview","closed"]{let mut world=CrossWorld::new(5);if case!="chests"{world.claimed=vec![1,3,5];}let run=cross_run(world,if case=="closed"{CrossFault::Closed}else{CrossFault::None},None,case=="preview").await;assert!(run.result.is_ok());assert!(!run.trace.commands.contains(&25606));assert_eq!(run.trace.writes.len(),if case=="chests"{3}else{0});}}
#[tokio::test]async fn crossarena_fresh_current_resume_only_one_original_battle_and_no_challenge(){let mut world=CrossWorld::new(4);world.claimed=vec![1,3];world.resume=true;world.pending=true;world.tickets=0;world.form["formations"]=json!([]);let run=cross_run(world,CrossFault::None,None,false).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,2);assert!(!run.trace.commands.contains(&25606));assert!(!run.trace.commands.contains(&25605));assert!(!run.trace.commands.contains(&25601));assert!(run.trace.controls.contains(&20028));assert_eq!(run.trace.writes,vec![(25608,json!({"num":5}))]);}
#[tokio::test]async fn crossarena_missing_foreign_duplicate_resume_never_replaced_by_new_challenge(){for fault in [CrossFault::MissingResume,CrossFault::ForeignResume,CrossFault::DuplicateResume]{let mut world=CrossWorld::new(4);world.claimed=vec![1,3];world.resume=true;let run=cross_run(world,fault,None,false).await;assert!(!run.trace.commands.contains(&25606));assert!(!run.trace.commands.contains(&25608));assert!(run.result.as_ref().is_err()||run.result.as_ref().unwrap().kind!=Kind::Completed);}}
#[tokio::test]async fn crossarena_unknown_accepted_partial_state_and_resource_faults_keep_exact_raw_on_reopen(){
    for fault in [CrossFault::MissingAck,CrossFault::DuplicateAck,CrossFault::MissingResult,CrossFault::DuplicateResult,CrossFault::WrongCount,CrossFault::DoubleTicket,CrossFault::RefundTicket,CrossFault::GoldDip,CrossFault::ExtraIncome,CrossFault::ForeignRole,CrossFault::Season,CrossFault::Source,CrossFault::Malformed,CrossFault::Day,CrossFault::Epoch]{
        let mut world=CrossWorld::new(4);world.claimed=vec![1,3];let run=cross_run(world,fault,None,false).await;let before=cross_rows(&run.path);assert_eq!(run.trace.writes.iter().filter(|(c,_)|*c==25606).count(),1,"{fault:?}");assert_eq!(before.len(),1);assert!(states(&before).iter().all(|s|s!="complete"));
        for now in [NOW,NOW+86400]{let mut reopened=CrossWorld::new(4);reopened.now=now;let again=cross_run(reopened,CrossFault::None,Some((run.source.clone(),run.root.path().join("free-rewards-v1.sqlite3"))),false).await;assert!(again.trace.writes.is_empty());assert_eq!(cross_rows(&run.path),before);}
    }
}
#[tokio::test]async fn crossarena_actual_partial_socket_is_unknown_and_confirmed_prefix_survives_later_unknown(){
    let mut world=CrossWorld::new(4);world.claimed=vec![1,3];let partial=cross_run(world,CrossFault::Partial,None,false).await;
    assert_eq!(partial.trace.partial,vec![25606]);assert_eq!(states(&cross_rows(&partial.path)),vec!["wire_entered"]);
    let prefix=cross_run(CrossWorld::new(0),CrossFault::SecondMissingAck,None,false).await;let rows=cross_rows(&prefix.path);assert_eq!(states(&rows),vec!["complete","complete","wire_entered"]);assert_eq!(prefix.result.as_ref().unwrap().done,2);
    let again=cross_run(CrossWorld::new(1),CrossFault::None,Some((prefix.source.clone(),prefix.root.path().join("free-rewards-v1.sqlite3"))),false).await;assert!(again.trace.writes.is_empty());assert_eq!(cross_rows(&prefix.path),rows);
}
#[tokio::test]async fn crossarena_insufficient_existing_tickets_and_season_nine_preserve_saved_choices(){
    for count in [0,1,2]{let mut world=CrossWorld::new(4);world.claimed=vec![1,3];world.tickets=count;let run=cross_run(world,CrossFault::None,None,false).await;assert!(!run.trace.commands.contains(&25606));assert!(cross_rows(&run.path).is_empty());}
    let mut world=CrossWorld::new(3);world.claimed=vec![1,3];world.season=9;let run=cross_run(world,CrossFault::None,None,false).await;assert_eq!(run.trace.writes.iter().filter(|(c,_)|*c==25606).map(|(_,v)|v["is_auto"].as_u64().unwrap()).collect::<Vec<_>>(),vec![0,1]);assert_eq!(run.result.unwrap().kind,Kind::Completed);
    for fault in [CrossFault::BlockedOpponent,CrossFault::PartialOpponent]{let run=cross_run(CrossWorld::new(0),fault,None,false).await;assert!(run.trace.writes.is_empty());assert!(!run.trace.commands.contains(&25609));assert!(cross_rows(&run.path).is_empty());}
    let mut stored=CrossWorld::new(4);stored.claimed=vec![1,3];stored.tickets=0;let run=cross_run(stored,CrossFault::StoredTickets,None,false).await;assert!(run.trace.writes.is_empty());assert!(cross_rows(&run.path).is_empty());
    let mut supplement=CrossWorld::new(4);supplement.claimed=vec![1,3];supplement.tickets=3;let run=cross_run(supplement,CrossFault::Supplement,None,false).await;assert_eq!(run.result.as_ref().unwrap().kind,Kind::Completed,"{}",run.result.as_ref().unwrap().detail);assert_eq!(run.trace.writes.len(),2);assert!(!run.trace.commands.contains(&10504));
}
#[tokio::test]async fn crossarena_existing_unknown_blocks_old_producers_aliases_without_blocking_other_role(){
    let mut world=CrossWorld::new(4);world.claimed=vec![1,3];let run=cross_run(world,CrossFault::MissingAck,None,false).await;
    crate::economic::assert_combination_pending_original(&run.path,7,"ns_300",true);
    crate::economic::assert_combination_pending_original(&run.path,9,"ns_300",false);
    let raw=cross_rows(&run.path);let db=Connection::open_with_flags(&run.path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(crate::economic::crossarena::check_replacement_clear(&db),Err(crate::economic::Error::Pending));drop(db);assert_eq!(cross_rows(&run.path),raw);
    let mut other=CrossWorld::new(4);other.rid=9;other.claimed=vec![1,3];let completed=cross_run(other,CrossFault::None,Some((run.source.clone(),run.root.path().join("free-rewards-v1.sqlite3"))),false).await;
    assert_eq!(completed.result.as_ref().unwrap().kind,Kind::Completed,"{}",completed.result.as_ref().unwrap().detail);assert_eq!(cross_rows(&run.path)[0],raw[0]);assert_eq!(completed.trace.writes.len(),2);
}
#[tokio::test]async fn crossarena_chest_ack_missing_state_or_resource_does_not_confirm_or_retry(){for fault in [CrossFault::NoClaimState,CrossFault::NoLoot,CrossFault::Reject,CrossFault::UnknownCode]{let run=cross_run(CrossWorld::new(5),fault,None,false).await;assert_eq!(run.trace.writes,vec![(25608,json!({"num":1}))]);assert_eq!(states(&cross_rows(&run.path)),vec![if fault==CrossFault::Reject{"rejected"}else{"ack"}]);assert_eq!(run.result.unwrap().kind,if fault==CrossFault::Reject{Kind::Failed}else{Kind::Pending});}}
#[tokio::test]async fn crossarena_invalid_goal_two_team_formation_and_saved_unknown_projection_stay_original(){
    for value in [json!({"times":0}),json!({"times":6}),json!({"times":true}),json!({"dry_run":"false"})]{assert!(domain::Options::parse(Some(&value)).is_err());}
    let raw=json!({"times":5,"dry_run":false,"unknown":{"false":false,"zero":0,"null":null}});assert_eq!(domain::Options::parse(Some(&raw)).unwrap().saved(),&raw);
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();let imported_bytes=serde_json::to_vec(&json!({"crossarena":raw})).unwrap();fs::write(source.join("task_params.json"),&imported_bytes).unwrap();let store=Store::new(root.path().join("settings.protected"));let first=store.import_folder(None,&source).unwrap();assert_eq!(first.params["crossarena"],raw);
    let changed=store.save_task(first.revision.as_deref(),"crossarena",json!({"dry_run":true})).unwrap();let mut expected=raw.clone();expected["dry_run"]=json!(true);assert_eq!(changed.params["crossarena"],expected);assert_eq!(fs::read(source.join("task_params.json")).unwrap(),imported_bytes);assert!(store.save_task(changed.revision.as_deref(),"crossarena",json!({"unknown":0})).is_err());assert!(store.save_task(changed.revision.as_deref(),"crossarena",json!({"times":0})).is_err());
    let mut world=CrossWorld::new(0);world.form["formations"]=json!([world.form["formations"][0]]);let run=cross_run(world,CrossFault::None,None,false).await;assert!(!run.trace.commands.contains(&25606));assert!(!run.trace.commands.contains(&25604));
    for fault in [CrossFault::BeforeSocket,CrossFault::AfterSql]{let run=cross_run(CrossWorld::new(0),fault,None,false).await;assert!(run.trace.writes.is_empty());assert_eq!(states(&cross_rows(&run.path)),vec!["not_sent"]);}
}

#[path="crossarena_r2_tests.rs"]
pub(crate) mod revision2;

#[path="crossarena_public_activation_tests.rs"]
mod public_activation;

#[path="crossarena_resource_reuse_tests.rs"]
mod resource_rule_reuse;
