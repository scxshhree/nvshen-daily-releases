//! Real Store/service/Actor/TCP/SQLite timing; UNAPPLIED/UNCOMPILED/UNRUN.
//! Long fixtures use real elapsed time and matching combat progress, never a
//! shortened clock, fabricated Step, synthetic permission or replaced nonce.
use super::*;
use crate::free_rewards::Kind;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Mode90{TwoLong,SecondUnknown,Before90,After90,Idle,Quick,FiveWins,LossThenWins,DailyFive,SparseProgressClockWait,NativePeekClock}
impl Mode90{
 fn duration(self,index:usize)->Option<Duration>{match self{
  Self::TwoLong|Self::SparseProgressClockWait=>Some(Duration::from_secs(50)),
  Self::SecondUnknown if index==1=>None,
  Self::SecondUnknown=>Some(Duration::from_secs(50)),
  Self::NativePeekClock=>Some(Duration::from_secs(10)),
  Self::Before90=>Some(Duration::from_secs(85)),
  Self::After90=>Some(Duration::from_secs(91)),
  Self::Idle=>None,
  Self::DailyFive if index<2=>Some(Duration::from_secs(50)),
  _=>Some(Duration::from_secs(1)),
 }}
 fn progress(self,index:usize)->bool{self!=Self::Idle&&!(self==Self::SecondUnknown&&index==1)}
 fn progress_interval(self)->Duration{Duration::from_secs(if self==Self::SparseProgressClockWait{19}else{2})}
}
#[derive(Default)]
struct Trace90{commands:Vec<u16>,draws:Vec<Value>,accepted:Vec<Instant>,results:Vec<Instant>,prefixes:Vec<Vec<Value>>,ended:Option<Instant>,clock_waits:u32}
struct Run90{batch:Result<crate::tasks::Batch,String>,trace:Trace90,root:tempfile::TempDir,source:PathBuf,accounts:PathBuf,settings:Store}
fn options90(count:u32)->Value{
 let mut value=options235(count.min(10));value["is_auto"]=json!(false);value["max_fights"]=json!(count);value["target_fights"]=json!(count);value
}
fn records90(path:&Path)->Vec<Value>{states235(path).iter().map(|(_,raw)|serde_json::from_str(raw).unwrap()).collect()}
fn pending90(run:&Run90,confirmed:usize,accepted:usize){
 let batch=run.batch.as_ref().unwrap();assert_eq!(batch.results[0].kind,Kind::Pending);assert_eq!(batch.results[0].done,confirmed);
 assert_eq!(batch.remaining,vec!["arena"]);assert_eq!(run.trace.draws.len(),accepted);
 let records=records90(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records.len(),accepted);
 assert!(records.iter().take(confirmed).all(|record|record["state"]=="complete"));assert!(records.iter().skip(confirmed).all(|record|record["state"]!="complete"));
}

