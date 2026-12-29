//! Original standalone parent with real Service/AccountGuard/Store/Actor/TCP/SQLite.
use super::*;use crate::actchain;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]enum ChainFault{None,MissingAck,RejectedSign,MissingPost,Source,Role,Day,PartialInitial,MissingDaily,MissingChest,OtherRoleDbReadFail,PartialOutbound,MissingDispatchAck,MissingThirdChestAck,MissingMailAck}
struct ChainWorld{now:u32,role:u32,signed:bool,quests:Value,chests:Vec<u32>,gameplay:Option<Gameplay>,mail_claimed:Option<bool>}
impl ChainWorld{fn new()->Self{let mut rows=crate::tasks::daily_task_ids().into_iter().map(|id|json!({"id":id,"finish":2,"accept_time":NOW,"progress":[]})).collect::<Vec<_>>();rows.iter_mut().find(|v|v["id"]==90000).unwrap()["finish"]=json!(1);Self{now:NOW,role:7,signed:false,quests:native(10400,json!({"quest_list":rows})),chests:vec![],gameplay:None,mail_claimed:None}}}

struct Gameplay {
    quick_free: u32,
    energy: u32,
    idle_energy: u32,
    intelligence: u32,
    roster: Value,
    activity: Value,
    orders: Value,
}

impl ChainWorld {
    fn with_gameplay() -> Self {
        let mut world = Self::new();
        let dispatch = crate::dispatch_execute::tests::Fixture::assignment(0);
        world.gameplay = Some(Gameplay {
            quick_free: 1,
            energy: 10_000,
            idle_energy: 0,
            intelligence: dispatch.rules.intelligence(dispatch.context.activity()).unwrap(),
            roster: dispatch.cache[2].data.clone().unwrap(),
            activity: dispatch.cache[3].data.clone().unwrap(),
            orders: dispatch.cache[4].data.clone().unwrap(),
        });
        let quest = world.quests["quest_list"].as_array_mut().unwrap().iter_mut()
            .find(|row| row["id"] == 90020).unwrap();
        quest["finish"] = json!(0);
        quest["progress"] = json!([{
            "id":1,"finish":0,"target":0,"target_val":3,"value":2,"ext_data":[],
        }]);
        world
    }

    fn with_idle(now: u32) -> Self {
        let mut world = Self { now, gameplay: Self::with_gameplay().gameplay, ..Self::new() };
        world.gameplay.as_mut().unwrap().idle_energy = 100;
        world
    }

