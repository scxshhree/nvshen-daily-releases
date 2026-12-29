//! Original Store/AccountGuard/Service/Actor over a real TCP peer and SQLite.
use super::*;
use crate::crossladder as ladder;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]enum LadderFault{None,Loss,Closed,NoAttempts,MissingAck,MissingResult,DuplicateResult,WrongRank,WrongCount,WrongTarget,NoLoot,GoldDip,ForeignRole,Day,Reject,UnknownCode,Partial,Resume,ForeignResume,MissingResume,Blocked,PartialPool,Source,SecondUnknown}
struct LadderWorld{rid:u32,now:u32,can:u32,rank:u32,wallet:Value,done:u32,resume:bool,used:bool,target:u32}
impl LadderWorld{
    fn new()->Self{Self{rid:7,now:NOW,can:2,rank:900,wallet:native(10302,json!({"lev":80,"gold":10000,"red_gold":100,"coin":20000,"energy":100,"energy_max":50000})),done:0,resume:false,used:false,target:8}}
    fn target(&self)->Value{native(24301,json!({"type":0,"f_list":[{"rid":self.target,"srv_id":"ns_301","name":"Target","rank":self.rank-100,"power":1,"idx":1}]}))["f_list"][0].clone()}
    fn initialization(&self,command:u16,fault:LadderFault)->Vec<u8>{let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv[&command.to_string()].iter().find(|f|f.name=="objects").unwrap().fields;
        let mut own=defaults(fields);own["owner_id"]=json!(self.rid);own["owner_srv_id"]=json!("ns_300");own["group"]=json!(1);own["object_id"]=json!(1);
        let mut other=defaults(fields);other["owner_id"]=json!(self.target);other["owner_srv_id"]=json!("ns_301");other["group"]=json!(2);other["object_id"]=json!(2);
        let mut value=json!({"combat_type":18,"actor_role_name":if fault==LadderFault::ForeignResume{"Foreign"}else{"Fixture"},"target_role_name":"Target","objects":[own,other]});
        if command==20013{value["action_count"]=json!(0);}
        frame(command,value)
    }
    fn award(&mut self, verdict:u32){
        self.wallet["coin"]=json!(self.wallet["coin"].as_u64().unwrap()+if verdict==1{30000}else{18000});
        self.wallet["sky_coin"]=json!(self.wallet["sky_coin"].as_u64().unwrap()+if verdict==1{50}else{30});
    }
}
#[derive(Default)]struct LadderTrace{commands:Vec<u16>,writes:Vec<(u16,Value)>,controls:Vec<u16>,partial:Vec<u16>}
async fn ladder_peer(peer:&mut TcpStream,world:&mut LadderWorld,fault:LadderFault,started:Instant,source:&Path)->LadderTrace{
    ladder_peer_until(peer,world,fault,started,source,None).await
}
async fn ladder_peer_until(peer:&mut TcpStream,world:&mut LadderWorld,fault:LadderFault,started:Instant,source:&Path,lobby_bag:Option<&[Value]>)->LadderTrace{
    let mut final_reads = 0;
    let mut trace=LadderTrace::default();loop{let mut header=[0;4];if tokio::time::timeout(Duration::from_secs(210),peer.read_exact(&mut header)).await.expect("original ladder battle watchdog").is_err(){break;}
        let length=u32::from_be_bytes(header)as usize;assert!((2..16*1024*1024).contains(&length));let mut bytes=vec![0;length];let mut count=0;
        while count<length{match peer.read(&mut bytes[count..]).await{Ok(0)|Err(_)=>break,Ok(n)=>count+=n}}
        if count<2{break;}let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197{assert_eq!(count,length);continue;}trace.commands.push(command);if count<length{trace.partial.push(command);break;}
        let values=decoded(&Request111{command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)});
        if command==24303{trace.writes.push((command,values.clone()));assert_eq!(values,json!({"rid":world.target,"srv_id":"ns_301"}));
            if fault==LadderFault::MissingAck||fault==LadderFault::SecondUnknown&&world.done==1{continue;}
            if matches!(fault,LadderFault::Reject|LadderFault::UnknownCode){peer.write_all(&frame(command,json!({"code":if fault==LadderFault::Reject{0}else{2},"msg":"rejected"}))).await.unwrap();continue;}
            world.used=true;if fault==LadderFault::Source{equal_replace(&source.join("task_params.json"));}
            let mut reply=frame(24303,json!({"code":1,"msg":"accepted"}));if fault!=LadderFault::MissingResult{reply.extend(world.initialization(20027,fault));}
            if peer.write_all(&reply).await.is_err(){break;}continue;
        }
        if matches!(command,20001|20028|20019|20005|20022|10958){trace.controls.push(command);let mut reply=vec![];
            match command{20001|20028=>{reply.extend(frame(command,json!({"code":1,"msg":"ready"})));reply.extend(frame(20002,json!({"combat_type":18,"action_count":1})));},
                20022=>reply.extend(frame(20022,json!({"code":1,"msg":"speed"}))),20019=>reply.extend(frame(20004,json!({"combat_type":18,"action_count":1}))),
                20005=>{let verdict=if fault==LadderFault::Loss{2}else{1};if !world.resume&&fault!=LadderFault::WrongCount{world.can-=1;}world.resume=false;world.done+=1;
                    if verdict==1{world.rank-=100;}if fault!=LadderFault::NoLoot{world.award(verdict);}
                    if fault==LadderFault::GoldDip{reply.extend(frame(10305,json!({"assets":[{"label":3,"val":9999}]})));reply.extend(frame(10305,json!({"assets":[{"label":3,"val":10000}]})));}
                    reply.extend(frame(20006,json!({"combat_type":18,"result":verdict,"target_role_name":"Target"})));
                    let result=frame(24307,json!({"result":verdict,"rid":if fault==LadderFault::WrongTarget{99}else{world.target},"srv_id":"ns_301","def_name":"Target","target_role_name":"Target","atk_rank":world.rank+u32::from(fault==LadderFault::WrongRank),"reward":[{"bid":21,"num":if verdict==1{50}else{30}},{"bid":1,"num":if verdict==1{30000}else{18000}}]}));
                    reply.extend(result.clone());if fault==LadderFault::DuplicateResult{reply.extend(result);}world.target+=1;},_=>{}}
            if !reply.is_empty()&&peer.write_all(&reply).await.is_err(){break;}continue;
        }
        let reply=match command{
            1199=>frame(1199,json!({"time":world.now+started.elapsed().as_secs()as u32+if world.used&&fault==LadderFault::Day{86400}else{0}})),
            10300=>{let mut reply=frame(10301,json!({"rid":if world.used&&fault==LadderFault::ForeignRole{99}else{world.rid},"srv_id":"ns_300","name":"Fixture","lev":world.wallet["lev"]}));reply.extend(frame(10302,world.wallet.clone()));reply},
            10500=>frame(command,json!({"volume":1000,"open_times":0,"item_list":lobby_bag.unwrap_or_default()})),
            10501..=10503=>frame(command,json!({"volume":1000,"open_times":0,"item_list":[]})),
            24312=>frame(command,json!({"code":u8::from(fault!=LadderFault::Closed)})),
            24300=>frame(command,json!({"rank":world.rank,"best_rank":50,"can_combat_num":world.can,"buy_combat_num":0,"ref_time":0,"combat_time":world.now as i32-100})),
            24301=>{let mut target=world.target();if fault==LadderFault::Blocked{target["name"]=json!("demo_user");}frame(command,json!({"type":u8::from(fault==LadderFault::PartialPool),"f_list":[target]}))},
            20060=>{assert_eq!(values,json!({"combat_type":18}));let mut reply=frame(command,json!({"combat_type":18,"type":u8::from(world.resume)}));if world.resume&&fault!=LadderFault::MissingResume{reply.extend(world.initialization(20013,fault));}reply},
            _=>panic!("unexpected ladder command {command}"),};
        if peer.write_all(&reply).await.is_err(){break;}
        if lobby_bag.is_some() && world.done == 1 && trace.commands.ends_with(&[20060, 24301, 24300, 1199]) {
            final_reads += 1;
            // The post-battle snapshot is followed by the final unchanged-state check.
            if final_reads == 2 {
                break;
            }
        }
    }trace
}