// Rebind the real saved Store/account to an actual native role/time. This does
// not modify an existing Actor clock or retain a permission across a new scope.
async fn fixture90(options:Value,now:u32)->Fixture{
 let first=fixture235(options).await;
 if now==NOW{return first;}
 let Fixture{root,source,accounts,settings,authority,actor,peer,..}=first;drop((authority,actor,peer));
 let account_store=AccountStore::new(accounts.clone());let all=account_store.snapshot().unwrap();let id=all.accounts[0].id.clone();
 let selection=account_store.select_batch(all.revision.as_deref(),&[id.clone()]).unwrap();let guard=selection.guard_for(&id).unwrap().unwrap();
 let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
 let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(7,now).await;
 actor.heartbeat_interval=Duration::from_secs(600);let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();
 let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
 let role=crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
 let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
 Fixture{root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}

async fn serve90(peer:&mut TcpStream,world:&mut ArenaWorld235,mode:Mode90,cancel:&CancellationToken,started:Instant,source:&Path)->Trace90{
 let mut trace=Trace90::default();let mut active:Option<(usize,Instant)>=None;let mut next_progress:Option<Instant>=None;let mut pending_clock:Option<Instant>=None;
 let mut request_bytes=Vec::<u8>::new();let mut chunk=[0u8;8192];let mut request_end=Instant::now()+Duration::from_secs(95);
 loop{
  // Every outstanding combat keeps ordinary reads responsive. Progress has
  // combat_type2 and uses the original20002 ->20019 control path.
  let due=active.map(|(index,at)|{
   let result=mode.duration(index).and_then(|wait|at.checked_add(wait));
   match(result,next_progress){(Some(a),Some(b))=>a.min(b),(Some(a),None)=>a,(None,Some(b))=>b,(None,None)=>Instant::now()+Duration::from_secs(1)}
  });
  let due=match(due,pending_clock){(Some(a),Some(b))=>Some(a.min(b)),(Some(a),None)=>Some(a),(None,b)=>b};
  let complete=if request_bytes.len()>=4{
   let length=u32::from_be_bytes(request_bytes[..4].try_into().unwrap())as usize;assert!((2..16*1024*1024).contains(&length));request_bytes.len()>=4+length&&due.is_none_or(|at|Instant::now()<at)
  }else{false};
  if !complete{
   let read=if let Some(due)=due{
    tokio::select!{biased;
    _=tokio::time::sleep_until(due)=>{
     if pending_clock.is_some_and(|at|Instant::now()>=at){eprintln!("ARENA90_PEER_R1 clock-send accepted_age_ms={:?}",active.map(|(_,at)|at.elapsed().as_millis()));if peer.write_all(&world.response(1199,started,ArenaFault235::None)).await.is_err(){break;}pending_clock=None;continue;}
     let(index,at)=active.unwrap();
     if mode.duration(index).is_some_and(|wait|Instant::now()>=at+wait){
      trace.results.push(Instant::now());let bytes=world.result235(started,ArenaFault235::None,true);
      if peer.write_all(&bytes).await.is_err(){break;}active=None;next_progress=None;
     }else if next_progress.is_some_and(|next|Instant::now()>=next){
      eprintln!("ARENA90_PEER_R1 progress-send mode={mode:?}; accepted_age_ms={}",at.elapsed().as_millis());
      if peer.write_all(&frame(20002,json!({"combat_type":2,"action_count":1}))).await.is_err(){break;}
      next_progress=Some(Instant::now()+mode.progress_interval());
     }
     continue;
    },
     result=tokio::time::timeout_at(request_end,peer.read(&mut chunk))=>result.expect("one original90s wait plus read watchdog"),
    }
   }else{tokio::time::timeout_at(request_end,peer.read(&mut chunk)).await.expect("one original90s wait plus read watchdog")};
   let count=match read{Ok(0)|Err(_)=>break,Ok(count)=>count};
   assert!(request_bytes.len().checked_add(count).is_some_and(|len|len<=16*1024*1024+4+8192));
   request_bytes.extend_from_slice(&chunk[..count]);continue;
  }
  let length=u32::from_be_bytes(request_bytes[..4].try_into().unwrap())as usize;
  let bytes=request_bytes[4..4+length].to_vec();request_bytes.drain(..4+length);
  request_end=Instant::now()+Duration::from_secs(95);
  let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197{continue;}
  trace.commands.push(command);let request=Request111{command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)};let value=decoded(&request);
  if command==20203{
   assert!(active.is_none());assert_eq!(value["is_auto"],0);assert_eq!(value["rid"],world.target_id());assert_eq!(value["srv_id"],"ns_301");
   let records=records90(&source.join("diamond_spending.sqlite3"));let prefix=records.iter().take(records.len()-1).cloned().collect::<Vec<_>>();
   assert_eq!(prefix.len(),trace.accepted.len());assert!(prefix.iter().all(|row|row["state"]=="complete"));
   // The next wire is impossible until every previous native postread and
   // original EXCLUSIVE completion COMMIT is visible in the actual same DB.
   assert_eq!(records.last().unwrap()["state"],"wire_entered");trace.prefixes.push(prefix);
   trace.draws.push(value);let at=Instant::now();let index=trace.accepted.len();trace.accepted.push(at);
   if peer.write_all(&frame(20203,json!({"code":1,"msg":"accepted"}))).await.is_err(){break;}
   if peer.write_all(&world.initialization235()).await.is_err(){break;}
   active=Some((index,at));next_progress=mode.progress(index).then(||at+mode.progress_interval());continue;
  }
  if [20001,20005,20019,20028,10958].contains(&command){continue;}
  // Fix this fixture's phase before the sparse19/clock23/result50 scenario.
  // Otherwise a real first clock received too early schedules the delayed
  // query near17.2s, so its23s reply has <250ms of the original6s window left.
  // This is an actual TCP reply at5.5s, not a changed/fabricated receive Instant;
  // all production6/20/90 deadlines and the complete250ms assertion remain.
  if command==1199&&mode==Mode90::SparseProgressClockWait&&active.is_some_and(|(_,at)|at.elapsed()<Duration::from_millis(5500)){
   assert!(pending_clock.is_none());pending_clock=Some(active.unwrap().1+Duration::from_millis(5500));continue;
  }
  if command==1199&&mode==Mode90::SparseProgressClockWait&&active.is_some_and(|(_,at)|at.elapsed()>=Duration::from_secs(17)&&at.elapsed()<Duration::from_secs(20)){
   eprintln!("ARENA90_PEER_R1 clock-delay accepted_age_ms={}",active.unwrap().1.elapsed().as_millis());
   assert!(pending_clock.is_none());pending_clock=Some(active.unwrap().1+Duration::from_secs(23));trace.clock_waits+=1;continue;
  }
  if arena_completion_tests::control_completion(peer,world,command,&value,ArenaFault235::None,cancel,started).await{continue;}
  if peer.write_all(&world.response(command,started,ArenaFault235::None)).await.is_err(){break;}
 }
 trace.ended=Some(Instant::now());trace
}