    fn gameplay_reply(&mut self, command: u16, values: &Value) -> Option<Vec<u8>> {
        let state = self.gameplay.as_mut()?;
        let wallet = |energy| native(10302, json!({
            "lev":80,"gold":10_000,"coin":20_000,"red_gold":100,"activity":135,
            "energy":energy,"energy_max":30_000,
        }));
        let reply = match command {
            10300 => {
                let mut frames = frame(10301, native(10301, json!({
                    "rid":self.role,"srv_id":"ns_300","name":"Fixture","lev":80,"vip_lev":1,
                })));
                frames.extend(frame(10302, wallet(state.energy)));
                return Some(frames);
            }
            10500 => {
                let mut frames = frame(10500, native(10500, json!({
                    "volume":1000,"open_times":0,"item_list":[],
                })));
                frames.extend(frame(10504, native(10504, json!({"item_list":[]}))));
                return Some(frames);
            }
            13006 => native(command, json!({
                "fast_combat_max":1,"auto_num_max":1,"fast_combat_free_num":state.quick_free,
            })),
            13004 => {
                assert_eq!(values, &json!({}));
                state.quick_free = state.quick_free.checked_sub(1).expect("only one free operation");
                native(command, json!({"code":1,"msg":"free"}))
            }
            13017 => native(command, if state.idle_energy > 0 {
                json!({"hook_time":600,"list":[{"bid":7,"num":state.idle_energy}]})
            } else {
                json!({"hook_time":0,"list":[]})
            }),
            13018 => {
                assert_eq!(values, &json!({}));
                assert!(state.idle_energy > 0);
                state.energy += std::mem::take(&mut state.idle_energy);
                let mut frames = frame(10302, wallet(state.energy));
                frames.extend(frame(command, native(command, json!({"code":1,"msg":""}))));
                return Some(frames);
            }
            11000 => state.roster.clone(),
            23800 => state.orders.clone(),
            23805 => state.activity.clone(),
            23802 => {
                let order = &mut state.orders["order_list"][0];
                assert_eq!(values["order_id"], order["order_id"]);
                assert_eq!(order["status"], 1);
                assert!(!values["assign_ids"].as_array().unwrap().is_empty());
                order["status"] = json!(2);
                order["end_time"] = json!(self.now + 3600);
                order["assign_ids"] = values["assign_ids"].clone();
                state.energy -= state.intelligence;
                let quest = self.quests["quest_list"].as_array_mut().unwrap().iter_mut()
                    .find(|row| row["id"] == 90020).unwrap();
                quest["progress"][0]["value"] = json!(3);
                quest["progress"][0]["finish"] = json!(1);
                quest["finish"] = json!(1);
                let mut frames = frame(10302, wallet(state.energy));
                frames.extend(frame(command, native(command, json!({"flag":1,"msg":""}))));
                return Some(frames);
            }
            _ => return None,
        };
        Some(frame(command, reply))
    }
}
#[derive(Default)]struct ChainTrace{commands:Vec<u16>,writes:Vec<(u16,Value)>,partial:Vec<u16>}
async fn chain_peer(peer:&mut TcpStream,w:&mut ChainWorld,fault:ChainFault,started:Instant,source:&Path,free:&Path)->ChainTrace{let mut trace=ChainTrace::default();loop{let mut header=[0;4];if tokio::time::timeout(Duration::from_secs(180),peer.read_exact(&mut header)).await.unwrap().is_err(){break;}let len=u32::from_be_bytes(header)as usize;let mut bytes=vec![0;len];let mut have=0;while have<len{match peer.read(&mut bytes[have..]).await{Ok(0)|Err(_)=>break,Ok(count)=>have+=count}}if have<2{if fault==ChainFault::PartialOutbound{let body=Codec::bundled().unwrap().encode(14101,&json!({})).unwrap();assert!(body.is_empty());let full=crate::codec::frame(14101,&body).unwrap();let mut received=header.to_vec();received.extend_from_slice(&bytes[..have]);assert_eq!(received,full[..full.len()-1]);trace.partial.push(14101);}break;}let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if have<len{trace.partial.push(command);break;}if command==1197{continue;}let values=decoded(&Request111{command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)});trace.commands.push(command);let mutation=matches!(command,14101|10406|20301|13004|23802|13018);if mutation{trace.writes.push((command,values.clone()));if command==13018{assert!(fs::read(idle_lock(source)).unwrap().starts_with(b"rust-idle-"));}if fault==ChainFault::MissingAck{continue;}if fault==ChainFault::Source{equal_replace(&source.join("task_params.json"));}if fault==ChainFault::Role{w.role=99;}if fault==ChainFault::Day{w.now+=86400;}}
  if command == 14101 && fault == ChainFault::RejectedSign {
     assert!(!w.signed);
     if peer.write_all(&frame(command, native(command, json!({"code":0,"day":7,"status":0})))).await.is_err() { break; }
     continue;
  }
  if command == 20301 && values["activity"] == 75 && fault == ChainFault::MissingThirdChestAck {
    w.chests.push(75);
    continue;
 }
 if command == 10924 {
    assert_eq!(values, json!({}));
    if peer.write_all(&frame(command, native(command, json!({"act_list":[]})))).await.is_err() { break; }
    continue;
 }
 if matches!(command, 10800 | 10802) {
    assert_eq!(values, json!({}));
    let claimed = w.mail_claimed.as_mut().expect("mail not selected");
    let reply = if command == 10802 {
        trace.writes.push((command, values));
        assert!(!*claimed, "mail must not be claimed twice");
        *claimed = true;
        if fault == ChainFault::MissingMailAck { continue; }
        json!({"ids":[{"id":10,"srv_id":"ns_300"}]})
    } else {
        json!({"mail":[{
            "id":10,"srv_id":"ns_300","status":if *claimed {2} else {0},
            "has_items":u8::from(!*claimed),
        }]})
    };
    if peer.write_all(&frame(command, native(command, reply))).await.is_err() { break; }
    continue;
 }
 if let Some(frames) = w.gameplay_reply(command, &values) {
    if command == 23802 && fault == ChainFault::MissingDispatchAck { continue; }
    if peer.write_all(&frames).await.is_err() { break; }
    continue;
 }
 let reply=match command{16400=>{assert_eq!(fault,ChainFault::OtherRoleDbReadFail);chain_other_role_write(free,"other-role-between-parent-checkpoints");native(command,json!({"feat_list":[{"id":1,"finish":99,"end_time":0,"finish_time":0,"progress":[]}]}))},1199=>native(command,json!({"time":w.now+started.elapsed().as_secs()as u32})),10300=>{let role=native(10301,json!({"rid":w.role,"srv_id":"ns_300","name":"Fixture","lev":80}));let wallet=native(10302,json!({"lev":80,"gold":10000,"coin":20000,"red_gold":100,"activity":135}));let mut out=frame(10301,role);out.extend(frame(10302,wallet));if peer.write_all(&out).await.is_err(){break;}continue;},10400=>{let mut quests=w.quests.clone();if fault==ChainFault::MissingDaily{quests["quest_list"].as_array_mut().unwrap().pop();}quests},10406=>{if fault!=ChainFault::MissingPost{w.quests["quest_list"].as_array_mut().unwrap().iter_mut().find(|row|row["id"]==values["id"]).unwrap()["finish"]=json!(2);}native(command,json!({"flag":1,"id":values["id"]}))},20300=>native(command,json!({"activity_box":w.chests.iter().map(|tier|json!({"activity":tier})).collect::<Vec<_>>()})),20301=>{let tier=values["activity"].as_u64().unwrap()as u32;if fault!=ChainFault::MissingChest{w.chests.push(tier);}native(command,json!({"code":1,"activity":tier,"msg":"claimed"}))},14100=>native(command,json!({"day":7+u32::from(w.signed),"status":u8::from(w.signed)})),14101=>{if fault!=ChainFault::MissingPost{w.signed=true;}native(command,json!({"code":1,"day":8,"status":1}))},_=>panic!("unexpected original actchain command {command} {values}")};let mut bytes=frame(command,reply);if mutation&&fault==ChainFault::Role{let mut pushed=frame(10301,native(10301,json!({"rid":w.role,"srv_id":"ns_300","name":"Fixture","lev":80})));pushed.extend(bytes);bytes=pushed;}if mutation&&fault==ChainFault::Day{let mut pushed=frame(1199,native(1199,json!({"time":w.now+started.elapsed().as_secs()as u32})));pushed.extend(bytes);bytes=pushed;}if command==10400&&fault==ChainFault::PartialInitial{let _=peer.write_all(&bytes[..bytes.len()-1]).await;continue;}if peer.write_all(&bytes).await.is_err(){break;}}
 trace}