pub(in crate::transport) fn lobby_crossladder_options() -> Value {
    json!({"times":1,"dry_run":false})
}

pub(in crate::transport) async fn lobby_crossladder_peer(
    peer: &mut TcpStream, started: Instant, source: &Path, rid: u32, now: u32, wallet: Value, bag: &[Value],
) -> Value {
    let mut world = LadderWorld::new();
    world.rid = rid;
    world.now = now;
    world.wallet = native(10302, wallet);
    let trace = ladder_peer_until(peer, &mut world, LadderFault::None, started, source, Some(bag)).await;
    assert_eq!(trace.writes, [(24303, json!({"rid":8,"srv_id":"ns_301"}))]);
    assert_eq!(world.done, 1);
    world.wallet
}

pub(in crate::transport) fn assert_lobby_crossladder_receipt(journal: &Path) {
    let rows = ladder_rows(journal);
    assert_eq!(ladder_states(&rows), ["complete"]);
    let row: Value = serde_json::from_str(&rows[0].1).unwrap();
    let facts = &row["known"]["facts"];
    assert_eq!(row["wire"]["command"], 24303);
    assert_eq!(facts["participationVerified"], true);
    assert_eq!(facts["delivery"]["grossDebits"], json!({}));
    assert_eq!(facts["delivery"]["grossCredits"], json!({"1":30000,"21":50}));
    assert_eq!(facts["delivery"]["before"]["bags"], facts["delivery"]["after"]["bags"]);
    assert_eq!(facts["grantsReplay"], false);
}
struct LadderRun{result:Result<crate::free_rewards::ResultSummary,String>,trace:LadderTrace,root:tempfile::TempDir,source:PathBuf,path:PathBuf,free:PathBuf,_seed:Option<tempfile::TempDir>}
async fn ladder_run(mut world:LadderWorld,fault:LadderFault,shared:Option<(PathBuf,PathBuf)>,dry:bool)->LadderRun{
    if fault==LadderFault::NoAttempts{world.can=0;}if matches!(fault,LadderFault::Resume|LadderFault::ForeignResume|LadderFault::MissingResume){world.resume=true;world.can=0;}
    let alias=if shared.is_some(){"ladder-same-role-alias"}else{"recruit71"};
    let seed=if shared.is_none(){Some(tempfile::tempdir().unwrap())}else{None};
    let(source_path,free)=shared.unwrap_or_else(||{let seed=seed.as_ref().unwrap();(seed.path().join("legacy"),seed.path().join("free-rewards-v1.sqlite3"))});
    if !source_path.exists(){fs::create_dir(&source_path).unwrap();fs::write(source_path.join("task_params.json"),serde_json::to_vec(&json!({"arena":options235(0),"crossladder":{"times":2,"dry_run":dry,"opaque":{"false":false,"zero":0,"null":null}}})).unwrap()).unwrap();fs::write(source_path.join("all_roles.json"),serde_json::to_vec(&json!({"owned":{"roles":[{"rid":7,"srv":"ns_300","name":"Fixture"},{"rid":9,"srv":"ns_300","name":"OtherFixture"}]}})).unwrap()).unwrap();fs::write(source_path.join("unattended.lock"),b"").unwrap();}
    let f=fixture_as(json!({}),world.rid,world.now,Some((source_path,free.clone())),alias).await;
    let source_original=fs::read(f.source.join("task_params.json")).unwrap();let protected_original=fs::read(f.root.path().join("settings.protected")).unwrap();
    let Fixture{root,source,accounts:_,settings:_,authority,actor,peer,native_started}=f;let(service,execution,http)=authority.arena315_into_service().await;
    let mut peer=peer.unwrap();let path=source.join("diamond_spending.sqlite3");let _reset=crate::transport::crossladder_native::HookReset;
    if fault==LadderFault::Partial{crate::transport::crossladder_native::partial_next(24303);}
    let rid=world.rid;let queued=async{let result=service.run_admitted_tasks(vec!["crossladder".into()],7,rid,"ns_300".into(),execution).await.map(|mut b|{assert_eq!(b.results.len(),1);b.results.remove(0)});service.disconnect().await;result};
    let(result,(),trace)=tokio::join!(queued,actor.unwrap().run(),ladder_peer(&mut peer,&mut world,fault,native_started,&source));
    assert_eq!(http.completed().0,0);assert_eq!(fs::read(source.join("task_params.json")).unwrap(),source_original);assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),protected_original);
    assert!(!trace.commands.iter().any(|c|[24304,24305,24306,24315,20008,20062,20036].contains(c)));
    LadderRun{result,trace,root,source,path,free,_seed:seed}
}
fn ladder_rows(path:&Path)->Vec<(String,String)>{if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='crossladder_attempts_v1')",[],|r|r.get(0)).unwrap();if !exists{return vec![];}let mut q=db.prepare("SELECT id,record_json FROM crossladder_attempts_v1 ORDER BY rowid").unwrap();let rows=q.query_map([],|r|Ok((r.get(0)?,r.get(1)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();rows}
fn ladder_states(rows:&[(String,String)])->Vec<String>{rows.iter().map(|(_,s)|serde_json::from_str::<Value>(s).unwrap()["state"].as_str().unwrap().into()).collect()}

