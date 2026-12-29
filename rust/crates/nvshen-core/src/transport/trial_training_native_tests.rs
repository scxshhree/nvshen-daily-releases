//! Real public Context, original settings, TCP peer and actual SQLite attempts.
use super::*;
use crate::trial_training as tutorial;
use std::collections::{BTreeMap,BTreeSet};
#[derive(Clone,Copy,Debug,PartialEq,Eq)]enum TutorialFault{None,Loss,MissingAck,MissingResult,WrongProgress,MissingLoot,GoldDip,ForeignRole,Day,Source,Partial,Resume,ForeignResume,MissingResume,Reject,EntryUnknown,FormationUnknown,WrongTeam,CancelBeforeWrite,OtherBattle}
struct TutorialWorld{task:tutorial::Task,rid:u32,now:u32,done:BTreeSet<u32>,count:u32,order:u32,bosses:u32,combats:u32,status:u32,gold:u32,coin:u32,medal:u32,claim_item:u32,level:u32,used:bool,resume:bool}
impl TutorialWorld{
 fn new(task:tutorial::Task)->Self{Self{task,rid:7,now:NOW,done:BTreeSet::new(),count:2,order:1,bosses:0,combats:0,status:0,gold:10000,coin:20000,medal:0,claim_item:0,level:1,used:false,resume:false}}
 fn state(&self)->Value{match self.task{tutorial::Task::Trial=>json!({"round":1,"difficulty":1,"order":self.order,"order_type":1,"round_combat":self.combats,"round_boss":self.bosses,"count":self.count,"buy_count":0,"endtime":self.now+3600,"hp_per":100000,"status":self.status}),tutorial::Task::Training=>json!({"flag":0,"ids":self.done.iter().map(|id|json!({"id":id})).collect::<Vec<_>>()})}}
 fn wallet(&self)->Value{native(10302,json!({"lev":80,"gold":self.gold,"red_gold":100,"coin":self.coin,"expedition_medal":self.medal,"energy":100,"energy_max":50000}))}
 fn initialize(&self,command:u16,fault:TutorialFault)->Vec<u8>{let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv[&command.to_string()].iter().find(|f|f.name=="objects").unwrap().fields;let mut objects=vec![];
  if self.task==tutorial::Task::Trial{let mut own=defaults(fields);own["owner_id"]=json!(self.rid);own["owner_srv_id"]=json!("ns_300");own["group"]=json!(1);own["object_id"]=json!(1);objects.push(own);}else{for row in tutorial::training_plan(self.level).unwrap()["pos_info"].as_array().unwrap(){let mut own=defaults(fields);own["group"]=json!(1);own["object_bid"]=if fault==TutorialFault::WrongTeam{json!(999)}else{row["id"].clone()};own["object_id"]=row["id"].clone();objects.push(own);}}
  let mut target=defaults(fields);target["group"]=json!(2);target["object_bid"]=json!(96000+self.level*10);target["object_id"]=json!(99);objects.push(target);let mut value=json!({"combat_type":self.task.combat(),"actor_role_name":if fault==TutorialFault::ForeignResume{"Foreign"}else{"Fixture"},"target_role_name":"Tutorial Target","objects":objects});if command==20013{value["action_count"]=json!(0);}frame(command,value)
 }
}
#[derive(Default)]struct TutorialTrace{commands:Vec<u16>,writes:Vec<(u16,Value)>,controls:Vec<u16>,partial:Vec<u16>}
async fn tutorial_peer(peer:&mut TcpStream,world:&mut TutorialWorld,fault:TutorialFault,started:Instant,source:&Path)->TutorialTrace{let mut trace=TutorialTrace::default();loop{let mut header=[0;4];if tokio::time::timeout(Duration::from_secs(90),peer.read_exact(&mut header)).await.expect("native tutorial watchdog").is_err(){break;}let length=u32::from_be_bytes(header)as usize;assert!((2..16*1024*1024).contains(&length));let mut bytes=vec![0;length];let mut count=0;while count<length{match peer.read(&mut bytes[count..]).await{Ok(0)|Err(_)=>break,Ok(n)=>count+=n}}if count<2{break;}let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197{assert_eq!(count,length);continue;}trace.commands.push(command);if count<length{trace.partial.push(command);break;}let values=decoded(&Request111{command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)});
  if matches!(command,25412|25413|27601|27602|27603){trace.writes.push((command,values.clone()));world.used=true;if fault==TutorialFault::Source{equal_replace(&source.join("task_params.json"));}if fault==TutorialFault::MissingAck||fault==TutorialFault::EntryUnknown&&command==27602||fault==TutorialFault::FormationUnknown&&command==27603{if command==27603{break;}continue;}
   if command==27603{assert_eq!(values,json!({"id":world.level}));continue;}let key=if world.task==tutorial::Task::Training{"flag"}else{"code"};if fault==TutorialFault::Reject{let mut value=json!({"msg":"rejected"});value[key]=json!(0);if command==27602{value["is_first"]=json!(1);value["is_formation"]=json!(1);}peer.write_all(&frame(command,value)).await.unwrap();continue;}
   let mut response=json!({"msg":"accepted"});response[key]=json!(1);if command==27602{world.level=values["id"].as_u64().unwrap()as u32;assert_eq!(values,json!({"id":world.level}));response["is_first"]=json!(1);response["is_formation"]=json!(1);peer.write_all(&frame(command,response)).await.unwrap();continue;}
   if command==25412{world.status=2;if fault!=TutorialFault::MissingLoot{world.gold+=150;world.medal+=1000;world.claim_item+=3;}peer.write_all(&frame(command,response)).await.unwrap();continue;}
   if command==27601{assert_eq!(values,tutorial::training_plan(world.level).unwrap());}else{assert_eq!(values,json!({}));}let mut reply=frame(command,response);if fault!=TutorialFault::MissingResult{reply.extend(world.initialize(20027,fault));}if peer.write_all(&reply).await.is_err(){break;}continue;
  }
  if matches!(command,20001|20028|20019|20005|20022|10958){trace.controls.push(command);let mut reply=vec![];match command{20001|20028=>{reply.extend(frame(command,json!({"code":1,"msg":"ready"})));reply.extend(frame(20002,json!({"combat_type":world.task.combat(),"action_count":1})));},20022=>reply.extend(frame(command,json!({"code":1,"msg":"speed"}))),20019=>reply.extend(frame(20004,json!({"combat_type":world.task.combat(),"action_count":1}))),20005=>{let verdict=if fault==TutorialFault::Loss{2}else{1};let mut rewards=vec![];
    if world.task==tutorial::Task::Training{if verdict==1{if fault!=TutorialFault::WrongProgress{world.done.insert(world.level);}let amount=if world.level==8{100}else{50};rewards.push(json!({"bid":3,"num":amount}));if fault!=TutorialFault::MissingLoot{world.gold+=amount;}}}else{if !world.resume&&fault!=TutorialFault::WrongProgress{world.count-=1;world.combats+=1;}if verdict==1{world.order+=1;world.bosses+=1;world.coin+=123;rewards.push(json!({"bid":1,"num":123}));}}
    world.resume=false;if fault==TutorialFault::GoldDip{reply.extend(frame(10305,json!({"assets":[{"label":3,"val":1}]})));reply.extend(frame(10305,json!({"assets":[{"label":3,"val":world.gold}]})));}reply.extend(frame(20006,native(20006,json!({"combat_type":world.task.combat(),"result":verdict,"target_role_name":"Tutorial Target","item_rewards":rewards}))));},_=>{}}if !reply.is_empty()&&peer.write_all(&reply).await.is_err(){break;}continue;}
  let reply=match command{20030=>frame(command,json!({"is_in_combat":u8::from(world.resume||fault==TutorialFault::OtherBattle)})),1199=>frame(command,json!({"time":world.now+started.elapsed().as_secs()as u32+if world.used&&fault==TutorialFault::Day{86400}else{0}})),10300=>{let mut reply=frame(10301,json!({"rid":if world.used&&fault==TutorialFault::ForeignRole{99}else{world.rid},"srv_id":"ns_300","name":"Fixture","lev":80}));reply.extend(frame(10302,world.wallet()));reply},10500..=10503=>{let items=if command==10500&&world.claim_item>0{vec![json!({"id":1,"base_id":39035,"quantity":world.claim_item})]}else{vec![]};frame(command,native(command,json!({"volume":1000,"open_times":0,"item_list":items})))},25410|27600=>{let mut state=world.state();if world.used&&fault==TutorialFault::WrongProgress&&world.status==2{state["status"]=json!(1);}frame(command,state)},25414=>frame(command,json!({"p_list":[]})),11211=>{assert_eq!(values,json!({"type":21}));frame(command,json!({"type":21,"formation_type":1,"hallows_id":0,"pos_info":[{"pos":1,"id":1}]}))},20060=>{assert_eq!(values,json!({"combat_type":world.task.combat()}));let mut reply=frame(command,json!({"combat_type":world.task.combat(),"type":u8::from(world.resume)}));if world.resume&&fault!=TutorialFault::MissingResume{reply.extend(world.initialize(20013,fault));}reply},_=>panic!("unexpected tutorial command {command}")};if peer.write_all(&reply).await.is_err(){break;}
 }trace}