struct ChainRun{batch:Result<crate::tasks::Batch,String>,trace:ChainTrace,source:PathBuf,free:PathBuf,root:tempfile::TempDir,_seed:Option<tempfile::TempDir>,partial_epoch:Option<(u64,u64)>}
#[inline(never)]fn chain_run(options:Value,fault:ChainFault,shared:Option<(PathBuf,PathBuf)>)->std::pin::Pin<Box<dyn std::future::Future<Output=ChainRun>>>{Box::pin(async move{let saved=json!({"arena":options235(0),"actchain":options,"sign":{"dry_run":false},"feat":{"dry_run":false,"max_claim":50},"future":{"false":false,"zero":0,"null":null}});let seed=shared.is_none().then(||tempfile::tempdir().unwrap());let shared=shared.or_else(||{let root=seed.as_ref().unwrap().path();let source=root.join("legacy");fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&saved).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();Some((source,root.join("free-rewards-v1.sqlite3")))});if fault==ChainFault::OtherRoleDbReadFail{chain_other_role_write(&shared.as_ref().unwrap().1,"other-role-before-parent");}let alias=if seed.is_some(){"recruit71"}else{"chain-alias"};let fixture=fixture_as(saved,7,NOW,shared,alias).await;let original=fs::read(fixture.source.join("task_params.json")).unwrap();let protected=fs::read(fixture.root.path().join("settings.protected")).unwrap();let Fixture{root,source,authority,actor,peer,native_started,..}=fixture;let(service,execution,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(1);let free=execution.reward_admission().journal_path.clone();let diagnostic=actor.as_ref().unwrap().diagnostic.clone();let before_partial=std::sync::Arc::new(std::sync::Mutex::new(None));if fault==ChainFault::PartialOutbound{let held=before_partial.clone();let original=diagnostic.clone();crate::receipts::ordinary::partial_next(14101,Box::new(move||{*held.lock().unwrap()=original.actchain_mutation_epoch();}));}let mut peer=peer.unwrap();let mut world=ChainWorld::new();let caller=async{let result=service.run_prepared_tasks(vec!["actchain".into()],7,7,"ns_300".into(),execution).await;service.disconnect().await;result};let(batch,(),trace)=tokio::join!(caller,actor.unwrap().run(),chain_peer(&mut peer,&mut world,fault,native_started,&source,&free));assert_eq!(http.completed().0,0);assert_eq!(fs::read(source.join("task_params.json")).unwrap(),original);assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),protected);if !batch.as_ref().is_ok_and(|batch|batch.results[0].kind==Kind::Completed||batch.results[0].kind==Kind::Queried){eprintln!("[actchain-runtime] fault={fault:?} batch={:?} commands={:?} writes={:?}",batch.as_ref().map(|b|b.results.iter().map(|r|(&r.kind,r.done,&r.detail)).collect::<Vec<_>>()),trace.commands,trace.writes);}let partial_epoch=before_partial.lock().unwrap().map(|before|(before,diagnostic.actchain_mutation_epoch().unwrap()));ChainRun{batch,trace,source,free,root,_seed:seed,partial_epoch}})}
fn chain_options()->Value{json!({"do_gameplay":true,"dry_run":false,"retry_keys":["sign"],"opaque":{"false":false,"zero":0,"null":null}})}
fn chain_receipts(path:&Path)->Vec<(String,String)>{if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='free_reward_receipts')",[],|r|r.get(0)).unwrap();if !present{return vec![];}let mut q=db.prepare("SELECT task,state FROM free_reward_receipts ORDER BY rowid").unwrap();let rows=q.query_map([],|r|Ok((r.get(0)?,r.get(1)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();rows}
#[tokio::test]
async fn actchain_confirmed_sign_rejection_is_failed_not_pending_and_stops_finalization() {
    let run=chain_run(chain_options(),ChainFault::RejectedSign,None).await;
    let batch=run.batch.unwrap();
    let row=&batch.results[0];
    assert_eq!(row.kind,Kind::Failed,"{}",row.detail);
    assert_eq!(row.done,0);
    assert!(row.detail.contains("被拒绝"));
    assert!(crate::history::Verification::from_summary(row).is_none());
    assert_eq!(batch.remaining,["actchain"]);
    assert_eq!(run.trace.writes.iter().map(|v|v.0).collect::<Vec<_>>(),[14101]);
    assert!(!run.trace.commands.iter().any(|c|[10406,20300,20301].contains(c)));
    assert_eq!(chain_receipts(&run.free),[("sign".into(),"rejected".into())]);
}
#[tokio::test]async fn actchain_original_prepared_sign_submission_and_four_chests_require_native_final13(){let run=chain_run(chain_options(),ChainFault::None,None).await;let batch=run.batch.unwrap();let row=&batch.results[0];assert_eq!(row.task,"actchain");assert_eq!(row.kind,Kind::Completed,"{}",row.detail);assert_eq!(row.done,6);assert_eq!(run.trace.writes.iter().map(|v|v.0).collect::<Vec<_>>(),[14101,10406,20301,20301,20301,20301]);assert_eq!(chain_receipts(&run.free).len(),6);assert!(chain_receipts(&run.free).iter().all(|v|v.1=="confirmed"));let final_state=row.evidence.iter().find_map(|v|v.get("finalization")).unwrap();assert_eq!(final_state["complete"],true);assert_eq!(final_state["chests"],json!([25,50,75,100]));}
#[tokio::test]async fn actchain_original_do_gameplay_false_still_finalizes_and_dry_only_reads_initial(){for dry in[false,true]{let run=chain_run(json!({"do_gameplay":false,"dry_run":dry}),ChainFault::None,None).await;let row=&run.batch.unwrap().results[0];assert_eq!(row.kind,if dry{Kind::Queried}else{Kind::Completed},"{}",row.detail);assert_eq!(run.trace.writes.iter().filter(|v|v.0==14101).count(),0);assert_eq!(run.trace.writes.len(),if dry{0}else{5});}}
#[tokio::test]async fn actchain_original_skip_finalization_does_not_submit_or_claim_chests(){let mut options=chain_options();options["skip_finalization"]=json!(true);let run=chain_run(options,ChainFault::None,None).await;let row=&run.batch.unwrap().results[0];assert_ne!(row.kind,Kind::Completed);assert_eq!(run.trace.writes.iter().map(|v|v.0).collect::<Vec<_>>(),[14101]);}
#[tokio::test]async fn actchain_missing_final_daily_or_chest_never_counts_whole_workflow_complete(){for fault in[ChainFault::MissingDaily,ChainFault::MissingChest,ChainFault::MissingPost]{let run=chain_run(chain_options(),fault,None).await;let row=&run.batch.unwrap().results[0];assert_ne!(row.kind,Kind::Completed,"{fault:?}");assert!(row.remaining_rewards>0);}}
#[tokio::test]async fn actchain_ack_unknown_restart_alias_preserves_original_receipt_without_sign_replay(){let run=chain_run(chain_options(),ChainFault::MissingAck,None).await;let rows=chain_sign_receipts(&run.free);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"confirmed");let again=chain_run(chain_options(),ChainFault::None,Some((run.source.clone(),run.free.clone()))).await;assert!(!again.trace.commands.contains(&14101));assert_eq!(again.trace.writes.iter().map(|v|v.0).collect::<Vec<_>>(),[10406,20301,20301,20301,20301]);assert_eq!(chain_sign_receipts(&run.free),rows);assert_eq!(chain_receipts(&run.free).iter().filter(|r|r.1=="confirmed").count(),5);let row=&again.batch.unwrap().results[0];assert_eq!(row.kind,Kind::Failed,"{}",row.detail);assert_eq!(row.done,5);let sign=row.evidence.iter().find(|v|v["key"]=="sign").unwrap();assert_eq!(sign["readOnlyFailure"],true);assert_eq!(sign["nativeSummary"]["done"],0);let finalized=row.evidence.iter().find_map(|v|v.get("finalization")).unwrap();assert_eq!(finalized["complete"],true);}
#[tokio::test]async fn actchain_source_role_day_and_partial_initial_never_continue_child_or_finalizer(){for fault in[ChainFault::Source,ChainFault::Role,ChainFault::Day,ChainFault::PartialInitial]{let run=chain_run(chain_options(),fault,None).await;let row=&run.batch.unwrap().results[0];assert_ne!(row.kind,Kind::Completed,"{fault:?}");assert_eq!(run.trace.writes.len(),usize::from(fault!=ChainFault::PartialInitial));assert!(!run.trace.writes.iter().any(|v|v.0==10406||v.0==20301));}}
#[tokio::test]async fn actchain_real_saved_batch_worker_uses_same_prepared_pipeline(){let saved=json!({"arena":options235(0),"actchain":chain_options(),"sign":{"dry_run":false}});let fixture=fixture(saved,7,NOW,None).await;let Fixture{root:_root,source,accounts,authority,actor,peer,native_started,..}=fixture;let store=crate::accounts::Store::new(accounts);let all=store.snapshot().unwrap();let selection=store.select_batch(all.revision.as_deref(),&[all.accounts[0].id.clone()]).unwrap();let(service,admission,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(1);let root_free=admission.reward_admission().journal_path.clone();let controller=crate::batch::Controller::connected_recruit180_fixture(service);let id=controller.start(crate::batch::Request{accounts:selection,mode:crate::batch::Mode::Tasks,concurrency:1,keys:vec!["actchain".into()],admission}).unwrap();let mut peer=peer.unwrap();let mut world=ChainWorld::new();let monitor=async{tokio::time::timeout(Duration::from_secs(180),async{while controller.snapshot().await.active{tokio::time::sleep(Duration::from_millis(20)).await;}}).await.unwrap();controller.disconnect_all(&id).await.unwrap();};let((),(),trace)=tokio::join!(monitor,actor.unwrap().run(),chain_peer(&mut peer,&mut world,ChainFault::None,native_started,&source,&root_free));let state=controller.snapshot().await;assert_eq!(state.rows[0].results[0].kind,Kind::Completed);assert_eq!(state.rows[0].results[0].done,6);assert_eq!(state.rows[0].status,crate::batch::Status::Completed);assert_eq!(trace.writes.len(),6);assert_eq!(http.completed().0,0);}