async fn run_local_ladder(
    root: &Path, account: &str, mut world: LadderWorld, fault: LadderFault,
) -> (crate::free_rewards::ResultSummary, LadderTrace) {
    let (authority, actor, mut peer, started) = bind_arena_workspace(root, account, world.now).await;
    let (service, execution, http) = authority.arena315_into_service().await;
    http.repeat_first_pending_for_fixture(1);
    let source = root.join("legacy");
    let queued = async {
        let result = service.run_prepared_tasks(vec!["crossladder".into()], 7, 7, "ns_300".into(),
            execution.for_daily_dungeon_lobby()).await;
        service.disconnect().await;
        let mut batch = result.unwrap();
        assert_eq!(batch.results.len(), 1);
        batch.results.remove(0)
    };
    let (row, (), trace) = tokio::join!(Box::pin(queued), Box::pin(actor.run()),
        Box::pin(ladder_peer(&mut peer, &mut world, fault, started, &source)));
    assert_eq!(http.completed().0, 0);
    assert!(!source.join("task_params.json").exists());
    assert!(!trace.commands.iter().any(|c| [24304, 24305, 24306, 24315, 20008, 20062, 20036].contains(c)));
    (row, trace)
}

#[tokio::test]
async fn crossladder_local_workspace_transfers_confirmed_and_unknown_attempts_without_replay() {
    let root = create_arena_workspace("crossladder", json!({"times":1,"dry_run":false}));
    let settings = root.path().join("settings-v1.protected");
    let accounts = root.path().join("accounts-v1.json");
    let journal = root.path().join("legacy/diamond_spending.sqlite3");
    let saved = fs::read(&settings).unwrap();
    let roles = fs::read(&accounts).unwrap();
    let (row, trace) = run_local_ladder(root.path(), LOCAL_ARENA_ACCOUNTS[0], LadderWorld::new(), LadderFault::None).await;
    assert_eq!((row.kind, row.done), (Kind::Completed, 1), "{}", row.detail);
    assert_eq!(trace.writes, [(24303, json!({"rid":8,"srv_id":"ns_301"}))]);
    assert_eq!(ladder_states(&ladder_rows(&journal)), ["complete"]);

    let (row, trace) = run_local_ladder(root.path(), LOCAL_ARENA_ACCOUNTS[0], LadderWorld::new(), LadderFault::MissingAck).await;
    assert_eq!(row.kind, Kind::Pending, "{}", row.detail);
    assert_eq!(trace.writes.len(), 1);
    let rows = ladder_rows(&journal);
    assert_eq!(ladder_states(&rows), ["complete", "wire_entered"]);
    assert_eq!(fs::read(settings).unwrap(), saved);
    assert_eq!(fs::read(accounts).unwrap(), roles);

    let original = fs::read(&journal).unwrap();
    let password = "synthetic-ladder-transfer";
    let mut sealed = Vec::new();
    crate::migration::export(root.path(), password, |bytes| { sealed.extend_from_slice(bytes); Ok(()) }).unwrap();
    let device = tempfile::tempdir().unwrap();
    assert!(crate::migration::import(device.path(), &sealed, password).unwrap().generation_changed);
    let generation = crate::migration::generation::folder(device.path()).unwrap();
    let received = generation.join("legacy/diamond_spending.sqlite3");
    assert_eq!(fs::read(&received).unwrap(), original);
    let mut later = LadderWorld::new();
    later.now += 86400;
    let (row, trace) = run_local_ladder(&generation, LOCAL_ARENA_ACCOUNTS[1], later, LadderFault::None).await;
    assert_eq!(row.kind, Kind::Pending, "{}", row.detail);
    assert!(trace.writes.is_empty());
    assert_eq!(ladder_rows(&received), rows);
    assert_eq!(fs::read(received).unwrap(), original);
    assert_eq!(fs::read(journal).unwrap(), original);
}

