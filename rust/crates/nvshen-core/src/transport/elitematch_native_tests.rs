//! Original public Service + Store + same Actor/TCP + canonical SQLite integration.
use super::*;
use crate::elitematch as elite;
fn elite_frame(command:u16,patch:Value)->Vec<u8>{frame(command,native(command,patch))}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]enum EliteFault{None,Loss,MissingAck,MissingResult,MissingLoot,WrongScore,GoldDip,ForeignRole,Day,Source,Partial,Match,MatchUnknown,Resume,ForeignResume,King,Closed,Protected,Owned,DuplicateResult,InProgress,LegacyRecovered,LegacyPending}
struct EliteWorld{rid:u32,now:u32,kind:u32,can:u32,score:i32,lev:u32,wallet:Value,matching:bool,matched:bool,used:bool,resume:bool,completed:u32,target:u32,name:String,match_reads:u32}
impl EliteWorld{
 fn new()->Self{Self{rid:7,now:NOW,kind:1,can:2,score:1000,lev:0,wallet:native(10302,json!({"lev":100,"gold":10000,"red_gold":100,"coin":20000,"energy":100,"energy_max":50000})),matching:false,matched:true,used:false,resume:false,completed:0,target:8,name:"Target".into(),match_reads:0}}
 fn info(&self,fault:EliteFault)->Value{native(24900,json!({"lev":self.lev,"score":self.score+i32::from(self.used&&fault==EliteFault::WrongScore),"day_combat_count":self.can,"day_buy_count":0,"day_max_buy_count":0,"is_king":u8::from(self.kind==2),"state":if self.kind==2{3}else{1},"period":4,"start_time":self.now-100,"end_time":self.now+3600,"is_skip":0,"rmb_status":0}))}
 fn target(&self)->Value{native(24901,json!({"rand_list":[{"rid":self.target,"srv_id":"ns_301","name":self.name,"end_time":self.now+3600,"power":1,"lev":100}]}))["rand_list"][0].clone()}
 fn enemy(&self)->Value{native(24901,json!({"day_combat_count":self.can,"match_cd_time":0,"to_combat_time":self.now+60,"is_match":u8::from(self.matching),"rand_list":if self.matched{vec![self.target()]}else{vec![]}}))}
 fn team(&self)->Value{native(24920,json!({"type":self.kind,"formations":(1..=self.kind).map(|order|json!({"order":order,"formation_type":1,"hallows_id":0,"pos_info":[{"pos":1,"id":100+order}]})).collect::<Vec<_>>()}))}
 fn initialization(&self,command:u16,fault:EliteFault)->Vec<u8>{let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv[&command.to_string()].iter().find(|f|f.name=="objects").unwrap().fields;let mut own=defaults(fields);own["owner_id"]=json!(self.rid);own["owner_srv_id"]=json!("ns_300");own["group"]=json!(1);own["object_id"]=json!(1);let mut enemy=defaults(fields);enemy["owner_id"]=json!(self.target);enemy["owner_srv_id"]=json!("ns_301");enemy["group"]=json!(2);enemy["object_id"]=json!(2);let mut v=json!({"combat_type":elite::combat(self.kind),"actor_role_name":if fault==EliteFault::ForeignResume{"Foreign"}else{"Fixture"},"target_role_name":self.name,"objects":[own,enemy]});if command==20013{v["action_count"]=json!(0);}elite_frame(command,v)}
}
#[derive(Default)]struct EliteTrace{commands:Vec<u16>,writes:Vec<u16>,controls:Vec<u16>,partial:Vec<u16>}
async fn elite_peer(peer:&mut TcpStream,w:&mut EliteWorld,fault:EliteFault,at:Instant,source:&Path)->EliteTrace{
    elite_peer_until(peer,w,fault,at,source,None).await
}
async fn elite_peer_until(peer:&mut TcpStream,w:&mut EliteWorld,fault:EliteFault,at:Instant,source:&Path,lobby_bag:Option<&[Value]>)->EliteTrace{let mut trace=EliteTrace::default();loop{let mut header=[0;4];if tokio::time::timeout(Duration::from_secs(120),peer.read_exact(&mut header)).await.unwrap().is_err(){break;}let length=u32::from_be_bytes(header)as usize;let mut bytes=vec![0;length];let mut count=0;while count<length{match peer.read(&mut bytes[count..]).await{Ok(0)|Err(_)=>break,Ok(n)=>count+=n}}if count<2{if fault==EliteFault::Partial{let body=Codec::bundled().unwrap().encode(24903,&json!({})).unwrap();assert!(body.is_empty());let full=crate::codec::frame(24903,&body).unwrap();let mut received=header.to_vec();received.extend_from_slice(&bytes[..count]);assert_eq!(received,full[..full.len()-1]);trace.partial.push(24903);}break;}let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197{assert_eq!(count,length);continue;}trace.commands.push(command);if count<length{trace.partial.push(command);break;}let values=decoded(&Request111{command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)});
 if let Some(bag) = lobby_bag.filter(|_| command == 10500) {
     if peer.write_all(&elite_frame(command, json!({"volume":1000,"open_times":0,"item_list":bag}))).await.is_err() {
         break;
     }
     continue;
 }
 let reply=match command{24902=>{trace.writes.push(command);assert_eq!(values,json!({"type":0}));w.used=true;w.can-=1;w.matching=fault==EliteFault::MatchUnknown;w.matched=!w.matching;vec![]},24903=>{trace.writes.push(command);assert_eq!(values,json!({}));w.used=true;if fault==EliteFault::MissingAck{continue;}if fault==EliteFault::Source{equal_replace(&source.join("task_params.json"));}let mut bytes=elite_frame(command,json!({"code":1,"msg":"accepted"}));if fault!=EliteFault::MissingResult{bytes.extend(w.initialization(20027,fault));}bytes},20001|20028=>{trace.controls.push(command);let mut bytes=elite_frame(command,json!({"code":1,"msg":"ready"}));bytes.extend(elite_frame(20002,json!({"combat_type":elite::combat(w.kind),"action_count":1})));bytes},20022=>{trace.controls.push(command);elite_frame(command,json!({"code":1,"msg":"speed"}))},20019=>{trace.controls.push(command);elite_frame(20004,json!({"combat_type":elite::combat(w.kind),"action_count":1}))},20005=>{trace.controls.push(command);w.completed+=1;let result=if fault==EliteFault::Loss{2}else{1};let mut bytes=elite_frame(20006,json!({"combat_type":elite::combat(w.kind),"result":result,"target_role_name":w.name}));if w.kind==2&&w.completed==1{bytes.extend(w.initialization(20020,fault));}else{w.score+=if result==1{10}else{-10};if fault!=EliteFault::MissingLoot{w.wallet["coin"]=json!(w.wallet["coin"].as_u64().unwrap()+100);}if fault==EliteFault::GoldDip{bytes.extend(elite_frame(10305,json!({"assets":[{"label":3,"val":9999}]})));bytes.extend(elite_frame(10305,json!({"assets":[{"label":3,"val":10000}]})));}let v=elite_frame(24906,json!({"result":result,"combat_type":elite::combat(w.kind),"target_role_name":w.name,"new_elite_lev":0,"end_score":w.score,"win_count":if result==1{w.completed}else{0},"lose_count":if result==1{0}else{w.completed},"awards":[{"item_id":1,"item_num":100}]}));bytes.extend(v.clone());if fault==EliteFault::DuplicateResult{bytes.extend(v);}w.matched=false;w.resume=false;}bytes},1199=>elite_frame(command,json!({"time":w.now+at.elapsed().as_secs()as u32+if w.used&&fault==EliteFault::Day{86400}else{0}})),10300=>{let mut bytes=elite_frame(10301,json!({"rid":if w.used&&fault==EliteFault::ForeignRole{99}else{w.rid},"srv_id":"ns_300","name":"Fixture","lev":w.wallet["lev"]}));bytes.extend(elite_frame(10302,w.wallet.clone()));bytes},10500..=10503=>elite_frame(command,json!({"volume":1000,"open_times":0,"item_list":[]})),24900=>elite_frame(command,w.info(fault)),24905=>elite_frame(command,json!({"state":u8::from(fault!=EliteFault::Closed),"end_time":3600})),24901=>{if fault==EliteFault::InProgress{w.match_reads+=1;if w.match_reads==4{w.matching=false;w.matched=true;w.can-=1;}}elite_frame(command,w.enemy())},24920=>{assert_eq!(values,json!({"type":w.kind}));elite_frame(command,w.team())},20030=>elite_frame(command,json!({"is_in_combat":u8::from(w.resume)})),20060=>{let mut bytes=elite_frame(command,json!({"combat_type":elite::combat(w.kind),"type":u8::from(w.resume)}));if w.resume{bytes.extend(w.initialization(20013,fault));}bytes},24930=>elite_frame(command,json!({"type":1,"arena_elite_log":if fault==EliteFault::LegacyRecovered{vec![json!({"rid":w.rid,"srv_id":"ns_300","def_rid":w.target,"def_srv_id":"ns_301","def_name":w.name,"combat_type":elite::combat(w.kind),"ret":1,"time":w.now-10})]}else{vec![]}})),_=>panic!("unowned elite wire {command}")};if !reply.is_empty()&&peer.write_all(&reply).await.is_err(){break;}
 if lobby_bag.is_some() && w.completed == 1 && trace.commands.ends_with(&[20060, 24901, 24920, 24900, 1199]) {
     break;
 }}
 trace}