struct TutorialRun{result:Result<crate::free_rewards::ResultSummary,String>,trace:TutorialTrace,root:tempfile::TempDir,source:PathBuf,path:PathBuf,free:PathBuf,_seed:Option<tempfile::TempDir>}
async fn tutorial_run(mut world:TutorialWorld,fault:TutorialFault,shared:Option<(PathBuf,PathBuf)>,options:Value)->TutorialRun{if matches!(fault,TutorialFault::Resume|TutorialFault::ForeignResume|TutorialFault::MissingResume){world.resume=true;}let alias=if shared.is_some(){"tutorial-same-role-alias"}else{"recruit71"};let seed=if shared.is_none(){Some(tempfile::tempdir().unwrap())}else{None};let(source_path,free)=shared.unwrap_or_else(||{let seed=seed.as_ref().unwrap();(seed.path().join("legacy"),seed.path().join("free-rewards-v1.sqlite3"))});
 if !source_path.exists(){fs::create_dir(&source_path).unwrap();let mut params=json!({"arena":options235(0)});params[world.task.key()]=options;fs::write(source_path.join("task_params.json"),serde_json::to_vec(&params).unwrap()).unwrap();fs::write(source_path.join("all_roles.json"),serde_json::to_vec(&json!({"owned":{"roles":[{"rid":7,"srv":"ns_300","name":"Fixture"},{"rid":9,"srv":"ns_300","name":"OtherFixture"}]}})).unwrap()).unwrap();fs::write(source_path.join("unattended.lock"),b"").unwrap();}
 let task=world.task;let f=fixture_as(json!({}),world.rid,world.now,Some((source_path,free.clone())),alias).await;let original=fs::read(f.source.join("task_params.json")).unwrap();let protected=fs::read(f.root.path().join("settings.protected")).unwrap();let Fixture{root,source,accounts:_,settings:_,authority,actor,peer,native_started}=f;let(service,execution,http)=authority.arena315_into_service().await;let mut peer=peer.unwrap();let path=source.join("diamond_spending.sqlite3");let _reset=crate::transport::trial_training_native::HookReset;if fault==TutorialFault::CancelBeforeWrite{crate::transport::trial_training_native::set_hook("socket-before-lock",Box::new(|owner|owner.admission().cancel().cancel()));}if fault==TutorialFault::Partial{crate::transport::trial_training_native::partial_next(if task==tutorial::Task::Training{27602}else{25413});}if fault==TutorialFault::FormationUnknown{crate::transport::trial_training_native::partial_next(27603);}let rid=world.rid;
 let queued=async{let result=Box::pin(service.run_admitted_tasks(vec![task.key().into()],7,rid,"ns_300".into(),execution)).await.map(|mut b|{assert_eq!(b.results.len(),1);b.results.remove(0)});service.disconnect().await;result};let(result,(),trace)=tokio::join!(queued,Box::pin(actor.unwrap().run()),tutorial_peer(&mut peer,&mut world,fault,native_started,&source));assert_eq!(http.completed().0,0);assert_eq!(fs::read(source.join("task_params.json")).unwrap(),original);assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),protected);assert!(!trace.commands.iter().any(|c|[25411,11212,20008,20062,20036].contains(c)));TutorialRun{result,trace,root,source,path,free,_seed:seed}
}
fn tutorial_rows(path:&Path)->Vec<String>{if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='trial_training_attempts_v1')",[],|r|r.get(0)).unwrap();if !present{return vec![];}let mut q=db.prepare("SELECT record_json FROM trial_training_attempts_v1 ORDER BY rowid").unwrap();let rows=q.query_map([],|r|r.get(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();rows}
fn tutorial_states(rows:&[String])->Vec<String>{rows.iter().map(|s|serde_json::from_str::<Value>(s).unwrap()["state"].as_str().unwrap().into()).collect()}
fn tutorial_options(task:tutorial::Task)->Value{if task==tutorial::Task::Training{json!({"fight":true,"max_fight":8,"dry_run":false,"opaque":{"false":false,"zero":0,"null":null}})}else{json!({"fight":true,"claim":true,"dry_run":false,"opaque":{"false":false,"zero":0,"null":null}})}}