#[tokio::test]
async fn crossladder_local_workspace_resumes_existing_battle_without_using_a_new_attempt() {
    let root = create_arena_workspace("crossladder", json!({"times":1,"dry_run":false}));
    let mut world = LadderWorld::new();
    world.can = 0;
    world.resume = true;
    let (row, trace) = run_local_ladder(root.path(), LOCAL_ARENA_ACCOUNTS[0], world, LadderFault::Resume).await;
    assert_eq!((row.kind, row.done), (Kind::Completed, 1), "{}", row.detail);
    assert!(trace.writes.is_empty());
    assert!(trace.controls.contains(&20028));
    assert_eq!(ladder_states(&ladder_rows(&root.path().join("legacy/diamond_spending.sqlite3"))), ["complete"]);
}

#[tokio::test]
async fn crossladder_local_workspace_protects_saved_roles_and_keeps_preview_read_only() {
    let root = create_arena_workspace("crossladder", json!({"times":1,"dry_run":false}));
    let accounts = AccountStore::new(root.path().join("accounts-v1.json"));
    let revision = accounts.snapshot().unwrap().revision;
    let mut own = NewAccount::temporary("ladder-local-protected".into(), "synthetic-password".into(), Channel::Gjx);
    own.binding = Some(Binding { rid: 8, server_id: "ns_301".into(), name: "Another Saved Name".into() });
    accounts.add(revision.as_deref(), own).unwrap();
    let (row, trace) = run_local_ladder(root.path(), LOCAL_ARENA_ACCOUNTS[0], LadderWorld::new(), LadderFault::None).await;
    assert_eq!(row.kind, Kind::Skipped, "{}", row.detail);
    assert!(trace.writes.is_empty());
    let settings = Store::new(root.path().join("settings-v1.protected"));
    let revision = settings.snapshot().unwrap().revision;
    settings.save_task(revision.as_deref(), "crossladder", json!({"dry_run":true})).unwrap();
    let (row, trace) = run_local_ladder(root.path(), LOCAL_ARENA_ACCOUNTS[0], LadderWorld::new(), LadderFault::None).await;
    assert_eq!(row.kind, Kind::Queried, "{}", row.detail);
    assert!(trace.writes.is_empty() && trace.controls.is_empty());
    assert!(!root.path().join("legacy/diamond_spending.sqlite3").exists());
}