pub(in crate::transport) fn lobby_elitematch_options() -> Value {
    json!({"times":1,"dry_run":false,"buy":false})
}

pub(in crate::transport) async fn lobby_elitematch_peer(
    peer: &mut TcpStream, started: Instant, source: &Path, rid: u32, now: u32, wallet: Value, bag: &[Value],
) -> Value {
    let mut world = EliteWorld::new();
    world.rid = rid;
    world.now = now;
    world.wallet = native(10302, wallet);
    world.matched = false;
    let trace = elite_peer_until(peer, &mut world, EliteFault::Match, started, source, Some(bag)).await;
    assert_eq!(trace.writes, [24902, 24903]);
    assert_eq!(world.completed, 1);
    world.wallet
}

pub(in crate::transport) fn assert_lobby_elitematch_receipts(journal: &Path) {
    let rows = elite_rows(journal);
    assert_eq!(elite_states(&rows), ["complete", "complete"]);
    for ((_, raw), (command, verified, credits)) in rows.iter().zip([
        (24902, "matchingVerified", json!({})),
        (24903, "battleVerified", json!({"1":100})),
    ]) {
        let row: Value = serde_json::from_str(raw).unwrap();
        let facts = &row["known"]["facts"];
        assert_eq!(row["wire"]["command"], command);
        assert_eq!(facts[verified], true);
        assert_eq!(facts["delivery"]["grossDebits"], json!({}));
        assert_eq!(facts["delivery"]["grossCredits"], credits);
        assert_eq!(facts["delivery"]["before"]["bags"], facts["delivery"]["after"]["bags"]);
        assert_eq!(facts["grantsReplay"], false);
    }
}
struct EliteRun{result:Result<crate::free_rewards::ResultSummary,String>,trace:EliteTrace,_root:tempfile::TempDir,_seed:Option<tempfile::TempDir>,source:PathBuf,path:PathBuf,free:PathBuf}
#[inline(never)]fn elite_run(mut world:EliteWorld,raw:Value,fault:EliteFault,shared:Option<(PathBuf,PathBuf)>)->std::pin::Pin<Box<dyn std::future::Future<Output=EliteRun>>>{Box::pin(async move{if matches!(fault,EliteFault::Match|EliteFault::MatchUnknown){world.matched=false;}if fault==EliteFault::King{world.kind=2;}if fault==EliteFault::InProgress{world.matching=true;world.matched=false;}if matches!(fault,EliteFault::LegacyRecovered|EliteFault::LegacyPending){world.matched=false;}if matches!(fault,EliteFault::Resume|EliteFault::ForeignResume){world.resume=true;}if fault==EliteFault::Protected{world.name="Protected".into();}if fault==EliteFault::Owned{world.name="OwnMirror".into();world.target=7;}
 let seed=if shared.is_none(){Some(tempfile::tempdir().unwrap())}else{None};let params=json!({"arena":options235(0),"elitematch":raw});let folder=shared.or_else(||{let seed=seed.as_ref().unwrap();let folder=seed.path().join("legacy");fs::create_dir(&folder).unwrap();fs::write(folder.join("task_params.json"),serde_json::to_vec(&params).unwrap()).unwrap();fs::write(folder.join("all_roles.json"),serde_json::to_vec(&json!({"owned":{"roles":[{"rid":7,"srv":"ns_301","name":"OwnMirror"}]}})).unwrap()).unwrap();fs::write(folder.join("whitelist.json"),serde_json::to_vec(&json!({"enabled":true,"names":["Protected"],"name_keywords":[],"auto_from_roles":true})).unwrap()).unwrap();fs::write(folder.join("unattended.lock"),b"").unwrap();Some((folder,seed.path().join("free-rewards-v1.sqlite3")))});if matches!(fault,EliteFault::LegacyRecovered|EliteFault::LegacyPending){use sha2::Digest;let source=&folder.as_ref().unwrap().0;let identity=format!(r#"[{}, "ns_300"]"#,world.rid);let path=source.join("elite_match_receipts").join(format!("{:x}",sha2::Sha256::digest(identity.as_bytes())));fs::create_dir_all(&path).unwrap();fs::write(path.join("original-python.json"),serde_json::to_vec(&json!({"schema":1,"identity":[world.rid,"ns_300"],"status":"pending","started":world.now-60,"combatType":elite::combat(world.kind),"period":4,"startTime":world.now-100,"endTime":world.now+3600,"target":{"rid":world.target,"srv_id":"ns_301","name":world.name}})).unwrap()).unwrap();}
 let alias=if seed.is_some(){"recruit71"}else{"elite-alias"};let f=fixture_as(params,world.rid,world.now,folder,alias).await;let original=fs::read(f.source.join("task_params.json")).unwrap();let Fixture{root,source,accounts:_,settings:_,authority,actor,peer,native_started}=f;let(service,execution,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(1);let free=execution.reward_admission().journal_path.clone();let mut peer=peer.unwrap();let _reset=crate::transport::elitematch_native::HookReset;if fault==EliteFault::Partial{crate::transport::elitematch_native::partial_next(24903);}let rid=world.rid;let caller=async{let result=service.run_prepared_tasks(vec!["elitematch".into()],7,rid,"ns_300".into(),execution).await.map(|mut b|{assert_eq!(b.results.len(),1);b.results.remove(0)});service.disconnect().await;result};let(result,(),trace)=tokio::join!(caller,actor.unwrap().run(),elite_peer(&mut peer,&mut world,fault,native_started,&source));if !result.as_ref().is_ok_and(|row|!matches!(row.kind,Kind::Pending|Kind::Failed)){eprintln!("[elite-runtime] fault={fault:?} result={:?} commands={:?} writes={:?} controls={:?}",result.as_ref().map(|row|(&row.kind,row.done,&row.detail)),trace.commands,trace.writes,trace.controls);}assert_eq!(http.completed().0,0);assert_eq!(fs::read(source.join("task_params.json")).unwrap(),original);assert!(!trace.commands.iter().any(|c|[24904,24915,24921,24946].contains(c)));let path=source.join("diamond_spending.sqlite3");EliteRun{result,trace,_root:root,_seed:seed,source,path,free}})}