fn chain_other_role_write(path:&Path,cycle:&str){let identity=crate::spending::identity("different-saved-account","gjx",9,"ns_300").unwrap();let mut permit=crate::receipts::Journal::new(path).reserve(&identity,crate::receipts::FreeAction::Sign,cycle,i64::from(NOW),&json!({"day":7,"status":0})).unwrap();permit.cancel_unsent().unwrap();}
#[tokio::test]async fn actchain_other_role_journal_write_during_read_failure_does_not_poison_connection_checkpoint(){let run=chain_run(json!({"do_gameplay":true,"dry_run":false,"retry_keys":["feat"]}),ChainFault::OtherRoleDbReadFail,None).await;let row=&run.batch.unwrap().results[0];assert_eq!(row.kind,Kind::Failed,"{}",row.detail);let feat=row.evidence.iter().find(|v|v["key"]=="feat").unwrap();assert_eq!(feat["readOnlyFailure"],true);assert_eq!(feat["nativeSummary"]["done"],0);assert_eq!(run.trace.writes.iter().map(|v|v.0).collect::<Vec<_>>(),[10406,20301,20301,20301,20301]);assert!(run.trace.partial.is_empty());let db=Connection::open_with_flags(&run.free,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let identity=crate::spending::identity("different-saved-account","gjx",9,"ns_300").unwrap();let other:u32=db.query_row("SELECT COUNT(*) FROM free_reward_receipts WHERE identity=? AND state='not_sent'",[identity],|r|r.get(0)).unwrap();assert_eq!(other,2);assert_eq!(chain_receipts(&run.free).iter().filter(|r|r.1=="confirmed").count(),5);}
#[tokio::test]async fn actchain_actual_partial_outbound_increments_same_connection_epoch_and_stops_finalizer(){let run=chain_run(chain_options(),ChainFault::PartialOutbound,None).await;let row=&run.batch.unwrap().results[0];assert_eq!(row.kind,Kind::Pending,"{}",row.detail);assert_eq!(run.trace.partial,[14101]);assert!(run.trace.writes.is_empty());assert!(!run.trace.commands.iter().any(|c|[10406,20300,20301].contains(c)));let(before,after)=run.partial_epoch.expect("actual partial wire entry observed");assert_eq!(after,before+1);let sign=row.evidence.iter().find(|v|v["key"]=="sign").unwrap();assert_eq!(sign["readOnlyFailure"],false);let receipts=chain_receipts(&run.free);assert_eq!(receipts.len(),1);assert_eq!(receipts[0].1,"attempted");}