#[tokio::test]async fn crossladder_real_public_two_wins_and_losses_both_confirm_actual_rewards(){for fault in[LadderFault::None,LadderFault::Loss]{let run=ladder_run(LadderWorld::new(),fault,None,false).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,2);assert_eq!(run.trace.writes.len(),2);assert_eq!(run.trace.controls.iter().filter(|c|**c==20001).count(),2);assert_eq!(ladder_states(&ladder_rows(&run.path)),vec!["complete","complete"]);}}
#[tokio::test]async fn crossladder_closed_preview_existing_zero_and_blocked_pool_send_no_mutation(){for fault in[LadderFault::Closed,LadderFault::NoAttempts,LadderFault::Blocked,LadderFault::PartialPool]{let run=ladder_run(LadderWorld::new(),fault,None,false).await;assert!(run.trace.writes.is_empty());assert!(ladder_rows(&run.path).is_empty());}let run=ladder_run(LadderWorld::new(),LadderFault::None,None,true).await;assert_eq!(run.result.unwrap().kind,Kind::Queried);assert!(run.trace.writes.is_empty());assert!(!run.path.exists());}
#[tokio::test]async fn crossladder_unknown_ack_same_role_alias_next_day_never_replays_other_role_completes(){
    let run=ladder_run(LadderWorld::new(),LadderFault::MissingAck,None,false).await;let raw=ladder_rows(&run.path);assert_eq!(run.trace.writes.len(),1);assert_eq!(ladder_states(&raw),vec!["wire_entered"]);
    for now in[NOW,NOW+86400]{let mut world=LadderWorld::new();world.now=now;let again=ladder_run(world,LadderFault::None,Some((run.source.clone(),run.free.clone())),false).await;assert!(again.trace.writes.is_empty());assert_eq!(ladder_rows(&run.path),raw);}
    crate::economic::assert_combination_pending_original(&run.path,7,"ns_300",true);crate::economic::assert_combination_pending_original(&run.path,9,"ns_300",false);
    let mut other=LadderWorld::new();other.rid=9;let again=ladder_run(other,LadderFault::None,Some((run.source.clone(),run.free.clone())),false).await;assert_eq!(again.result.as_ref().unwrap().kind,Kind::Completed,"{}",again.result.as_ref().unwrap().detail);assert_eq!(ladder_rows(&run.path)[0],raw[0]);
}
#[tokio::test]async fn crossladder_result_target_count_rank_loot_role_clock_and_transient_debit_failures_stay_pending(){for fault in[LadderFault::MissingResult,LadderFault::DuplicateResult,LadderFault::WrongRank,LadderFault::WrongCount,LadderFault::WrongTarget,LadderFault::NoLoot,LadderFault::GoldDip,LadderFault::ForeignRole,LadderFault::Day,LadderFault::Source,LadderFault::UnknownCode]{
    let run=ladder_run(LadderWorld::new(),fault,None,false).await;assert_eq!(run.trace.writes.len(),1,"{fault:?}");let raw=ladder_rows(&run.path);assert_eq!(raw.len(),1,"{fault:?}");assert!(ladder_states(&raw).iter().all(|s|s!="complete"&&s!="not_sent"),"{fault:?}");
    let again=ladder_run(LadderWorld::new(),LadderFault::None,Some((run.source.clone(),run.free.clone())),false).await;assert!(again.trace.writes.is_empty(),"{fault:?}");assert_eq!(ladder_rows(&run.path),raw);
}}
#[tokio::test]async fn crossladder_partial_socket_and_confirmed_prefix_keep_exact_unknown_on_reopen(){for fault in[LadderFault::Partial,LadderFault::SecondUnknown]{let run=ladder_run(LadderWorld::new(),fault,None,false).await;let rows=ladder_rows(&run.path);assert_eq!(ladder_states(&rows),if fault==LadderFault::Partial{vec!["wire_entered"]}else{vec!["complete","wire_entered"]});if fault==LadderFault::Partial{assert_eq!(run.trace.partial,vec![24303]);}else{assert_eq!(run.result.as_ref().unwrap().done,1);}let again=ladder_run(LadderWorld::new(),LadderFault::None,Some((run.source.clone(),run.free.clone())),false).await;assert!(again.trace.writes.is_empty());assert_eq!(ladder_rows(&run.path),rows);}}
#[tokio::test]async fn crossladder_current_type18_resume_continues_without_new_challenge_even_zero_attempts(){let run=ladder_run(LadderWorld::new(),LadderFault::Resume,None,false).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,1);assert!(run.trace.writes.is_empty());assert!(run.trace.controls.contains(&20028));assert_eq!(ladder_states(&ladder_rows(&run.path)),vec!["complete"]);}
#[tokio::test]async fn crossladder_missing_or_foreign_resume_never_creates_challenge(){for fault in[LadderFault::ForeignResume,LadderFault::MissingResume]{let run=ladder_run(LadderWorld::new(),fault,None,false).await;assert!(run.trace.writes.is_empty());assert!(!run.trace.controls.contains(&20028));assert!(ladder_rows(&run.path).is_empty());}}
#[tokio::test]async fn crossladder_explicit_rejection_requires_unchanged_count_and_resources_and_stops(){let run=ladder_run(LadderWorld::new(),LadderFault::Reject,None,false).await;assert_eq!(run.trace.writes.len(),1);assert_eq!(ladder_states(&ladder_rows(&run.path)),vec!["rejected"]);assert_eq!(run.result.unwrap().kind,Kind::Failed);}
#[test]fn crossladder_saved_unknowns_original_default_and_typed_boundaries(){for value in[json!({"times":0}),json!({"times":21}),json!({"times":true}),json!({"dry_run":"false"})]{assert!(ladder::Options::parse(Some(&value)).is_err());}let raw=json!({"times":20,"dry_run":false,"unknown":{"false":false,"zero":0,"null":null}});assert_eq!(ladder::Options::parse(Some(&raw)).unwrap().saved(),&raw);assert_eq!(ladder::Options::parse(None).unwrap().times,10);}
#[test]fn crossladder_saved_setting_edit_preserves_opaque_values_and_original_source_bytes(){let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();let original=serde_json::to_vec(&json!({"crossladder":{"times":10,"dry_run":false,"unknown":{"null":null,"false":false,"zero":0}}})).unwrap();fs::write(source.join("task_params.json"),&original).unwrap();let store=Store::new(root.path().join("settings.protected"));let saved=store.import_folder(None,&source).unwrap();let mut expected=saved.params["crossladder"].clone();expected["dry_run"]=json!(true);let edited=store.save_task(saved.revision.as_deref(),"crossladder",json!({"dry_run":true})).unwrap();assert_eq!(edited.params["crossladder"],expected);assert_eq!(fs::read(source.join("task_params.json")).unwrap(),original);assert!(store.save_task(edited.revision.as_deref(),"crossladder",json!({"times":0})).is_err());}

#[path="pvp_ladder_native_tests.rs"]mod pvp_complete_native;