#[inline(never)]
fn execute90(fixture:Fixture,world:ArenaWorld235,mode:Mode90)->std::pin::Pin<Box<dyn std::future::Future<Output=Run90>>>{Box::pin(execute_inner90(fixture,world,mode))}
async fn execute_inner90(fixture:Fixture,mut world:ArenaWorld235,mode:Mode90)->Run90{
 let Fixture{root,source,accounts,settings,authority,actor,peer,native_started}=fixture;let(service,execution,http)=authority.arena315_into_service().await;
 let mut peer=peer.unwrap();let cancel=CancellationToken::new();let rid=world.rid;let server=world.server.clone();let queued=async{
  let future=service.run_admitted_tasks(vec!["arena".into()],7,rid,server,execution);tokio::pin!(future);
  let result=tokio::select!{biased;result=&mut future=>result,_=cancel.cancelled()=>{service.cancel();future.await}};service.disconnect().await;result
 };
 let(batch,(),trace)=tokio::join!(queued,actor.unwrap().run(),serve90(&mut peer,&mut world,mode,&cancel,native_started,&source));
 let(remaining,requests)=http.completed(); eprintln!("ARENA90_DIAGNOSTIC mode={:?}; batch={:?}; accepted={}; results={}; clock_waits={}; commands={:?}",mode,batch,trace.accepted.len(),trace.results.len(),trace.clock_waits,trace.commands); assert_eq!(remaining,0);assert_eq!(requests.len(),2);
 Run90{batch,trace,root,source,accounts,settings}
}