pub(in crate::transport) async fn lobby_trial_peer(
    peer: &mut TcpStream, started: Instant, rid: u32, now: u32, mut wallet: Value, mut bag: Vec<Value>,
) -> (Value, Vec<Value>) {
    let mut world = TutorialWorld::new(tutorial::Task::Trial);
    world.rid = rid;
    world.now = now;
    world.status = 1;
    world.order = 5;
    let reward = 39035;
    assert!(!bag.iter().any(|row| row["id"] == 6000));
    let mut writes = 0;
    let mut reads = Vec::new();
    while let Some(request) = next(peer).await {
        let command = request.command;
        let body = decoded(&request);
        assert_eq!(body, if command == 20060 { json!({"combat_type":world.task.combat()}) } else { json!({}) });
        reads.push(command);
        let data = match command {
            1199 => json!({"time":now + started.elapsed().as_secs() as u32}),
            25410 => world.state(),
            20030 => json!({"is_in_combat":0}),
            20060 => json!({"combat_type":world.task.combat(),"type":0}),
            10300 => {
                let mut frames = frame(10301, json!({
                    "rid":rid,"srv_id":"ns_300","name":"Fixture","lev":wallet["lev"],"gid":1,"gsrv_id":"ns_300",
                }));
                frames.extend(frame(10302, wallet.clone()));
                peer.write_all(&frames).await.unwrap();
                continue;
            }
            10500..=10503 => json!({"volume":1000,"open_times":0,"item_list":if command == 10500 { &bag[..] } else { &[] }}),
            25412 => {
                assert_eq!(writes, 0);
                writes += 1;
                world.status = 2;
                wallet["gold"] = json!(wallet["gold"].as_u64().unwrap() + 150);
                wallet["expedition_medal"] = json!(wallet["expedition_medal"].as_u64().unwrap() + 1000);
                if let Some(row) = bag.iter_mut().find(|row| row["base_id"] == reward) {
                    row["quantity"] = json!(row["quantity"].as_u64().unwrap() + 3);
                } else {
                    bag.push(item(10500, 6000, reward, 3));
                }
                json!({"code":1,"msg":"accepted"})
            }
            _ => panic!("unexpected lobby trial request {command}"),
        };
        peer.write_all(&frame(command, native(command, data))).await.unwrap();
        if writes == 1 && reads.ends_with(&[20060, 25410, 1199]) { return (wallet, bag); }
    }
    panic!("lobby trial did not read its final state: {reads:?}");
}