fn elite_rows(path:&Path)->Vec<(String,String)>{if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let yes:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='elitematch_attempts_v1')",[],|r|r.get(0)).unwrap();if !yes{return vec![];}let mut q=db.prepare("SELECT id,record_json FROM elitematch_attempts_v1 ORDER BY rowid").unwrap();let rows=q.query_map([],|r|Ok((r.get(0)?,r.get(1)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();rows}
fn elite_states(rows:&[(String,String)])->Vec<String>{rows.iter().map(|(_,raw)|serde_json::from_str::<Value>(raw).unwrap()["state"].as_str().unwrap().into()).collect()}
fn options()->Value{json!({"times":1,"dry_run":false,"buy":false,"unknown":{"false":false,"zero":0,"null":null}})}
#[tokio::test]async fn elitematch_real_prepared_win_loss_king_and_owned_mirror_confirm_series_resources(){for fault in [EliteFault::None,EliteFault::Loss,EliteFault::King,EliteFault::Owned]{let run=elite_run(EliteWorld::new(),options(),fault,None).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,1);assert_eq!(run.trace.writes,vec![24903]);assert_eq!(elite_states(&elite_rows(&run.path)),["complete"]);}}
#[tokio::test]async fn elitematch_no_reply_match_debits_attempt_then_one_challenge_and_never_buys(){let run=elite_run(EliteWorld::new(),options(),EliteFault::Match,None).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,1);assert_eq!(run.trace.writes,vec![24902,24903]);assert_eq!(elite_states(&elite_rows(&run.path)),["complete","complete"]);}
#[tokio::test]async fn elitematch_preview_zero_closed_and_protected_current_target_send_no_mutation(){for(raw,fault)in[(json!({"times":1,"dry_run":true}),EliteFault::None),(json!({"times":0,"dry_run":false}),EliteFault::None),(options(),EliteFault::Closed),(options(),EliteFault::Protected)]{let run=elite_run(EliteWorld::new(),raw,fault,None).await;assert!(run.trace.writes.is_empty());assert!(elite_rows(&run.path).is_empty());}}
#[tokio::test]async fn elitematch_current_resume_uses20028_without_new_match_or_challenge(){let run=elite_run(EliteWorld::new(),options(),EliteFault::Resume,None).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,1);assert!(run.trace.writes.is_empty());assert!(run.trace.controls.contains(&20028));}
#[tokio::test]async fn elitematch_unknown_alias_cross_day_no_replay_other_role_stays_independent(){let run=elite_run(EliteWorld::new(),options(),EliteFault::MissingAck,None).await;let rows=elite_rows(&run.path);assert_eq!(elite_states(&rows),["wire_entered"]);for now in [NOW,NOW+86400]{let mut world=EliteWorld::new();world.now=now;let again=elite_run(world,options(),EliteFault::None,Some((run.source.clone(),run.free.clone()))).await;assert!(again.trace.writes.is_empty());assert_eq!(elite_rows(&run.path),rows);}crate::economic::assert_combination_pending_original(&run.path,7,"ns_300",true);crate::economic::assert_combination_pending_original(&run.path,9,"ns_300",false);let mut world=EliteWorld::new();world.rid=9;let other=elite_run(world,options(),EliteFault::None,Some((run.source.clone(),run.free.clone()))).await;assert_eq!(other.result.unwrap().kind,Kind::Completed);assert_eq!(elite_rows(&run.path)[0],rows[0]);}
#[tokio::test]async fn elitematch_wrong_result_score_loot_gross_refund_role_day_source_partial_stay_pending(){for fault in [EliteFault::MissingLoot,EliteFault::WrongScore,EliteFault::GoldDip,EliteFault::ForeignRole,EliteFault::Day,EliteFault::Source,EliteFault::Partial,EliteFault::DuplicateResult]{let run=elite_run(EliteWorld::new(),options(),fault,None).await;assert_eq!(run.trace.writes.len()+run.trace.partial.len(),1,"{fault:?}");let rows=elite_rows(&run.path);assert_eq!(rows.len(),1,"{fault:?}");assert!(elite_states(&rows).iter().all(|state|state!="complete"&&state!="not_sent"),"{fault:?}");}}