#[tokio::test]
async fn arena90_actual_two_50_second_fights_use_distinct_windows_beyond_90_total_and_commit_before_next_wire(){
 let fixture=fixture90(options90(2),NOW).await;let original=fs::read(fixture.source.join("task_params.json")).unwrap();
 let run=execute90(fixture,ArenaWorld235::new(1),Mode90::TwoLong).await;
 let batch=run.batch.as_ref().unwrap();assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,2);assert!(batch.remaining.is_empty());
 assert_eq!(run.trace.results.len(),2);assert_eq!(run.trace.accepted.len(),2);
 for index in 0..2{let elapsed=run.trace.results[index].duration_since(run.trace.accepted[index]);assert!(elapsed>=Duration::from_secs(50));assert!(elapsed<Duration::from_secs(90));}
 assert!(run.trace.results[1].duration_since(run.trace.accepted[0])>Duration::from_secs(90));assert_eq!(run.trace.prefixes[1].len(),1);
 let records=records90(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records.len(),2);assert!(records.iter().all(|record|record["state"]=="complete"));
 assert_ne!(records[0]["before"]["attempt"],records[1]["before"]["attempt"]);assert_eq!(records[0]["before"]["run"],records[1]["before"]["run"]);assert_eq!(records[0]["before"]["day"],records[1]["before"]["day"]);
 assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),original);
}
#[tokio::test]
async fn arena90_actual_second_unknown_retains_first_50_second_native_sql_prefix_and_never_replays(){
 let run=execute90(fixture90(options90(2),NOW).await,ArenaWorld235::new(1),Mode90::SecondUnknown).await;pending90(&run,1,2);
 let records=records90(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records[1]["state"],"ack");assert_eq!(records[0]["known"]["facts"]["result"],1);
 let original=states235(&run.source.join("diamond_spending.sqlite3"));
 let retry=execute90(Fixture::bind(run.root,run.source,run.accounts,run.settings,Purpose::Manual).await,ArenaWorld235::new(1),Mode90::Quick).await;
 assert!(retry.trace.draws.is_empty());assert_eq!(states235(&retry.source.join("diamond_spending.sqlite3")),original);assert_eq!(retry.batch.unwrap().results[0].kind,Kind::Pending);
}
#[tokio::test]
async fn arena90_actual_result_before_90_still_requires_full_native_after_image_and_original_complete_commit(){
 let run=execute90(fixture90(options90(1),NOW).await,ArenaWorld235::new(1),Mode90::Before90).await;
 assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);let elapsed=run.trace.results[0].duration_since(run.trace.accepted[0]);assert!(elapsed>=Duration::from_secs(85));assert!(elapsed<Duration::from_secs(90));
 let records=records90(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records[0]["state"],"complete");let after=records[0]["known"]["after"].as_array().unwrap();
 for command in [1199,10301,10302,20030,20200,20208,20201,20222,10400,10500]{assert!(after.iter().any(|packet|packet["command"]==command));}
}
#[tokio::test]
async fn arena90_actual_90_deadline_expires_despite_matching_progress_and_repeated1199(){
 let run=execute90(fixture90(options90(1),NOW).await,ArenaWorld235::new(1),Mode90::After90).await;pending90(&run,0,1);
 let elapsed=run.trace.ended.unwrap().duration_since(run.trace.accepted[0]);assert!(elapsed>=Duration::from_secs(90));assert!(elapsed<Duration::from_secs(95));assert!(run.trace.results.is_empty());
 assert!(run.trace.commands.iter().filter(|command|**command==1199).count()>10);
}
#[tokio::test]
async fn arena90_actual_clock_replies_do_not_reset_original20_second_no_progress_limit(){
 let run=execute90(fixture90(options90(1),NOW).await,ArenaWorld235::new(1),Mode90::Idle).await;pending90(&run,0,1);
 let elapsed=run.trace.ended.unwrap().duration_since(run.trace.accepted[0]);assert!(elapsed>=Duration::from_secs(20));assert!(elapsed<Duration::from_secs(30));assert!(run.trace.commands.iter().filter(|command|**command==1199).count()>=3);
}
#[tokio::test]
async fn arena90_actual_matching_progress_during_fixed_clock_query_renews_idle_without_renewing_battle90(){
 let run=execute90(fixture90(options90(1),NOW).await,ArenaWorld235::new(1),Mode90::SparseProgressClockWait).await;
 assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);assert_eq!(run.trace.clock_waits,1);assert_eq!(run.trace.draws.len(),1);let elapsed=run.trace.results[0].duration_since(run.trace.accepted[0]);assert!(elapsed>=Duration::from_secs(50));assert!(elapsed<Duration::from_secs(90));assert_eq!(records90(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");
}
#[tokio::test]
async fn arena90_actual_original_midnight_stops_wait_without_creating_another_scope_or_attempt(){
 let midnight=((i64::from(NOW)+28800)/86400+1)*86400-28800;let now=u32::try_from(midnight-30).unwrap();let mut world=ArenaWorld235::new(1);world.now=now;
 let run=execute90(fixture90(options90(1),now).await,world,Mode90::TwoLong).await;pending90(&run,0,1);assert!(run.trace.results.is_empty());
 let records=records90(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records[0]["before"]["day"],crate::spending::server_day(i64::from(now)).unwrap());
}
#[tokio::test]
async fn arena90_actual_cancel_after_first_commit_keeps_prefix_and_prevents_second_challenge_or_refresh(){
 crate::transport::arena235::set_timing_hook90("after-confirmed-attempt90",Box::new(|cancel|cancel.cancel()));
 let mut world=ArenaWorld235::new(1);world.refresh_fixture=true;let run=execute90(fixture90(options90(2),NOW).await,world,Mode90::Quick).await;
 assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_ne!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);assert_eq!(run.trace.draws.len(),1);assert!(!run.trace.commands.contains(&20206));assert_eq!(records90(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");
}
#[tokio::test]
async fn arena90_actual_equal_byte_source_replacement_after_first_commit_keeps_prefix_and_prevents_refresh(){
 let fixture=fixture90(options90(2),NOW).await;let path=fixture.source.join("task_params.json");let original=fs::read(&path).unwrap();
 crate::transport::arena235::set_timing_hook90("after-confirmed-attempt90",Box::new(move|_|equal_replace(&path)));
 let mut world=ArenaWorld235::new(1);world.refresh_fixture=true;let run=execute90(fixture,world,Mode90::Quick).await;
 assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_ne!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);assert_eq!(run.trace.draws.len(),1);assert!(!run.trace.commands.contains(&20206));assert_eq!(records90(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),original);
}

async fn late90(wait_sql:bool){
 let(_seed_root,seed_source)=Box::pin(super::guildbox_native_tests::guildbox_real_pending_for_gift_boundary(7,true)).await;
 let seed=Connection::open_with_flags(seed_source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
 let sql:String=seed.query_row("SELECT sql FROM sqlite_master WHERE name='guildbox_attempts_v1'",[],|row|row.get(0)).unwrap();
 let mut query=seed.prepare("SELECT id,identity,role_key,record_json FROM guildbox_attempts_v1 ORDER BY rowid").unwrap();let original=query.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert_eq!(original.len(),1);drop(query);drop(seed);
 let fixture=fixture90(options90(2),NOW).await;let path=fixture.source.join("diamond_spending.sqlite3");
 crate::transport::arena235::set_timing_hook90("after-confirmed-attempt90",Box::new(move|_|{
  crate::transport::arena235::set_late_pending_hook(if wait_sql{"battle-handed-sql"}else{"battle-socket-entering"},Box::new(move||{
   let db=Connection::open(&path).unwrap();if wait_sql{db.execute_batch("BEGIN EXCLUSIVE").unwrap();}
   let insert=move||{db.execute_batch(&sql).unwrap();for row in original{db.execute("INSERT INTO guildbox_attempts_v1 VALUES (?,?,?,?)",rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}if wait_sql{db.execute_batch("COMMIT").unwrap();}};
   if wait_sql{std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));insert();});}else{insert();}
  }));
 }));
 let run=execute90(fixture,ArenaWorld235::new(1),Mode90::Quick).await;
 assert_eq!(run.trace.draws.len(),1);assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_ne!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);
 let records=records90(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records[0]["state"],"complete");assert_eq!(records.len(),2);assert_ne!(records[1]["state"],"complete");
 let db=Connection::open_with_flags(run.source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM guildbox_attempts_v1",[],|row|row.get(0)).unwrap(),1);
}
#[tokio::test]
async fn arena90_actual_second_battle_sql_wait_sees_late_same_role_alias_box_and_preserves_first_commit(){late90(true).await;}
#[tokio::test]
async fn arena90_actual_second_battle_socket_edge_sees_late_same_role_alias_box_and_keeps_challenge_unsent(){late90(false).await;}
#[tokio::test]
async fn arena90_actual_five_wins_four_refreshes_reach_the_saved_target_with_each_previous_commit_visible(){
 let mut options=options90(5);options["target_wins"]=json!(5);let mut world=ArenaWorld235::new(1);world.refresh_fixture=true;
 let run=execute90(fixture90(options,NOW).await,world,Mode90::FiveWins).await;let result=&run.batch.as_ref().unwrap().results[0];assert_eq!(result.kind,Kind::Completed);assert_eq!(result.done,5);assert_eq!(run.trace.draws.len(),5);assert_eq!(run.trace.commands.iter().filter(|command|**command==20206).count(),4);
 assert_eq!(run.trace.prefixes.iter().map(Vec::len).collect::<Vec<_>>(),vec![0,1,2,3,4]);let db=Connection::open_with_flags(run.source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM arena_controls_v1",[],|row|row.get(0)).unwrap(),4);
}
#[tokio::test]
async fn arena90_actual_loss_does_not_count_as_win_or_reset_limit_and_stops_at_saved_max_fights(){
 let mut options=options90(3);options["target_wins"]=json!(3);let mut world=ArenaWorld235::new(1);world.results=[2,1,1].into_iter().collect();
 let run=execute90(fixture90(options,NOW).await,world,Mode90::LossThenWins).await;let result=&run.batch.as_ref().unwrap().results[0];assert_eq!(result.kind,Kind::Deferred);assert_eq!(result.done,3);assert_eq!(run.trace.draws.len(),3);assert_eq!(result.evidence[0]["wins"],2);assert_eq!(result.evidence[0]["goalReached"],false);let records=records90(&run.source.join("diamond_spending.sqlite3"));assert!(records.iter().all(|row|row["state"]=="complete"));
}

#[inline(never)]
fn daily90(mode:Mode90)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>>{Box::pin(async move{
 use crate::care::runtime_store::Store as RuntimeStore;
 let Fixture{root,source,accounts,settings,authority,actor,peer,..}=fixture235(options90(5)).await;drop((authority,actor,peer));
 let saved=settings.snapshot().unwrap();let mut care=saved.care;care["daily"]["enabled"]=json!(true);care["daily"]["time"]=json!("00:00");care["daily"]["catch_up"]=json!(true);
 for key in ["gem","goldtouch","exploration","dispatch"]{care[key]["enabled"]=json!(false);}care["dispatch"]["idle_enabled"]=json!(false);settings.save_care(saved.revision.as_deref(),None,care).unwrap();let saved=settings.snapshot().unwrap();
 let Fixture{root,source,accounts,settings,authority,actor,peer,native_started}=Fixture::bind(root,source,accounts,settings,Purpose::Daily).await;
 let(service,admission,http)=authority.arena315_into_service().await;
 let runtime=RuntimeStore::new(root.path().join("caretaker.protected")).unwrap();runtime.set_enabled(None,true).unwrap();let before=runtime.snapshot().unwrap();let account_store=AccountStore::new(accounts);let all=account_store.snapshot().unwrap();
 let plan=before.plan_native_complete_v8(&all.accounts,&saved.care,i64::from(NOW),&admission.daily_complete_original().unwrap()).unwrap().unwrap();
 let selection=account_store.select_batch(all.revision.as_deref(),&plan.account_ids()).unwrap();let reservation=runtime.reserve_selected(before.revision.as_deref(),&plan,&selection).unwrap();let execution=runtime.bind_daily190(&reservation,&plan,&admission,&selection).unwrap();
 let guard=selection.guard_for(&all.accounts[0].id).unwrap().unwrap();let role=crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};let owner=execution.select(guard,"recruit71","gjx",&role).unwrap();
 let(_,selected)=selection.into_iter().next().unwrap();service.recruit180_connected_selected_fixture(selected).await.unwrap();
 for key in owner.complete_keys_v8().unwrap().iter().take_while(|key|key.as_str()!="arena"){owner.complete_step_not_started_v8(key).unwrap();}
 let mut peer=peer.unwrap();let mut world=ArenaWorld235::new(1);let cancel=CancellationToken::new();
 let queued=async{let result=service.run_daily_complete_step_v8(7,admission.clone(),owner.clone(),"arena".into()).await;service.disconnect().await;result.unwrap()};
 let(result,(),trace)=tokio::join!(queued,actor.unwrap().run(),serve90(&mut peer,&mut world,mode,&cancel,native_started,&source));
 let records=records90(&source.join("diamond_spending.sqlite3"));
 if mode==Mode90::SecondUnknown{
  assert!(result.pending);assert_eq!(result.summary.done,1);assert_eq!(trace.draws.len(),2);assert_eq!(records[0]["state"],"complete");assert_eq!(records[1]["state"],"ack");
  assert!(owner.complete_step_reported_v8("arena").unwrap().is_none());assert!(execution.settle(&reservation).is_err());assert_eq!(runtime.snapshot().unwrap().pending_id.as_deref(),Some(reservation.id()));
 }else{
  assert!(!result.pending,"{}",result.summary.detail);assert_eq!(result.summary.done,5);assert_eq!(trace.draws.len(),5);assert!(records.iter().all(|row|row["state"]=="complete"));
  assert!(trace.results[1].duration_since(trace.accepted[0])>Duration::from_secs(90));assert_eq!(owner.complete_step_reported_v8("arena").unwrap().unwrap().disposition(),crate::daily_complete::StepDisposition::Confirmed);
  owner.finish_unstarted315().unwrap();let settled=execution.settle(&reservation).unwrap();assert!(!settled.has_pending());
 }
 assert_eq!(http.completed().0,0);assert!(!trace.commands.iter().any(|command|[20207,20209].contains(command)));assert!(source.join("task_params.json").exists());assert!(settings.snapshot().is_ok());
})}
#[tokio::test]
async fn arena90_actual_complete_daily_step_retains_same_runtime_reservation_through_two_long_fights_then_five_true_wins(){daily90(Mode90::DailyFive).await;}
#[tokio::test]
async fn arena90_actual_complete_daily_second_unknown_retains_started_step_and_original_runtime_after_first_confirmed_prefix(){daily90(Mode90::SecondUnknown).await;}

#[path="arena_quiet_receive_tests.rs"]
mod quiet_receive;