pub(in crate::transport) fn assert_lobby_trial_receipt(path: &Path) {
    assert_eq!(tutorial_states(&tutorial_rows(path)), ["complete"]);
}

#[tokio::test]async fn trial_training_public_training_eight_levels_use_tutorial_partners_and_confirm_all_rewards(){let run=tutorial_run(TutorialWorld::new(tutorial::Task::Training),TutorialFault::None,None,tutorial_options(tutorial::Task::Training)).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,8);assert_eq!(run.trace.writes.iter().filter(|(c,_)|*c==27601).count(),8);assert_eq!(run.trace.writes.iter().filter(|(c,_)|*c==27603).count(),1);assert!(!run.trace.commands.contains(&11211));assert_eq!(tutorial_states(&tutorial_rows(&run.path)),vec!["complete";8]);}
#[tokio::test]async fn trial_training_public_trial_win_and_loss_confirm_participation_once(){for fault in[TutorialFault::None,TutorialFault::Loss]{let run=tutorial_run(TutorialWorld::new(tutorial::Task::Trial),fault,None,tutorial_options(tutorial::Task::Trial)).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,1);assert_eq!(run.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),vec![25413]);assert_eq!(tutorial_states(&tutorial_rows(&run.path)),vec!["complete"]);}}
#[tokio::test]async fn trial_training_trial_claim_needs_same_period_terminal_state_and_all_actual_loot(){let mut world=TutorialWorld::new(tutorial::Task::Trial);world.status=1;world.order=5;let run=tutorial_run(world,TutorialFault::None,None,json!({"claim":true,"fight":false,"dry_run":false})).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,1);assert_eq!(run.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),vec![25412]);assert_eq!(tutorial_states(&tutorial_rows(&run.path)),vec!["complete"]);}
#[tokio::test]async fn trial_training_preview_zero_budget_and_finished_tutorial_never_create_journal(){for mode in 0..3{let mut world=TutorialWorld::new(tutorial::Task::Training);let options=match mode{0=>json!({"fight":true,"dry_run":true}),1=>json!({"fight":true,"max_fight":0,"dry_run":false}),_=>{world.done=(1..=8).collect();tutorial_options(tutorial::Task::Training)}};let run=tutorial_run(world,TutorialFault::None,None,options).await;assert!(run.trace.writes.is_empty());assert!(tutorial_rows(&run.path).is_empty());assert!(!run.path.exists());}}
#[tokio::test]async fn trial_training_unknown_original_alias_and_next_day_never_replay_other_role_isolated(){let options=tutorial_options(tutorial::Task::Trial);let run=tutorial_run(TutorialWorld::new(tutorial::Task::Trial),TutorialFault::MissingAck,None,options.clone()).await;let rows=tutorial_rows(&run.path);assert_eq!(tutorial_states(&rows),vec!["wire_entered"]);for now in[NOW,NOW+86400]{let mut world=TutorialWorld::new(tutorial::Task::Trial);world.now=now;let again=tutorial_run(world,TutorialFault::None,Some((run.source.clone(),run.free.clone())),options.clone()).await;assert!(again.trace.writes.is_empty());assert_eq!(tutorial_rows(&run.path),rows);}crate::economic::assert_combination_pending_original(&run.path,7,"ns_300",true);crate::economic::assert_combination_pending_original(&run.path,9,"ns_300",false);let mut other=TutorialWorld::new(tutorial::Task::Trial);other.rid=9;let again=tutorial_run(other,TutorialFault::None,Some((run.source.clone(),run.free.clone())),options).await;assert_eq!(again.result.as_ref().unwrap().kind,Kind::Completed,"{}",again.result.as_ref().unwrap().detail);assert_eq!(tutorial_rows(&run.path)[0],rows[0]);}
#[tokio::test]async fn trial_training_native_progress_loot_role_clock_source_and_transient_debit_failures_stay_pending(){for fault in[TutorialFault::MissingResult,TutorialFault::WrongProgress,TutorialFault::MissingLoot,TutorialFault::GoldDip,TutorialFault::ForeignRole,TutorialFault::Day,TutorialFault::Source,TutorialFault::WrongTeam]{let run=tutorial_run(TutorialWorld::new(tutorial::Task::Training),fault,None,json!({"fight":true,"max_fight":1,"dry_run":false})).await;assert!(!run.trace.writes.is_empty(),"{fault:?}");let rows=tutorial_rows(&run.path);assert_eq!(rows.len(),1,"{fault:?}");assert!(tutorial_states(&rows).iter().all(|s|s!="complete"&&s!="not_sent"),"{fault:?}");let again=tutorial_run(TutorialWorld::new(tutorial::Task::Training),TutorialFault::None,Some((run.source.clone(),run.free.clone())),json!({})).await;assert!(again.trace.writes.is_empty(),"{fault:?}");assert_eq!(tutorial_rows(&run.path),rows);}}
#[tokio::test]async fn trial_training_entry_notify_and_partial_socket_unknowns_are_durable(){for fault in[TutorialFault::EntryUnknown,TutorialFault::FormationUnknown,TutorialFault::Partial]{let mut world=TutorialWorld::new(tutorial::Task::Training);if fault==TutorialFault::FormationUnknown{world.done=(1..=6).collect();world.level=7;}let run=tutorial_run(world,fault,None,json!({"fight":true,"max_fight":1,"dry_run":false})).await;let rows=tutorial_rows(&run.path);assert_eq!(rows.len(),1);assert_eq!(tutorial_states(&rows),vec!["wire_entered"]);let record:Value=serde_json::from_str(&rows[0]).unwrap();assert_eq!(record["wire"].as_array().unwrap().len(),if fault==TutorialFault::FormationUnknown{2}else{1});assert!(!run.trace.writes.iter().any(|(c,_)|*c==27601));if fault==TutorialFault::Partial{assert_eq!(run.trace.partial,vec![27602]);}let again=tutorial_run(TutorialWorld::new(tutorial::Task::Training),TutorialFault::None,Some((run.source.clone(),run.free.clone())),json!({})).await;assert!(again.trace.writes.is_empty());assert_eq!(tutorial_rows(&run.path),rows);}}
#[tokio::test]async fn trial_training_current_battle_resume_never_starts_new_challenge(){for task in[tutorial::Task::Trial,tutorial::Task::Training]{let run=tutorial_run(TutorialWorld::new(task),TutorialFault::Resume,None,if task==tutorial::Task::Training{json!({"fight":true,"max_fight":1,"dry_run":false})}else{tutorial_options(task)}).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert!(run.trace.controls.contains(&20028));assert!(run.trace.writes.is_empty());assert_eq!(tutorial_states(&tutorial_rows(&run.path))[0],"complete");}}
#[tokio::test]async fn trial_training_foreign_or_missing_resume_has_no_ready_or_mutation(){for task in[tutorial::Task::Trial,tutorial::Task::Training]{for fault in[TutorialFault::ForeignResume,TutorialFault::MissingResume]{let run=tutorial_run(TutorialWorld::new(task),fault,None,tutorial_options(task)).await;assert!(run.trace.writes.is_empty());assert!(!run.trace.controls.contains(&20028));assert!(tutorial_rows(&run.path).is_empty());}}}
#[tokio::test]async fn trial_training_rejection_is_terminal_only_after_independent_unchanged_state(){for task in[tutorial::Task::Trial,tutorial::Task::Training]{let run=tutorial_run(TutorialWorld::new(task),TutorialFault::Reject,None,tutorial_options(task)).await;assert_eq!(run.trace.writes.len(),1);assert_eq!(tutorial_states(&tutorial_rows(&run.path)),vec!["rejected"]);assert_eq!(run.result.unwrap().kind,Kind::Failed);}}
#[test]fn trial_training_saved_options_and_eight_legal_plans_preserve_unknown_false_zero_null(){for task in[tutorial::Task::Trial,tutorial::Task::Training]{let raw=tutorial_options(task);assert_eq!(tutorial::Options::parse(task,Some(&raw)).unwrap().saved(),&raw);for invalid in[json!({"fight":1}),json!({"dry_run":"false"}),json!({"wait_seconds":0})]{assert!(tutorial::Options::parse(task,Some(&invalid)).is_err());}}assert_eq!(tutorial::Options::parse(tutorial::Task::Training,None).unwrap().max,3);assert!(tutorial::Options::parse(tutorial::Task::Training,None).unwrap().dry);for id in 1..=8{assert_eq!(tutorial::training_plan(id).unwrap()["id"],id);}assert_eq!(tutorial::amounts(tutorial::level(8).unwrap()["reward"].as_array().unwrap()).unwrap(),BTreeMap::from([(3,100)]));assert!(tutorial::training_plan(9).is_err());}
#[test]fn trial_training_standalone_entries_reject_plain_reward_owner(){for key in["trial","training"]{assert!(crate::tasks::ENABLED.contains(&key));assert!(crate::tasks::RewardOptions::from_saved(key,&json!({"dry_run":false})).is_err());}}
#[tokio::test]async fn trial_training_cancel_before_socket_is_not_sent_and_never_challenges(){for task in[tutorial::Task::Trial,tutorial::Task::Training]{let run=tutorial_run(TutorialWorld::new(task),TutorialFault::CancelBeforeWrite,None,tutorial_options(task)).await;assert!(run.trace.writes.is_empty());assert!(run.trace.controls.is_empty());assert_eq!(tutorial_states(&tutorial_rows(&run.path)),vec!["not_sent"]);assert_ne!(run.result.unwrap().kind,Kind::Completed);}}
#[tokio::test]async fn trial_training_tutorial_confirmed_loss_stops_before_next_level(){let run=tutorial_run(TutorialWorld::new(tutorial::Task::Training),TutorialFault::Loss,None,tutorial_options(tutorial::Task::Training)).await;assert_eq!(run.result.unwrap().kind,Kind::Failed);assert_eq!(run.trace.writes.iter().filter(|(c,_)|*c==27601).count(),1);assert_eq!(tutorial_states(&tutorial_rows(&run.path)),vec!["complete"]);}