#[tokio::test]async fn elitematch_existing_matching_waits_reads_without_resending24902(){let run=elite_run(EliteWorld::new(),options(),EliteFault::InProgress,None).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(run.trace.writes,[24903]);assert_eq!(result.done,1);}
#[tokio::test]async fn elitematch_legacy_python_pending_recovers_only_unique_owned_log_and_returns(){for fault in[EliteFault::LegacyRecovered,EliteFault::LegacyPending]{let run=elite_run(EliteWorld::new(),options(),fault,None).await;let result=run.result.unwrap();assert!(run.trace.writes.is_empty());assert!(elite_rows(&run.path).is_empty());assert!(run.trace.commands.contains(&24930));assert_eq!(result.done,0);let folder=fs::read_dir(run.source.join("elite_match_receipts")).unwrap().next().unwrap().unwrap().path();let value:Value=serde_json::from_slice(&fs::read(folder.join("original-python.json")).unwrap()).unwrap();assert_eq!(value["status"],if fault==EliteFault::LegacyRecovered{"finished"}else{"pending"});assert_eq!(value["identity"],json!([7,"ns_300"]));}}
#[tokio::test]async fn elitematch_unknown_no_reply_match_remains_pending_and_alias_cannot_rematch(){let run=elite_run(EliteWorld::new(),options(),EliteFault::MatchUnknown,None).await;assert_eq!(run.trace.writes,[24902]);let rows=elite_rows(&run.path);assert_eq!(elite_states(&rows),["wire_entered"]);let again=elite_run(EliteWorld::new(),options(),EliteFault::None,Some((run.source.clone(),run.free.clone()))).await;assert!(again.trace.writes.is_empty());assert_eq!(elite_rows(&run.path),rows);}

