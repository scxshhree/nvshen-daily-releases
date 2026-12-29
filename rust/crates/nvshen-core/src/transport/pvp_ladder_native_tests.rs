//! Exact original ladder peer through public prepared PVP wrapper.
use super::*;
async fn pvp_ladder_peer(peer:&mut TcpStream,world:&mut LadderWorld,fault:LadderFault,started:Instant,source:&Path)->LadderTrace{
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
            10500..=10503=>frame(command,json!({"volume":1000,"open_times":0,"item_list":[]})),
            24312=>frame(command,json!({"code":u8::from(fault!=LadderFault::Closed)})),
            24300=>frame(command,json!({"rank":world.rank,"best_rank":50,"can_combat_num":world.can,"buy_combat_num":0,"ref_time":0,"combat_time":world.now as i32-100})),
            24301=>{let mut target=world.target();if fault==LadderFault::Blocked{target["name"]=json!("demo_user");}frame(command,json!({"type":u8::from(fault==LadderFault::PartialPool),"f_list":[target]}))},
            20060=>{assert_eq!(values,json!({"combat_type":18}));let mut reply=frame(command,json!({"combat_type":18,"type":u8::from(world.resume)}));if world.resume&&fault!=LadderFault::MissingResume{reply.extend(world.initialization(20013,fault));}reply},
            24308|24309=>frame(command,json!({"rank_list":[]})),12900=>frame(command,values.clone()),_=>panic!("unexpected ladder command {command}"),};
        if peer.write_all(&reply).await.is_err(){break;}
    }trace
}
struct PvpLadderRun{result:Result<crate::tasks::Batch,String>,trace:LadderTrace,source:PathBuf,free:PathBuf,_seed:Option<tempfile::TempDir>,_root:tempfile::TempDir}
#[inline(never)]fn pvp_ladder_run(mut world:LadderWorld,fault:LadderFault,shared:Option<(PathBuf,PathBuf)>)->std::pin::Pin<Box<dyn std::future::Future<Output=PvpLadderRun>>>{Box::pin(async move{
 let options=json!({"fight":true,"dry_run":false,"only":["ladder"],"show_rank":false,"opaque":{"off":false,"zero":0,"null":null}});let params=json!({"arena":options235(0),"pvp":options,"crossladder":{"times":20,"dry_run":true,"opaque":{"off":false,"zero":0}}});let seed=shared.is_none().then(||tempfile::tempdir().unwrap());let shared=shared.or_else(||{let root=seed.as_ref().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&params).unwrap()).unwrap();
 // Preserve the original standalone ladder fixture's captured own-role list.
 // The real whitelist refuses to select anyone until that list is known.
 fs::write(source.join("all_roles.json"),serde_json::to_vec(&json!({"owned":{"roles":[{"rid":7,"srv":"ns_300","name":"Fixture"},{"rid":9,"srv":"ns_300","name":"OtherFixture"}]}})).unwrap()).unwrap();
 fs::write(source.join("unattended.lock"),b"").unwrap();Some((source,root.path().join("free-rewards-v1.sqlite3")))});let alias=if seed.is_some(){"recruit71"}else{"pvp-ladder-alias"};let fixture=fixture_as(params,world.rid,world.now,shared,alias).await;let original=fs::read(fixture.source.join("task_params.json")).unwrap();let protected=fs::read(fixture.root.path().join("settings.protected")).unwrap();let Fixture{root,source,authority,actor,peer,native_started,..}=fixture;let(service,execution,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(1);let free=execution.reward_admission().journal_path.clone();let mut peer=peer.unwrap();let rid=world.rid;let call=async{let result=service.run_prepared_tasks(vec!["pvp".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;result};let(result,(),trace)=tokio::join!(Box::pin(call),Box::pin(actor.unwrap().run()),Box::pin(pvp_ladder_peer(&mut peer,&mut world,fault,native_started,&source)));if result.as_ref().is_ok_and(|batch|batch.results.iter().any(|row|matches!(row.kind,Kind::Failed|Kind::Pending))){eprintln!("[pvp-ladder-current] fault={fault:?} commands={:?} writes={} evidence={:?}",trace.commands,trace.writes.len(),result.as_ref().map(|b|&b.results));}let(remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),3);assert_eq!(requests[0],requests[2]);assert_ne!(requests[0],requests[1]);assert_eq!(fs::read(source.join("task_params.json")).unwrap(),original);assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),protected);PvpLadderRun{result,trace,source,free,_seed:seed,_root:root}
})}
#[tokio::test]async fn pvp_complete_original_ladder_one_fight_overrides_only_effective_child_limits_and_completes_same_journal(){let run=pvp_ladder_run(LadderWorld::new(),LadderFault::None,None).await;let batch=run.result.unwrap();let row=&batch.results[0];assert_eq!(row.task,"pvp");assert_eq!(row.kind,Kind::Completed,"{}",row.detail);assert_eq!(row.done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(ladder_states(&ladder_rows(&run.source.join("diamond_spending.sqlite3"))),["complete"]);let raw=serde_json::from_str::<Value>(&ladder_rows(&run.source.join("diamond_spending.sqlite3"))[0].1).unwrap();assert_eq!(raw["before"]["options"]["times"],1);assert_eq!(raw["before"]["options"]["__pvpDelegation"]["savedChild"]["times"],20);assert_eq!(raw["before"]["options"]["__pvpDelegation"]["savedChild"]["dry_run"],true);assert!(!run.trace.commands.iter().any(|c|[24304,24305,24306,24315,12900,24308,24309].contains(c)));}
#[tokio::test]async fn pvp_complete_ladder_unknown_same_role_alias_next_day_keeps_exact_original_journal_and_never_replays(){let first=pvp_ladder_run(LadderWorld::new(),LadderFault::MissingAck,None).await;let rows=ladder_rows(&first.source.join("diamond_spending.sqlite3"));assert_eq!(first.trace.writes.len(),1);let mut world=LadderWorld::new();world.now+=86400;let again=pvp_ladder_run(world,LadderFault::None,Some((first.source.clone(),first.free.clone()))).await;assert!(again.trace.writes.is_empty());assert_eq!(ladder_rows(&first.source.join("diamond_spending.sqlite3")),rows);}