#[tokio::test]async fn trial_training_foreign_combat_blocks_new_trial_and_tutorial_without_creating_attempt(){for task in[tutorial::Task::Trial,tutorial::Task::Training]{let run=tutorial_run(TutorialWorld::new(task),TutorialFault::OtherBattle,None,tutorial_options(task)).await;assert_eq!(run.result.unwrap().kind,Kind::Failed);assert!(run.trace.commands.contains(&20030));assert!(run.trace.writes.is_empty());assert!(run.trace.controls.is_empty());assert!(tutorial_rows(&run.path).is_empty());}}

#[path="migration_lineage_native_tests.rs"]
mod migration_lineage_transfer_tests;

fn local_trial<'a>(
    root: &'a Path, account: &'static str, now: u32, fault: TutorialFault,
) -> std::pin::Pin<Box<dyn std::future::Future<Output=(crate::tasks::Batch,TutorialTrace)> + 'a>> {
    Box::pin(async move {
        let source = root.join("legacy");
        let (authority, actor, mut peer, started) = local_play_context(root, account, now).await;
        let (service, execution, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let mut world = TutorialWorld::new(tutorial::Task::Trial);
        world.now = now;
        world.status = 1;
        world.order = 5;
        let caller = async {
            let result = service.run_prepared_tasks(vec!["trial".into()], 7, 7, "ns_300".into(), execution).await;
            service.disconnect().await;
            result.unwrap()
        };
        let (batch, (), trace) = tokio::join!(Box::pin(caller), Box::pin(actor.run()),
            Box::pin(tutorial_peer(&mut peer, &mut world, fault, started, &source)));
        assert_eq!(http.completed().0, 0);
        (batch, trace)
    })
}