#[inline(never)]
fn run_elite_workspace<'a>(
    root:&'a Path, account:&'a str, mut world:EliteWorld, fault:EliteFault,
)->std::pin::Pin<Box<dyn std::future::Future<Output=(crate::free_rewards::ResultSummary,EliteTrace)>+'a>> {
    Box::pin(async move {
        if fault==EliteFault::Match {world.matched=false;}
        if fault==EliteFault::Resume {world.resume=true;}
        let(authority,actor,mut peer,started)=bind_arena_workspace(root,account,world.now).await;
        let(service,execution,http)=authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let source=root.join("legacy");
        let queued=async {
            let result=service.run_prepared_tasks(vec!["elitematch".into()],7,7,"ns_300".into(),execution).await;
            service.disconnect().await;
            let mut batch=result.unwrap();
            assert_eq!(batch.results.len(),1);
            batch.results.remove(0)
        };
        let(summary,(),trace)=tokio::join!(Box::pin(queued),Box::pin(actor.run()),
            Box::pin(elite_peer(&mut peer,&mut world,fault,started,&source)));
        assert_eq!(http.completed().0,0);
        assert!(!trace.commands.iter().any(|c|[24904,24915,24921,24946].contains(c)));
        assert!(!source.join("task_params.json").exists());
        assert!(!source.join("elite_match_receipts").exists());
        (summary,trace)
    })
}