fn chain_sign_receipts(path:&Path)->Vec<Value>{let db=Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let mut q=db.prepare("SELECT id,identity,task,action,cycle,day,state,before_json,after_json,created,updated FROM free_reward_receipts WHERE task='sign' ORDER BY rowid").unwrap();let rows=q.query_map([],|r|Ok(json!({"id":r.get::<_,String>(0)?,"identity":r.get::<_,String>(1)?,"task":r.get::<_,String>(2)?,"action":r.get::<_,String>(3)?,"cycle":r.get::<_,String>(4)?,"day":r.get::<_,i64>(5)?,"state":r.get::<_,String>(6)?,"before":r.get::<_,String>(7)?,"after":r.get::<_,Option<String>>(8)?,"created":r.get::<_,i64>(9)?,"updated":r.get::<_,i64>(10)?}))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();rows}

fn idle_lock(source: &Path) -> PathBuf {
    use sha2::{Digest, Sha256};
    let key = format!("{:x}", Sha256::digest(br#"[7, "ns_300"]"#));
    source.join("idle_reward_receipts").join(format!("{key}.lock"))
}

fn run_local_actchain<'a>(
    root: &'a Path, account: &'a str, world: ChainWorld, fault: ChainFault,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (crate::tasks::Batch, ChainTrace)> + 'a>> {
    run_local_actchain_from(root, account, world, fault, "settings.protected", "accounts.protected")
}

#[inline(never)]
fn run_local_actchain_from<'a>(
    root: &'a Path, account: &'a str, mut world: ChainWorld, fault: ChainFault,
    settings_leaf: &'a str, accounts_leaf: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (crate::tasks::Batch, ChainTrace)> + 'a>> {
    Box::pin(async move {
        let source = root.join("legacy");
        let saved = [
            root.join(settings_leaf),
            root.join(accounts_leaf),
            source.join("unattended.lock"),
        ];
        let before = saved.each_ref().map(|path| fs::read(path).unwrap());
        let (authority, actor, mut peer, started) =
            Box::pin(local_play_context_from(root, account, world.now, false, settings_leaf, accounts_leaf)).await;
        let (service, execution, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let free = execution.reward_admission().journal_path.clone();
        let caller = async {
            let result = service.run_prepared_tasks_after_preparation(
                vec!["actchain".into()], 7, 7, "ns_300".into(), execution,
                Some(service.operation_revision()),
            ).await;
            service.disconnect().await;
            result.unwrap()
        };
        let (batch, (), trace) = tokio::join!(
            Box::pin(caller),
            Box::pin(actor.run()),
            Box::pin(chain_peer(&mut peer, &mut world, fault, started, &source, &free)),
        );
        assert_eq!(http.completed().0, 0);
        assert_eq!(saved.each_ref().map(|path| fs::read(path).unwrap()), before);
        assert!(!source.join("task_params.json").exists());
        assert_eq!(batch.results.len(), 1);
        assert_eq!(batch.results[0].task, "actchain");
        (batch, trace)
    })
}

#[tokio::test]
async fn actchain_local_workspace_submits_daily_and_independently_confirms_four_chests() {
    let root = local_play_workspace("actchain", json!({"do_gameplay":false,"dry_run":false}));
    let (batch, trace) =
        run_local_actchain(root.path(), LOCAL_PLAY_ACCOUNTS[0], ChainWorld::new(), ChainFault::None).await;
    let row = &batch.results[0];
    assert_eq!(row.kind, Kind::Completed, "{}", row.detail);
    assert_eq!(row.done, 5);
    assert!(batch.remaining.is_empty());
    assert!(batch.stop_reason.is_none());
    assert_eq!(
        trace.writes,
        [(10406, json!({"id":90000})), (20301, json!({"activity":25})),
         (20301, json!({"activity":50})),   (20301, json!({"activity":75})),
         (20301, json!({"activity":100}))],
    );
    let finalized = row.evidence.iter().find_map(|v| v.get("finalization")).unwrap();
    assert_eq!(finalized["complete"], true);
    assert_eq!(finalized["chests"], json!([25,50,75,100]));
    let daily = finalized["daily"].as_object().unwrap();
    assert_eq!(daily.len(), 13);
    assert!(daily.values().all(|quest| quest["finish"] == 2));
    let economic = root.path().join("legacy").join("diamond_spending.sqlite3");
    if economic.exists() {
        let db = Connection::open_with_flags(economic, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let has_entries: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='entries' AND type='table')",
            [], |r| r.get(0),
        ).unwrap();
        if has_entries {
            let rows: u32 = db.query_row("SELECT COUNT(*) FROM entries", [], |r| r.get(0)).unwrap();
            assert_eq!(rows, 0);
        }
    }
    let receipts = chain_receipts(&root.path().join("free-rewards-v1.sqlite3"));
    assert_eq!(
        receipts.iter().map(|(task, state)| (task.as_str(), state.as_str())).collect::<Vec<_>>(),
        [("mainquest", "confirmed"), ("actbox", "confirmed"), ("actbox", "confirmed"),
         ("actbox", "confirmed"), ("actbox", "confirmed")],
    );
}

#[tokio::test]
async fn actchain_local_workspace_known_incomplete_allows_independent_pass_but_missing_or_unknown_stops() {
    for fault in [ChainFault::None, ChainFault::MissingDaily, ChainFault::MissingAck] {
        let root = local_play_workspace("actchain", json!({"do_gameplay":true,"dry_run":false}));
        let settings = Store::new(root.path().join("settings.protected"));
        let saved = settings.snapshot().unwrap();
        settings.inject_external_change_for_test(saved.revision.as_deref(), |document| {
            document["params"]["actchain"]["retry_keys"] = json!(["orderact"]);
        }).unwrap();
        let mut world = ChainWorld::new();
        for row in world.quests["quest_list"].as_array_mut().unwrap() {
            if [90005, 90007, 90012, 90013, 90023, 90024].contains(&row["id"].as_u64().unwrap()) {
                row["finish"] = json!(0);
            }
        }
        let (batch, trace) = run_local_actchain(root.path(), LOCAL_PLAY_ACCOUNTS[0], world, fault).await;
        let row = &batch.results[0];
        let tail = row.evidence.iter().find(|fact| fact["key"] == "orderact");
        let pass_read = trace.commands.iter().position(|&cmd| cmd == 10924);
        let final_state = row.evidence.iter().find_map(|fact| fact.get("finalization"));
        let receipts = chain_receipts(&root.path().join("free-rewards-v1.sqlite3"));
        if fault == ChainFault::MissingAck {
            assert_eq!(row.kind, Kind::Pending, "{}", row.detail);
            assert!(crate::history::Verification::from_summary(row).unwrap().write_result_unknown);
            assert_eq!(row.done, 0);
            assert_eq!(trace.writes, [(10406, json!({"id":90000}))]);
            assert_eq!(trace.commands.last(), Some(&10406));
            assert_eq!(receipts, [("mainquest".into(), "attempted".into())]);
            assert!(final_state.is_none());
            assert!(tail.is_none() && pass_read.is_none());
            continue;
        }

        assert_eq!(trace.writes, [
            (10406, json!({"id":90000})), (20301, json!({"activity":25})),
            (20301, json!({"activity":50})),
        ]);
        assert_eq!(row.done, 3);
        assert!(crate::history::Verification::from_summary(row).is_none());
        assert_eq!(receipts, [
            ("mainquest".into(), "confirmed".into()), ("actbox".into(), "confirmed".into()),
            ("actbox".into(), "confirmed".into()),
        ]);
        let final_state = final_state.unwrap();
        assert_eq!(final_state["complete"], false);
        assert_eq!(final_state["chests"], json!([25,50]));
        if fault == ChainFault::MissingDaily {
            assert_ne!(row.kind, Kind::Completed);
            assert_eq!(final_state["missing"], json!([90025]));
            assert!(tail.is_none() && pass_read.is_none());
        } else {
            assert_eq!(row.kind, Kind::Deferred, "{}", row.detail);
            assert_eq!(final_state["missing"], json!([]));
            assert_eq!(final_state["pending"].as_array().unwrap().len(), 6);
            let tail = tail.unwrap_or_else(|| panic!("missing independent pass: {}", row.detail));
            assert_eq!(tail["phase"], "daily_rewards");
            assert_eq!(tail["summary"]["kind"], "ready");
            assert_eq!(tail["summary"]["evidence"][0]["icons"], json!({"act_list":[]}));
            assert!(pass_read.unwrap() > trace.commands.iter().rposition(|&cmd| cmd == 20300).unwrap());
        }
    }
}

#[tokio::test]
async fn actchain_local_workspace_preview_only_reads_initial_daily() {
    let root = local_play_workspace("actchain", json!({"do_gameplay":true,"dry_run":true}));
    let (batch, trace) =
        run_local_actchain(root.path(), LOCAL_PLAY_ACCOUNTS[0], ChainWorld::new(), ChainFault::None).await;
    assert_eq!(batch.results[0].kind, Kind::Queried, "{}", batch.results[0].detail);
    assert_eq!(batch.results[0].done, 0);
    assert_eq!(trace.commands.iter().filter(|&&cmd| cmd == 10400).count(), 1);
    assert!(trace.commands.iter().all(|cmd| [1199, 10300, 10400].contains(cmd)));
    assert!(trace.writes.is_empty());
    assert!(!root.path().join("free-rewards-v1.sqlite3").exists());
    assert!(!root.path().join("legacy").join("diamond_spending.sqlite3").exists());
}

#[tokio::test]
async fn actchain_local_workspace_does_not_recreate_owner_lock_removed_after_preparation() {
    let root = local_play_workspace("actchain", json!({"do_gameplay":false,"dry_run":false}));
    let source = root.path().join("legacy");
    let lock = source.join("unattended.lock");
    let free = root.path().join("free-rewards-v1.sqlite3");
    let (authority, actor, mut peer, started) = Box::pin(local_play_context_for(
        root.path(), LOCAL_PLAY_ACCOUNTS[0], NOW, false,
    )).await;
    let (service, execution, _) = authority.arena315_into_service().await;
    fs::remove_file(&lock).unwrap();
    let mut world = ChainWorld::new();
    let caller = async {
        let result = service.run_prepared_tasks_after_preparation(
            vec!["actchain".into()], 7, 7, "ns_300".into(), execution,
            Some(service.operation_revision()),
        ).await;
        service.disconnect().await;
        result
    };
    let (result, (), trace) = tokio::join!(
        Box::pin(caller), Box::pin(actor.run()),
        Box::pin(chain_peer(&mut peer, &mut world, ChainFault::None, started, &source, &free)),
    );
    assert!(result.is_err());
    assert!(trace.commands.is_empty());
    assert!(!lock.exists());
    assert!(!free.exists());
    assert!(!source.join("task_params.json").exists());
}

#[tokio::test]
async fn actchain_local_workspace_unknown_submission_blocks_following_chests_and_same_role_replay() {
    let root = local_play_workspace("actchain", json!({"do_gameplay":false,"dry_run":false}));
    let free = root.path().join("free-rewards-v1.sqlite3");
    let (first, trace) =
        run_local_actchain(root.path(), LOCAL_PLAY_ACCOUNTS[0], ChainWorld::new(), ChainFault::MissingAck).await;
    assert_eq!(first.results[0].kind, Kind::Pending, "{}", first.results[0].detail);
    assert_eq!(trace.writes, [(10406, json!({"id":90000}))]);
    assert_eq!(chain_receipts(&free), [("mainquest".into(), "attempted".into())]);
    let saved = fs::read(&free).unwrap();

    let next_day = ChainWorld { now: NOW + 86400, ..ChainWorld::new() };
    let (again, trace) =
        run_local_actchain(root.path(), LOCAL_PLAY_ACCOUNTS[1], next_day, ChainFault::None).await;
    assert_eq!(again.results[0].kind, Kind::Failed, "{}", again.results[0].detail);
    assert_eq!(again.results[0].done, 0);
    assert!(trace.writes.is_empty());
    assert_eq!(chain_receipts(&free), [("mainquest".into(), "attempted".into())]);
    assert_eq!(fs::read(&free).unwrap(), saved);
}

#[tokio::test]
async fn actchain_local_workspace_transfer_preserves_confirmed_and_unknown_chests() {
    const SETTINGS: &str = "settings-v1.protected";
    const ACCOUNTS: &str = "accounts-v1.json";
    const FREE: &str = "free-rewards-v1.sqlite3";
    const HISTORY: &str = "run-history-v1.sqlite3";
    const PASSWORD: &str = "synthetic-actchain-transfer";
    let root = tempfile::tempdir().unwrap();
    let settings = Store::new(root.path().join(SETTINGS));
    let accounts = AccountStore::new(root.path().join(ACCOUNTS));
    save_local_play(&settings, &accounts, "actchain", json!({"do_gameplay":false,"dry_run":false}));
    let (before, trace) = run_local_actchain_from(
        root.path(), LOCAL_PLAY_ACCOUNTS[0], ChainWorld::new(), ChainFault::MissingThirdChestAck,
        SETTINGS, ACCOUNTS,
    ).await;
    assert_eq!(before.results[0].kind, Kind::Pending, "{}", before.results[0].detail);
    assert_eq!(before.results[0].done, 3, "{:?}", before.results[0]);
    assert_eq!(trace.writes, [
        (10406, json!({"id":90000})), (20301, json!({"activity":25})),
        (20301, json!({"activity":50})), (20301, json!({"activity":75})),
    ]);
    assert_eq!(trace.commands.last(), Some(&20301));
    let path = root.path().join(FREE);
    let receipt_bytes = fs::read(&path).unwrap();
    let receipt_rows = chain_receipts(&path);
    assert_eq!(
        receipt_rows.iter().map(|(task, state)| (task.as_str(), state.as_str())).collect::<Vec<_>>(),
        [("mainquest", "confirmed"), ("actbox", "confirmed"), ("actbox", "confirmed"), ("actbox", "attempted")],
    );
    let original_params = settings.snapshot().unwrap().params;
    let original_accounts = serde_json::to_value(accounts.snapshot().unwrap().accounts).unwrap();

    let mut sealed = Vec::new();
    let transfer = crate::migration::export(root.path(), PASSWORD, |bytes| {
        sealed.extend_from_slice(bytes);
        Ok(())
    }).unwrap();
    assert_eq!(transfer.accounts, 2);
    assert!(transfer.original_device_must_remain_stopped);
    let device = tempfile::tempdir().unwrap();
    assert!(crate::migration::import(device.path(), &sealed, PASSWORD).unwrap().generation_changed);
    let active = crate::migration::generation::folder(device.path()).unwrap();
    let imported = active.join(FREE);
    assert_eq!(Store::new(active.join(SETTINGS)).snapshot().unwrap().params, original_params);
    assert_eq!(
        serde_json::to_value(AccountStore::new(active.join(ACCOUNTS)).snapshot().unwrap().accounts).unwrap(),
        original_accounts,
    );
    assert_eq!(fs::read(&imported).unwrap(), receipt_bytes);
    let history = crate::history::Store::new(&active.join(HISTORY))
        .list(&crate::history::Query { limit: 2, ..Default::default() }).unwrap();
    assert_eq!(history.rows.len(), 1);
    assert_eq!(Some(history.rows[0].id.as_str()), before.history_id.as_deref());
    assert_eq!(history.rows[0].results[0].kind, Kind::Pending);
    assert_eq!(history.rows[0].results[0].done, 3);
    assert_eq!(history.rows[0].verification.len(), 1);
    let verification = &history.rows[0].verification[0];
    assert_eq!(verification.task, "actchain");
    assert!(verification.write_result_unknown);
    assert!(!verification.mirror_finalization_pending);

    let mut next = ChainWorld { now: NOW + 86400, ..ChainWorld::new() };
    next.chests = vec![25,50,75];
    let (after, trace) = run_local_actchain_from(
        &active, LOCAL_PLAY_ACCOUNTS[1], next, ChainFault::None, SETTINGS, ACCOUNTS,
    ).await;
    assert_ne!(after.results[0].kind, Kind::Completed, "{}", after.results[0].detail);
    assert_eq!(after.results[0].done, 0);
    assert!(trace.writes.is_empty());
    assert_eq!(chain_receipts(&imported), receipt_rows);
    assert_eq!(fs::read(imported).unwrap(), receipt_bytes);
    assert_eq!(fs::read(path).unwrap(), receipt_bytes);
}

#[tokio::test]
async fn actchain_local_workspace_idle_keeps_legacy_lock_until_definite_settlement() {
    for fault in [ChainFault::None, ChainFault::MissingAck] {
        let root = local_play_workspace("actchain", json!({"do_gameplay":true,"dry_run":false}));
        let settings = Store::new(root.path().join("settings.protected"));
        let saved = settings.snapshot().unwrap();
        settings.inject_external_change_for_test(saved.revision.as_deref(), |document| {
            document["params"]["actchain"]["retry_keys"] = json!(["hangji"]);
        }).unwrap();
        let lock = idle_lock(&root.path().join("legacy"));
        let free = root.path().join("free-rewards-v1.sqlite3");
        assert!(!lock.exists());
        let (batch, trace) = run_local_actchain(
            root.path(), LOCAL_PLAY_ACCOUNTS[0], ChainWorld::with_idle(NOW), fault,
        ).await;
        let row = &batch.results[0];
        let writes = trace.writes.iter().map(|(cmd, _)| *cmd).collect::<Vec<_>>();
        let receipts = chain_receipts(&free);
        if fault == ChainFault::None {
            assert_eq!(row.kind, Kind::Completed, "{}", row.detail);
            assert_eq!(row.done, 6);
            assert_eq!(writes, [13018,10406,20301,20301,20301,20301]);
            assert_eq!(receipts[0], ("hangji".into(), "confirmed".into()));
            assert!(!lock.exists());
            let idle = row.evidence.iter().find(|fact| fact["key"] == "hangji").unwrap();
            let actions = idle["nativeSummary"]["evidence"].as_array().unwrap();
            assert!(actions.iter().any(|fact| fact["command"] == 13018
                && fact["receiptConfirmed"] == true && fact["credit"]["energyCreditVerified"] == true));
        } else {
            assert_eq!(row.kind, Kind::Pending, "{}", row.detail);
            assert_eq!(row.done, 0);
            assert_eq!(writes, [13018]);
            assert_eq!(receipts, [("hangji".into(), "attempted".into())]);
            let lock_bytes = fs::read(&lock).unwrap();
            let (again, trace) = run_local_actchain(
                root.path(), LOCAL_PLAY_ACCOUNTS[1], ChainWorld::with_idle(NOW + 86400), ChainFault::None,
            ).await;
            assert_eq!(again.results[0].kind, Kind::Failed, "{}", again.results[0].detail);
            assert!(!trace.commands.contains(&13017));
            assert!(!trace.writes.iter().any(|(cmd, _)| *cmd == 13018));
            assert_eq!(chain_receipts(&free).into_iter().filter(|(task, _)| task == "hangji").collect::<Vec<_>>(),
                [("hangji".into(), "attempted".into())]);
            assert_eq!(fs::read(lock).unwrap(), lock_bytes);
        }
    }
}

#[tokio::test]
async fn actchain_local_workspace_dispatch_and_quickbattle_use_saved_limits_and_keep_known_prefix() {
    for fault in [ChainFault::None, ChainFault::MissingDispatchAck] {
        let root = local_play_workspace("actchain", json!({"do_gameplay":true,"dry_run":false}));
        let settings = Store::new(root.path().join("settings.protected"));
        let mut saved = settings.snapshot().unwrap();
        for (task, options) in [
            ("fastcombat", json!({"times":1,"buy_50":true})),
            ("dispatch", json!({"max_orders":2,"claim_first":false,"auto_refresh":false,"dry_run":false})),
            ("hangji", json!({"dry_run":true})),
        ] {
            saved = settings.save_task(saved.revision.as_deref(), task, options).unwrap();
        }
        // These retained options predate the settings editor.
        settings.inject_external_change_for_test(saved.revision.as_deref(), |document| {
            document["params"]["actchain"]["retry_keys"] = json!(["hangji","dispatch","fastcombat"]);
            document["params"]["hangji"]["idle_headroom"] = json!(137);
        }).unwrap();
        let (batch, trace) =
            run_local_actchain(root.path(), LOCAL_PLAY_ACCOUNTS[0], ChainWorld::with_gameplay(), fault).await;
        let row = &batch.results[0];
        let writes = trace.writes.iter().map(|(cmd, _)| *cmd).collect::<Vec<_>>();
        let evidence = |key: &str| row.evidence.iter().find(|fact| fact["key"] == key)
            .unwrap_or_else(|| panic!("missing {key}: {} ({writes:?})", row.detail));
        assert_eq!(evidence("fastcombat")["nativeSummary"]["done"], 1, "{}", row.detail);
        assert_eq!(evidence("fastcombat")["nativeSummary"]["kind"], "completed");

        let quick = Connection::open_with_flags(
            root.path().join("legacy").join("diamond_spending.sqlite3"), OpenFlags::SQLITE_OPEN_READ_ONLY,
        ).unwrap();
        let state: String = quick.query_row("SELECT state FROM quickbattle_actions", [], |r| r.get(0)).unwrap();
        assert_eq!(state, "confirmed");
        let free = root.path().join("free-rewards-v1.sqlite3");
        let dispatch = Connection::open_with_flags(&free, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let state: String = dispatch.query_row(
            "SELECT state FROM dispatch_claim_receipts_v1", [], |r| r.get(0),
        ).unwrap_or_else(|reason| panic!("{reason}: {} ({writes:?}) {:?}", row.detail, row.evidence));

        if fault == ChainFault::MissingDispatchAck {
            assert_eq!(row.kind, Kind::Pending, "{}", row.detail);
            assert_eq!(row.done, 1);
            assert_eq!(writes, [13004,23802]);
            assert!(!row.evidence.iter().any(|v| v["key"] == "hangji" || v["phase"] == "daily_finalization"));
            assert!(chain_receipts(&free).is_empty());
            assert_eq!(state, "attempted");
            continue;
        }
        assert_eq!(row.kind, Kind::Completed, "{}: {:?}", row.detail, row.evidence);
        assert_eq!(row.done, 8);
        assert_eq!(writes, [13004,23802,10406,10406,20301,20301,20301,20301]);
        assert_eq!(state, "confirmed");
        assert_eq!(evidence("dispatch")["nativeSummary"]["done"], 1);
        assert_eq!(evidence("hangji")["nativeSummary"]["done"], 0);
        let facts = evidence("dispatch")["nativeSummary"]["evidence"].as_array().unwrap();
        let plan = facts.iter().find_map(|fact| fact.get("savedPlan")).unwrap();
        assert_eq!(plan["entry"], "Daily");
        assert_eq!(plan["row"], Value::Null);
        assert_eq!(plan["options"]["maximum"], 2);
        assert_eq!(plan["remaining"]["assignments"], 1);
        assert_eq!(plan["options"]["idle_headroom"], 137);
        let final_state = row.evidence.iter().find_map(|v| v.get("finalization")).unwrap();
        assert_eq!(final_state["daily"]["90020"]["finish"], 2);
        assert_eq!(final_state["complete"], true);
    }
}

#[tokio::test]
async fn actchain_local_workspace_sign_mail_and_finalization_keep_order_and_unknown_receipts() {
    for fault in [ChainFault::None, ChainFault::MissingMailAck] {
        let root = local_play_workspace("actchain", json!({"do_gameplay":true,"dry_run":false}));
        let settings = Store::new(root.path().join("settings.protected"));
        let mut saved = settings.snapshot().unwrap();
        for key in ["sign", "mail"] {
            saved = settings.save_task(saved.revision.as_deref(), key, json!({"dry_run":false}))
                .unwrap();
        }
        settings.inject_external_change_for_test(saved.revision.as_deref(), |document| {
            document["params"]["actchain"]["retry_keys"] = json!(["mail","sign"]);
        }).unwrap();

        let world = ChainWorld { mail_claimed: Some(false), ..ChainWorld::new() };
        let (batch, trace) = run_local_actchain(root.path(), LOCAL_PLAY_ACCOUNTS[0], world, fault).await;
        let row = &batch.results[0];
        let writes = trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>();
        let history = crate::history::Store::new(&root.path().join("run-history-v1.sqlite3"))
            .list(&crate::history::Query { limit: 1, ..Default::default() }).unwrap();
        let record = &history.rows[0];
        assert_eq!(Some(record.id.as_str()), batch.history_id.as_deref());
        assert_eq!(record.results[0].done, row.done);
        assert_eq!(record.results[0].kind, row.kind);
        let child = |key: &str| row.evidence.iter().find(|fact| fact["key"] == key)
            .unwrap_or_else(|| panic!("missing {key}: {} ({writes:?})", row.detail));
        assert_eq!(child("sign")["nativeSummary"]["done"], 1);
        assert_eq!(child("sign")["nativeSummary"]["kind"], "completed");
        let journal = root.path().join("free-rewards-v1.sqlite3");
        assert_eq!(chain_sign_receipts(&journal)[0]["state"], "confirmed");
        let receipts = chain_receipts(&journal);
        if fault == ChainFault::MissingMailAck {
            assert_eq!(row.kind, Kind::Pending, "{}", row.detail);
            assert_eq!(row.done, 1);
            assert_eq!(writes, [14101,10802]);
            assert!(!trace.commands.contains(&20300));
            assert!(!row.evidence.iter().any(|fact| fact["phase"] == "daily_finalization"));
            assert_eq!(child("mail")["unknownWrite"], true);
            assert_eq!(receipts, [("sign".into(), "confirmed".into()), ("mail".into(), "attempted".into())]);
            assert_eq!(record.verification.len(), 1);
            assert_eq!(record.verification[0].task, "actchain");
            assert!(record.verification[0].write_result_unknown);

            let next = ChainWorld {
                now: NOW + 86400, signed: true, mail_claimed: Some(false), ..ChainWorld::new()
            };
            let (_, trace) =
                run_local_actchain(root.path(), LOCAL_PLAY_ACCOUNTS[1], next, ChainFault::None).await;
            assert!(!trace.writes.iter().any(|(command, _)| *command == 10802));
            assert_eq!(chain_receipts(&journal).into_iter().filter(|(task, _)| task == "mail")
                .collect::<Vec<_>>(), [("mail".into(), "attempted".into())]);
        } else {
            assert_eq!(row.kind, Kind::Completed, "{}", row.detail);
            assert_eq!(row.done, 7);
            assert_eq!(child("mail")["nativeSummary"]["done"], 1);
            assert_eq!(child("mail")["nativeSummary"]["kind"], "completed");
            assert_eq!(writes, [14101,10802,10406,20301,20301,20301,20301]);
            assert_eq!(receipts.len(), 7);
            assert!(receipts.iter().all(|(_, state)| state == "confirmed"));
            assert!(record.verification.is_empty());
        }
    }
}