#[tokio::test]
async fn trial_training_local_workspace_claim_confirms_and_unknown_is_not_replayed() {
    for fault in [TutorialFault::None, TutorialFault::MissingAck] {
        let root = local_play_workspace("trial", json!({"claim":true,"fight":false,"dry_run":false}));
        let source = root.path().join("legacy");
        let ledger = source.join("diamond_spending.sqlite3");
        let saved_paths = [root.path().join("settings.protected"), root.path().join("accounts.protected")];
        let original = saved_paths.each_ref().map(|path| fs::read(path).unwrap());
        let (batch, trace) = local_trial(root.path(), LOCAL_PLAY_ACCOUNTS[0], NOW, fault).await;
        let row = &batch.results[0];
        assert_eq!(trace.writes.iter().map(|(command,_)| *command).collect::<Vec<_>>(), [25412], "{}", row.detail);
        let rows = tutorial_rows(&ledger);
        if fault == TutorialFault::None {
            assert_eq!((row.kind.clone(), row.done), (Kind::Completed, 1), "{}", row.detail);
            assert_eq!(tutorial_states(&rows), ["complete"]);
        } else {
            assert_eq!((row.kind.clone(), row.done), (Kind::Pending, 0), "{}", row.detail);
            assert_eq!(tutorial_states(&rows), ["wire_entered"]);
            let journal = fs::read(&ledger).unwrap();
            let (_, retry) = local_trial(root.path(), LOCAL_PLAY_ACCOUNTS[1], NOW + 86400, TutorialFault::None).await;
            assert!(retry.writes.is_empty());
            assert_eq!(fs::read(&ledger).unwrap(), journal);
        }
        assert!(!source.join("task_params.json").exists());
        assert_eq!(saved_paths.each_ref().map(|path| fs::read(path).unwrap()), original);
    }
}