#[tokio::test]
async fn elitematch_local_workspace_matches_and_settles_using_only_existing_attempts() {
    let root=create_arena_workspace("elitematch",json!({"times":1,"dry_run":false}));
    let source=root.path().join("legacy");
    let journal=source.join("diamond_spending.sqlite3");
    let settings=root.path().join("settings-v1.protected");
    let accounts=root.path().join("accounts-v1.json");
    let saved_settings=fs::read(&settings).unwrap();
    let saved_accounts=fs::read(&accounts).unwrap();

    let(summary,trace)=run_elite_workspace(root.path(),LOCAL_ARENA_ACCOUNTS[0],EliteWorld::new(),EliteFault::Match).await;
    assert_eq!((summary.kind,summary.done),(Kind::Completed,1),"{}",summary.detail);
    assert_eq!(trace.writes,[24902,24903]);
    assert_eq!(elite_states(&elite_rows(&journal)),["complete","complete"]);

    let mut world=EliteWorld::new();
    world.now+=86400;
    let(summary,trace)=run_elite_workspace(root.path(),LOCAL_ARENA_ACCOUNTS[0],world,EliteFault::MissingAck).await;
    assert_eq!(summary.kind,Kind::Pending,"{}",summary.detail);
    assert_eq!(trace.writes,[24903]);
    let original=elite_rows(&journal);
    assert_eq!(elite_states(&original),["complete","complete","wire_entered"]);
    assert_eq!(fs::read(settings).unwrap(),saved_settings);
    assert_eq!(fs::read(accounts).unwrap(),saved_accounts);

    let bytes=fs::read(&journal).unwrap();
    let mut sealed=Vec::new();
    let password="synthetic-elite-transfer";
    crate::migration::export(root.path(),password,|package|{sealed.extend_from_slice(package);Ok(())}).unwrap();
    let device=tempfile::tempdir().unwrap();
    assert!(crate::migration::import(device.path(),&sealed,password).unwrap().generation_changed);
    let generation=crate::migration::generation::folder(device.path()).unwrap();
    let restored=generation.join("legacy/diamond_spending.sqlite3");
    assert_eq!(fs::read(&restored).unwrap(),bytes);
    let mut next=EliteWorld::new();
    next.now+=2*86400;
    let(summary,trace)=run_elite_workspace(&generation,LOCAL_ARENA_ACCOUNTS[1],next,EliteFault::None).await;
    assert_eq!(summary.kind,Kind::Pending,"{}",summary.detail);
    assert!(trace.writes.is_empty());
    assert!(trace.controls.is_empty());
    assert_eq!(elite_rows(&restored),original);
    assert_eq!(fs::read(restored).unwrap(),bytes);
    assert_eq!(fs::read(journal).unwrap(),bytes);
}

#[tokio::test]
async fn elitematch_local_workspace_resumes_a_confirmed_match_without_a_new_challenge() {
    let root=create_arena_workspace("elitematch",json!({"times":1,"dry_run":false}));
    let(summary,trace)=run_elite_workspace(root.path(),LOCAL_ARENA_ACCOUNTS[0],EliteWorld::new(),EliteFault::Resume).await;
    assert_eq!((summary.kind,summary.done),(Kind::Completed,1),"{}",summary.detail);
    assert!(trace.writes.is_empty());
    assert!(trace.controls.contains(&20028));
    assert_eq!(elite_states(&elite_rows(&root.path().join("legacy/diamond_spending.sqlite3"))),["complete"]);
}

#[path="pvp_elite_native_tests.rs"]mod pvp_complete_native;
