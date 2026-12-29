//! Real prepared group entry, saved Store/AccountGuard, same TCP Actor and SQLite.
use super::*;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum GroupFault{None,Source,Day,IncompleteCatalog,Completed,CompletedStrict,Festival,MazeStale,MazePortal,MazeChest,MazeClosed,MazeBaseChanged,MazeTeamChanged,MazePending,CancelledPreparation}

fn maze_checked_case(fault: GroupFault) -> bool {
    matches!(fault, GroupFault::Completed | GroupFault::CompletedStrict | GroupFault::MazeStale | GroupFault::MazePortal
        | GroupFault::MazeChest | GroupFault::MazeClosed | GroupFault::MazeBaseChanged
        | GroupFault::MazeTeamChanged | GroupFault::MazePending)
}
async fn group_peer(peer:&mut TcpStream,world:&mut World,fault:Fault,started:Instant,source:&Path,extra:GroupFault)->Trace{
    let mut trace=Trace::default();loop{
        let mut head=[0;4];if tokio::time::timeout(Duration::from_secs(150),peer.read_exact(&mut head)).await.expect("native composite fixture watchdog").is_err(){break;}
        let length=u32::from_be_bytes(head)as usize;assert!((2..16*1024*1024).contains(&length));let mut bytes=vec![0;length];let mut have=0;
        while have<length{match peer.read(&mut bytes[have..]).await{Ok(0)|Err(_)=>break,Ok(count)=>have+=count,}}
        if have<2{
            if let Some(expected)=world.expected_empty_partial {
                // A no-body 14101 frame is only six bytes. Its real partial
                // write has the full length header and ONE opcode byte, so
                // it cannot be decoded as a complete command. Compare every
                // received TCP byte with the selected attempt's exact prefix;
                // record only the partial attempt, never a complete write.
                let body=Codec::bundled().unwrap().encode(expected,&json!({})).unwrap();
                assert!(body.is_empty());let full=crate::codec::frame(expected,&body).unwrap();
                let mut received=head.to_vec();received.extend_from_slice(&bytes[..have]);
                assert_eq!(received,full[..full.len()-1]);trace.partial.push(expected);
            }
            break;
        }let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if have<length{trace.partial.push(command);break;}if command==1197{continue;}
        let values=decoded(&Request111{command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)});trace.commands.push(command);
        if post_credit_clock::peer_step(peer,world,command,&values,started,trace.commands.len()).await{continue;}
        let mutation=matches!(command,16604|29204|29212|30117|29392|29399|29397|29368|29302|29303|30402|30417|24812|13018|30112|29333);
        if world.used&&matches!(fault,Fault::IdleCrossWindow10504|Fault::IdleCrossWindow10505)&&!world.window_cut&&command==13017{
            let selected=if fault==Fault::IdleCrossWindow10504{10500}else{10501};world.window_cut=true;
            world.late_supplement=Some((if selected==10500{10504}else{10505},world.bags[&selected].clone()));
            let mut bytes=frame(13017,world.pages[&13017].clone());bytes.extend(frame(selected,json!({"volume":1000,"open_times":0,"item_list":[]})));
            bytes.extend(frame(1199,json!({"time":world.now+started.elapsed().as_secs()as u32})));bytes.extend(frame(10924,json!({"act_list":[]})));
            peer.write_all(&bytes).await.unwrap();continue;
        }
        if world.used&&matches!(fault,Fault::CrossWindow10504|Fault::CrossWindow10505)&&!world.window_cut&&command==16603{
            let selected=if fault==Fault::CrossWindow10504{10500}else{10501};
            {world.window_cut=true;world.late_supplement=Some((if selected==10500{10504}else{10505},world.bags[&selected].clone()));
                let mut bytes=frame(command,world.pages[&command].clone());
                bytes.extend(frame(selected,json!({"volume":1000,"open_times":0,"item_list":[]})));
                bytes.extend(frame(1199,json!({"time":world.now+started.elapsed().as_secs()as u32})));bytes.extend(frame(10924,json!({"act_list":[]})));
                peer.write_all(&bytes).await.unwrap();continue;
            }
        }
        // A separate real subsequent request is proof that the prior Actor
        // read already completed its original quiet window.
        let deliver_late=match fault{Fault::IdleCrossWindow10504=>command==10501,Fault::IdleCrossWindow10505=>command==10500,_=>true};
        if deliver_late{if let Some((supplement,items))=world.late_supplement.take(){let bytes=frame(supplement,json!({"item_list":items}));peer.write_all(&bytes).await.unwrap();}}
        if matches!(fault,Fault::SameWindow10504|Fault::SameWindow10505)&&command==if fault==Fault::SameWindow10504{10500}else{10501}{
            let supplement=if command==10500{10504}else{10505};let mut bytes=frame(command,json!({"volume":1000,"open_times":0,"item_list":[]}));bytes.extend(frame(supplement,json!({"item_list":world.bags[&command]})));peer.write_all(&bytes).await.unwrap();continue;
        }
        let mut reply=if mutation{
            trace.writes.push((command,values.clone()));if fault==Fault::MissingAck||fault==Fault::MissingGiftAck&&command==30417{world.writes+=1;continue;}
            if fault==Fault::Reject{native(command,json!({"code":0,"flag":0,"gift_id":values["gift_id"],"msg":"rejected"}))}else{world.apply(command,&values,fault);native(command,json!({"code":1,"flag":1,"gift_id":values["gift_id"],"msg":"accepted"}))}
        }else{match command{
            10945=>{trace.writes.push((10945,values.clone()));if fault==Fault::MissingAck{continue;}native(10945,json!({"code":1,"msg":"accepted"}))},
            14100=>native(14100,json!({"day":7+u32::from(world.used),"status":u8::from(world.used)})),
            14101=>{trace.writes.push((14101,values.clone()));if fault==Fault::MissingAck{continue;}world.used=true;native(14101,json!({"code":1,"day":8,"status":1}))},
            1199=>native(1199,json!({"time":world.now+started.elapsed().as_secs()as u32})),16601=>native(16601,json!({"holiday_list":world.events})),
            16602=>native(16602,json!({"holiday_list":world.events.iter().map(|row|json!({"bid":row["bid"],"can_get_num":1})).collect::<Vec<_>>()})),
            16605=>native(16605,json!({"status":values["bid_list"].as_array().unwrap().iter().map(|row|json!({"bid":row["bid"],"code":1,"end_time":if world.tag=="honor"{0}else{world.now+3600}})).collect::<Vec<_>>()})),
            10300=>{let group_probe=trace.commands.iter().filter(|cmd|**cmd==10300).count()==1
                ||!trace.commands.contains(&16602);let mut bytes=if world.tag=="battlepass"&&!group_probe{Vec::new()}else{frame(10301,world.role.clone())};bytes.extend(frame(10302,world.wallet.clone()));
                if world.used&&fault==Fault::FinalCollectionGoldTail{bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":9999}]})));bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":world.wallet["gold"]}]})));trace.final_collection_tails.push(vec![10301,10302,10305,10305]);}
                if world.used&&fault==Fault::FinalCollectionBenignTail{bytes.extend(frame(10924,json!({"act_list":[]})));trace.final_collection_tails.push(vec![10301,10302,10924]);}
                if peer.write_all(&bytes).await.is_err(){break;}continue;},
            10500 if world.bags[&10500].len()>128=>{
                let mut bytes=frame(10500,native(10500,json!({"volume":1000,"open_times":0,"item_list":[]})));
                for row in &world.bags[&10500]{bytes.extend(frame(10504,native(10504,json!({"item_list":[row]}))));}
                if peer.write_all(&bytes).await.is_err(){break;}continue;
            },
            10500..=10503=>native(command,json!({"volume":1000,"open_times":0,"item_list":world.bags[&command]})),
            10924=>native(10924,json!({"act_list":[{"id":621,"status":1}]})),
            16603 if fault==Fault::AbsentGeneric=>continue,
            query=>world.pages.get(&query).unwrap_or_else(||panic!("unexpected {query} in {}",world.tag)).clone(),
        }};
        if mutation&&fault==Fault::Reject{reply[if command==29333{"flag"}else{"code"}]=json!(0);}
        if mutation&&command==24812{reply["id"]=values["id"].clone();}
        if mutation&&extra==GroupFault::Source{equal_replace(&source.join("task_params.json"));}
        if mutation&&extra==GroupFault::Day{world.now+=86400;}
        if extra==GroupFault::MazeBaseChanged&&command==20600&&trace.commands.iter().filter(|cmd|**cmd==20600).count()==2 {
            reply["pass_num"]=json!(1);
        }
        if extra==GroupFault::MazeTeamChanged&&command==20604&&trace.commands.iter().filter(|cmd|**cmd==20604).count()==2 {
            reply["combat_num"]=json!(1);
        }
        if extra==GroupFault::IncompleteCatalog&&command==16605 {
            reply["status"]=json!([]);
        }
        let mut bytes=frame(command,reply);
        if command==24812 && world.tag=="festival" && world.used && fault==Fault::None {
            bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":world.wallet["gold"]}]})));
        }
        if mutation&&fault==Fault::DuplicateAck{bytes.extend(bytes.clone());}
        if mutation{
            let dropped=match fault{Fault::Bag1DropReturn=>Some(10500),Fault::Bag3DropReturn=>Some(10501),Fault::Bag4DropReturn=>Some(10502),Fault::Bag5DropReturn=>Some(10503),_=>None};
            if let Some(command)=dropped{
                bytes.extend(frame(command,json!({"volume":1000,"open_times":0,"item_list":[]})));
                bytes.extend(frame(command,json!({"volume":1000,"open_times":0,"item_list":world.bags[&command]})));
            }
            if fault==Fault::HolidayDropReturn{
                bytes.extend(frame(10350,json!({"holiday_assets":[]})));
                bytes.extend(frame(10350,json!({"holiday_assets":[{"id":700001,"val":100}]})));
            }
            if fault==Fault::VolumeDropReturn{
                bytes.extend(frame(10500,json!({"volume":999,"open_times":0,"item_list":world.bags[&10500]})));
                bytes.extend(frame(10500,json!({"volume":1000,"open_times":0,"item_list":world.bags[&10500]})));
            }
            if fault==Fault::New10512Reward{
                let storage=match world.reward_storage{10500=>1,10501=>3,10502=>4,10503=>5,_=>panic!("unknown reward storage")};
                let pushed=world.bags[&world.reward_storage].iter().map(|item|{let mut row=item.clone();row["storage"]=json!(storage);row}).collect::<Vec<_>>();
                bytes.extend(frame(10512,native(10512,json!({"item_list":pushed}))));
            }
            if fault==Fault::RepeatedFullBag{for _ in 0..2{bytes.extend(frame(10500,json!({"volume":1000,"open_times":0,"item_list":world.bags[&10500]})));}}
        }

        if mutation&&fault==Fault::GoldDip{bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":9999}]})));bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":world.wallet["gold"]}]})));}
        if mutation&&fault==Fault::ForeignRole{let mut role=world.role.clone();role["rid"]=json!(99);bytes.extend(frame(10301,role));}
        if !mutation&&command==16603&&fault==Fault::PartialReply{let _=peer.write_all(&bytes[..bytes.len()-1]).await;continue;}
        if peer.write_all(&bytes).await.is_err(){break;}
    }trace
}
struct GroupResult{result:Result<crate::tasks::Batch,String>,trace:Trace,root:tempfile::TempDir,source:PathBuf,free:PathBuf,_seed:Option<tempfile::TempDir>}
#[inline(never)]fn group_run(mut world:World,key:&'static str,raw:Value,fault:Fault,extra:GroupFault,shared:Option<(PathBuf,PathBuf)>,two_day:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=GroupResult>>>{Box::pin(async move{
 let mut saved=params("none",false);saved[key]=raw;saved["interstellar"]=json!({"floors":0,"dry_run":false,"do_fight":false,"opaque":{"false":false,"zero":0}});saved["labyrinth"]=json!({"max_rooms":0,"dry_run":false,"advance":false,"opaque":null});
 if world.tag=="festival"&&two_day{saved["festival"]["dry_run"]=json!(extra==GroupFault::None);saved["labyrinth"]=json!({"max_rooms":1,"advance":false,"claim_box":false,"dry_run":false});}
  if extra==GroupFault::Completed{saved["festival"].as_object_mut().unwrap().remove("allow_closed");}
 if maze_checked_case(extra) {
     saved["labyrinth"]=json!({"max_rooms":1,"advance":true,"claim_box":world.tag!="chest-off",
         "dry_run":matches!(extra,GroupFault::MazeStale|GroupFault::MazePortal|GroupFault::MazeChest)});
 }
 let seed=shared.is_none().then(||tempfile::tempdir().unwrap());let shared=shared.or_else(||{let root=seed.as_ref().unwrap().path();let source=root.join("legacy");fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&saved).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();let bid=world.events.first().map(|v|v["bid"].as_u64().unwrap()).unwrap_or(991027);fs::write(source.join("activity_cadence.json"),serde_json::to_vec(&json!({"per_bid":{(bid.to_string()):{"period_days":7},"991028":{"period_days":1}}})).unwrap()).unwrap();Some((source,root.join("free-rewards-v1.sqlite3")))});
 if extra==GroupFault::MazePending {
     let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
     let record=json!({"schema":1,"enabled":true,"roles":{(identity):{"labyrinth_state":"blocked"}}});
     fs::write(shared.as_ref().unwrap().0.join("unattended.json"),serde_json::to_vec(&record).unwrap()).unwrap();
 }
 let alias=if seed.is_some(){"recruit71"}else{"cycle-alias"};let f=fixture_as(saved,7,NOW,shared,alias).await;let before=fs::read(f.source.join("task_params.json")).unwrap();let protected=fs::read(f.root.path().join("settings.protected")).unwrap();let Fixture{root,source,authority,actor,peer,..}=f;let(service,execution,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(1);let free=execution.reward_admission().journal_path.clone();let mut peer=peer.unwrap();let started=actor.as_ref().unwrap().native_clock.as_ref().unwrap().sampled_at_for_test();
 if two_day {
     world.pages.insert(28602,native(28602,json!({"update_time":NOW+172800})));
     let map=if maze_checked_case(extra) {json!({"floor":3,"map_id":1003,"line":1,"index":1,"is_reward":1,
         "tile_list":[{"line":1,"index":1,"evt_id":0,"is_walk":1,"combat_power":1000}]})} else {json!({})};
     world.pages.insert(28603,native(28603,map));
     let floor=if extra==GroupFault::MazePortal{99}else{100};
     let closed=extra==GroupFault::MazeClosed;
     world.pages.insert(20600,native(20600,json!({"pass_id":floor,"id":floor,"room":1,"map_id":1,"current_id":floor,
         "start_time":NOW-100,"end_time":if closed{NOW-1}else{NOW+172800},"is_all_finish":u8::from(maze_checked_case(extra))})));
 }
 if two_day&&(world.tag=="festival"||maze_checked_case(extra)){
  let empty=world.tag=="festival"&&!maze_checked_case(extra)||extra==GroupFault::MazeStale;
  let rooms=if empty {vec![]} else {vec![json!({"id":1,"status":3,"evt_id":if extra==GroupFault::MazePortal{99999}else{110018}})]};
  let hero=json!({"partner_id":7,"bid":1001,"lev":120,"star":10,"hp":100,"now_hp":100,"power":1000});
  let team=if empty {vec![]} else {vec![hero]};
  let chest=extra==GroupFault::MazeChest;
  for (command,page) in [
    (20602,json!({"room_list":rooms})),(20604,json!({"id":if empty{0}else{7},"combat_num":0,"partners":team})),
    (20601,json!({"buff_list":[],"holiday_buff_list":[]})),(20609,json!({"skill_list":[]})),(20632,json!({"list":[]})),
    (20634,json!({"kill_mon":if chest{5}else{0},"list":(1..=5).map(|id|json!({"id":id,"status":u8::from(chest&&id==1)})).collect::<Vec<_>>()})),
    (11000,json!({"num":100,"sort_type":0,"buy_num":0,"partners":[]})),(20030,json!({"is_in_combat":0}))
  ]{world.pages.insert(command,native(command,page));}
 }
 for command in crate::cycle_groups::RESET_READS{world.pages.entry(command).or_insert_with(||native(command,if command==11320{json!({"result":1})}else{json!({})}));}
 let caller=async{
     let keys=if two_day{vec!["heroexpedit".into(),"labyrinth".into(),key.into(),"interstellar".into()]}else{vec![key.into()]};
     let expected=service.operation_revision();
     if extra==GroupFault::CancelledPreparation{service.cancel();}
     let result=service.run_prepared_tasks_after_preparation(keys,7,7,"ns_300".into(),execution,Some(expected)).await;
     service.disconnect().await;
     result
 };
 let(result,(),trace)=tokio::join!(caller,actor.unwrap().run(),group_peer(&mut peer,&mut world,fault,started,&source,extra));
 let (remaining_http, requested_http) = http.completed();
 if extra==GroupFault::CancelledPreparation {
     assert!(requested_http.is_empty());
 } else {
     assert_eq!(remaining_http,0);
 }
 assert_eq!(fs::read(source.join("task_params.json")).unwrap(),before);assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),protected);if !result.as_ref().is_ok_and(|batch|batch.results.iter().all(|row|!matches!(row.kind,Kind::Failed|Kind::Pending))){eprintln!("[cycle-runtime] key={key} fault={fault:?} extra={extra:?} result={result:?} commands={:?} writes={:?}",trace.commands,trace.writes);}GroupResult{result,trace,root,source,free,_seed:seed}
})}
fn claims(free:&Path)->Vec<(String,String)>{if !free.exists(){return vec![];}let db=Connection::open_with_flags(free,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let table:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='free_reward_receipts')",[],|r|r.get(0)).unwrap();if !table{return vec![];}let mut q=db.prepare("SELECT id,state FROM free_reward_receipts ORDER BY rowid").unwrap();let result=q.query_map([],|r|Ok((r.get(0)?,r.get(1)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();result}

#[tokio::test]
async fn cycle_groups_local_workspace_reads_reset_without_legacy_import_or_writes() {
    let root=local_play_workspace("reset_daily",json!({}));
    let (batch,trace)=local_cycle_run(root.path(),LOCAL_PLAY_ACCOUNTS[0],"reset_daily",NOW,Fault::None).await;
    let row=&batch.results[0];
    assert_eq!((row.kind.clone(),row.done),(Kind::Queried,0),"{}",row.detail);
    assert!(row.evidence[0]["confirmedQueries"].as_u64().unwrap()>0);
    assert!(trace.writes.is_empty());
    assert!(claims(&root.path().join("free-rewards-v1.sqlite3")).is_empty());
}

#[inline(never)]
fn local_cycle_run<'a>(root:&'a Path,account:&'a str,key:&'static str,now:u32,fault:Fault)
    ->std::pin::Pin<Box<dyn std::future::Future<Output=(crate::tasks::Batch,Trace)>+'a>>
{
    local_cycle_run_world(root,account,key,World::new(if key=="reset_2day"{"festival"}else{"generic"},7,now),fault)
}

#[inline(never)]
fn local_cycle_run_world<'a>(root:&'a Path,account:&'a str,key:&'static str,mut world:World,fault:Fault)
    ->std::pin::Pin<Box<dyn std::future::Future<Output=(crate::tasks::Batch,Trace)>+'a>>
{Box::pin(async move{
    let source=root.join("legacy");
    let saved=[root.join("settings.protected"),root.join("accounts.protected")];
    let before=saved.each_ref().map(|path|fs::read(path).unwrap());
    let (authority,actor,mut peer,started)=
        Box::pin(local_play_context(root,account,world.now)).await;
    let (service,execution,http)=authority.arena315_into_service().await;
    http.repeat_first_pending_for_fixture(1);
    let two_day=key=="reset_2day";
    let keys=if two_day{vec!["heroexpedit".into(),"labyrinth".into(),key.into(),"interstellar".into()]}else{vec![key.into()]};
    let caller=async {
        let result=service.run_prepared_tasks(keys,7,7,"ns_300".into(),execution).await;
        service.disconnect().await;
        result.unwrap()
    };
    if two_day {
        world.pages.insert(28602,native(28602,json!({"update_time":NOW+172800})));
        world.pages.insert(28603,native(28603,json!({"floor":3,"map_id":1003,"line":1,"index":1,"is_reward":1,
            "tile_list":[{"line":1,"index":1,"evt_id":0,"is_walk":1,"combat_power":1000}]})));
        for (command,page) in [
            (20600,json!({"pass_id":100,"id":100,"room":1,"map_id":1,"current_id":100,
                "start_time":NOW-100,"end_time":NOW+172800,"is_all_finish":0})),
            (20602,json!({"room_list":[]})),(20604,json!({"id":0,"combat_num":0,"partners":[]})),
            (20601,json!({"buff_list":[],"holiday_buff_list":[]})),(20609,json!({"skill_list":[]})),
            (20632,json!({"list":[]})),(20634,json!({"kill_mon":0,
                "list":(1..=5).map(|id|json!({"id":id,"status":0})).collect::<Vec<_>>()})),
            (11000,json!({"num":100,"sort_type":0,"buy_num":0,"partners":[]})),(20030,json!({"is_in_combat":0})),
        ]{world.pages.insert(command,native(command,page));}
    }
    for command in crate::cycle_groups::RESET_READS {
        world.pages.entry(command).or_insert_with(||native(command,match command{
            11320=>json!({"result":1}),
            24312=>json!({"code":1}),
            _=>json!({}),
        }));
    }
    let (batch,(),trace)=tokio::join!(Box::pin(caller),Box::pin(actor.run()),
        Box::pin(group_peer(&mut peer,&mut world,fault,started,&source,GroupFault::None)));
    assert!(!source.join("task_params.json").exists());
    assert_eq!(saved.each_ref().map(|path|fs::read(path).unwrap()),before);
    assert_eq!(http.completed().0,0);
    (batch,trace)
})}

fn local_two_day_workspace()->tempfile::TempDir {
    let root=local_play_workspace("reset_2day",json!({"dry_run":false}));
    let store=Store::new(root.path().join("settings.protected"));
    for (key,row) in [
        ("interstellar",json!({"floors":0,"dry_run":false})),
        ("labyrinth",json!({"max_rooms":1,"advance":false,"claim_box":false,"dry_run":false})),
        ("festival",json!({"max_claim":60,"dry_run":false})),
    ] {
        let saved=store.snapshot().unwrap();
        store.save_task(saved.revision.as_deref(),key,row).unwrap();
    }
    root
}

#[tokio::test]
async fn cycle_groups_local_workspace_two_day_reuses_children_and_confirms_free_tail() {
    let root=local_two_day_workspace();
    let (batch,trace)=local_cycle_run(root.path(),LOCAL_PLAY_ACCOUNTS[0],"reset_2day",NOW,Fault::None).await;
    assert_eq!(batch.results.len(),1);
    let row=&batch.results[0];
    assert_eq!(row.task,"reset_2day");
    assert_eq!((row.kind.clone(),row.done),(Kind::Completed,1),"{:?}",row.observations);
    assert!(row.observations.iter().any(|step|step.detail.contains("已核实本轮完成")));
    assert!(row.observations.iter().any(|step|step.label=="隕落迷宮"&&step.detail.contains("尚未全部完成")));
    assert!(trace.commands.contains(&20601));
    assert_eq!(trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),[24812]);
    assert_eq!(claims(&root.path().join("free-rewards-v1.sqlite3")).iter()
        .map(|row|row.1.as_str()).collect::<Vec<_>>(),["confirmed"]);
}

#[tokio::test]
async fn cycle_groups_local_workspace_two_day_unknown_tail_is_not_repeated_by_alias_next_day() {
    let root=local_two_day_workspace();
    let free=root.path().join("free-rewards-v1.sqlite3");
    let (batch,trace)=local_cycle_run(root.path(),LOCAL_PLAY_ACCOUNTS[0],"reset_2day",NOW,Fault::MissingAck).await;
    assert_eq!(batch.results[0].kind,Kind::Pending,"{:?}",batch.results[0].observations);
    assert_eq!(trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),[24812]);
    let pending=claims(&free);
    assert_eq!(pending.len(),1);
    assert_ne!(pending[0].1,"confirmed");
    let (_,trace)=local_cycle_run(root.path(),LOCAL_PLAY_ACCOUNTS[1],"reset_2day",NOW+86400,Fault::None).await;
    assert!(trace.writes.is_empty(),"{:?}",trace.writes);
    assert_eq!(claims(&free),pending);
}

#[tokio::test]
async fn cycle_groups_local_workspace_activity_preview_remains_read_only() {
    let root=local_play_workspace("act_weekly",json!({"do":true,"dry_run":true}));
    let mut world=World::new("generic",7,NOW);
    world.events.push(event(91022,16,1,8));
    let (batch,trace)=local_cycle_run_world(root.path(),LOCAL_PLAY_ACCOUNTS[0],"act_weekly",world,Fault::None).await;
    let row=&batch.results[0];
    assert_eq!((row.kind.clone(),row.done),(Kind::Skipped,0),"{}",row.detail);
    assert_eq!(row.evidence[0]["group"]["selected"],json!([991027]));
    assert!(trace.commands.contains(&16603));
    assert!(trace.writes.is_empty());
    assert!(claims(&root.path().join("free-rewards-v1.sqlite3")).is_empty());
    let folder=root.path().join(crate::activities::discovery::FOLDER);
    let path=fs::read_dir(folder).unwrap().map(|item|item.unwrap().path())
        .find(|path|path.extension().is_some_and(|ext|ext=="json")).unwrap();
    let observed:Value=serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(observed["scope"],json!({"channel":"gjx","srv_id":"ns_300","rid":7}));
    assert_eq!(observed["history"][0]["added"],json!(["91022","991027"]));
    assert_eq!(observed["activities"]["91022"]["end_time"],json!(NOW+3600));
    assert_eq!(row.evidence[1]["discovery"]["count"],2);
}

#[tokio::test]
async fn cycle_groups_incomplete_catalog_does_not_publish_discovery_or_claim() {
    let run=group_run(World::new("generic",7,NOW),"act_weekly",
        json!({"do":true,"dry_run":false}),Fault::None,GroupFault::IncompleteCatalog,None,false).await;
    assert_eq!(run.result.unwrap().results[0].kind,Kind::Failed);
    assert!(run.trace.commands.contains(&16605));
    assert!(run.trace.writes.is_empty());
    assert!(!run.root.path().join(crate::activities::discovery::FOLDER).exists());
    assert!(!run.source.join(crate::activities::discovery::FOLDER).exists());
}

#[tokio::test]
async fn cycle_groups_local_workspace_claims_only_the_saved_category() {
    let root=local_play_workspace("act_weekly",json!({"do":true,"dry_run":false}));
    let mut world=World::new("generic",7,NOW);
    world.events.push(event(91022,16,1,8));
    let (batch,trace)=local_cycle_run_world(root.path(),LOCAL_PLAY_ACCOUNTS[0],"act_weekly",world,Fault::None).await;
    let row=&batch.results[0];
    assert_eq!((row.kind.clone(),row.done),(Kind::Completed,1),"{}",row.detail);
    assert_eq!(row.evidence[0]["group"]["selected"],json!([991027]));
    assert_eq!(trace.writes,[(16604,json!({"bid":991027,"aim":0,"arg":0}))]);
    assert_eq!(claims(&root.path().join("free-rewards-v1.sqlite3")).iter()
        .map(|row|row.1.as_str()).collect::<Vec<_>>(),["confirmed"]);
}

#[tokio::test]
async fn cycle_groups_local_workspace_unknown_claim_survives_next_day_and_saved_alias() {
    let root=local_play_workspace("act_weekly",json!({"do":true,"dry_run":false}));
    let free=root.path().join("free-rewards-v1.sqlite3");
    let (batch,trace)=local_cycle_run(root.path(),LOCAL_PLAY_ACCOUNTS[0],"act_weekly",NOW,Fault::MissingAck).await;
    assert_eq!(batch.results[0].kind,Kind::Pending,"{}",batch.results[0].detail);
    assert_eq!(trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),[16604]);
    let pending=claims(&free);
    assert_eq!(pending.len(),1);
    assert_ne!(pending[0].1,"confirmed");
    let (_,retry)=local_cycle_run(root.path(),LOCAL_PLAY_ACCOUNTS[1],"act_weekly",NOW+86400,Fault::None).await;
    assert!(retry.writes.is_empty(),"{:?}",retry.writes);
    assert_eq!(claims(&free),pending);
}

#[tokio::test]
async fn cycle_groups_local_workspace_uses_original_free_pyramid_and_pass_journals() {
    for (tag,command) in [("pyramid",30112),("battlepass",29333)] {
        let root=local_play_workspace("act_weekly",json!({"do":true,"dry_run":false}));
        let world=World::new(tag,7,NOW);
        let (batch,trace)=local_cycle_run_world(root.path(),LOCAL_PLAY_ACCOUNTS[0],"act_weekly",world,Fault::None).await;
        let row=&batch.results[0];
        assert_eq!((row.kind.clone(),row.done),(Kind::Completed,1),"{tag}: {row:?}");
        assert_eq!(trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),[command],"{tag}");
        assert!(!trace.commands.iter().any(|cmd|[29332,29621].contains(cmd)));
        let source=root.path().join("legacy");
        let db=Connection::open_with_flags(source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        if tag=="pyramid" {
            let raw:String=db.query_row("SELECT record_json FROM pyramid_attempts_v1",[],|row|row.get(0)).unwrap();
            let row:Value=serde_json::from_str(&raw).unwrap();
            assert_eq!(row["state"],"complete");
            assert_eq!(row["before"]["composite"]["source"]["activityGroup"]["selected"],json!([993105]));
        } else {
            use crate::pass_receipt_model as stored;
            let (target,progress):(String,String)=db.query_row("SELECT target_json,progress_json FROM battlepass_runs",[],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();
            let target:stored::StoredTarget=stored::decode(&target).unwrap();
            let progress:stored::Progress=stored::decode(&progress).unwrap();
            target.validate().unwrap();
            progress.validate(&target).unwrap();
            assert_eq!(target.recipe.cost,0);
            assert_eq!(progress.state(),"confirmed");
            assert!(!progress.pending());
        }
    }
}

#[tokio::test]
async fn cycle_groups_local_workspace_settings_replacement_stops_pyramid_before_write() {
    let root=local_play_workspace("act_weekly",json!({"do":true,"dry_run":false}));
    let source=root.path().join("legacy");
    let settings=root.path().join("settings.protected");
    test_hooks::set("pyramid-before-resource-clock",Box::new(move |_|equal_replace(&settings)));
    let (batch,trace)=local_cycle_run_world(root.path(),LOCAL_PLAY_ACCOUNTS[0],"act_weekly",
        World::new("pyramid",7,NOW),Fault::None).await;
    assert!(root.path().join("settings.recruit111-original").exists());
    assert_eq!(batch.results[0].kind,Kind::Failed,"{}",batch.results[0].detail);
    assert!(trace.writes.is_empty());
    assert!(!source.join("diamond_spending.sqlite3").exists());
}

#[tokio::test]async fn cycle_groups_prepared_weekly_selected_scope_claims_independent_delivery(){let run=group_run(World::new("generic",7,NOW),"act_weekly",json!({"do":true,"dry_run":false}),Fault::None,GroupFault::None,None,false).await;let batch=run.result.unwrap();assert_eq!(batch.results.len(),1);assert_eq!(batch.results[0].task,"act_weekly");assert_eq!(batch.results[0].kind,Kind::Completed,"{}",batch.results[0].detail);assert_eq!(batch.results[0].done,1);assert_eq!(run.trace.writes.iter().map(|v|v.0).collect::<Vec<_>>(),[16604]);assert_eq!(claims(&run.free).iter().map(|r|r.1.as_str()).collect::<Vec<_>>(),["confirmed"]);}
#[tokio::test]async fn cycle_groups_permanent_zero_remain_routes_actual_honor_native_claim(){let mut world=World::new("honor",7,NOW);world.events[0]["remain_sec"]=json!(0);let run=group_run(world,"act_perm",json!({"do":true,"dry_run":false}),Fault::None,GroupFault::None,None,false).await;let row=&run.result.unwrap().results[0];assert_eq!(row.kind,Kind::Completed,"{}",row.detail);assert_eq!(row.done,1);assert_eq!(run.trace.writes.iter().map(|v|v.0).collect::<Vec<_>>(),[29399]);}
#[tokio::test]async fn cycle_groups_preview_disabled_and_empty_selected_group_never_mutate(){for(key,raw)in[("act_weekly",json!({"do":true,"dry_run":true})),("act_weekly",json!({"do":false,"dry_run":false})),("act_daily",json!({"do":true,"dry_run":false}))]{let run=group_run(World::new("generic",7,NOW),key,raw,Fault::None,GroupFault::None,None,false).await;assert!(run.trace.writes.is_empty());assert!(claims(&run.free).is_empty());assert_eq!(run.result.unwrap().results[0].done,0);}}
#[tokio::test]async fn cycle_groups_readonly_resets_only_issue_original_validated_queries(){for key in["reset_daily","reset_3day","reset_weekly","reset_biweekly","reset_season"]{let run=group_run(World::new("generic",7,NOW),key,json!({"opaque":{"false":false,"zero":0}}),Fault::None,GroupFault::None,None,false).await;let row=&run.result.unwrap().results[0];assert!(matches!(row.kind,Kind::Queried|Kind::Skipped),"{}",row.detail);assert_eq!(row.done,0);assert!(run.trace.writes.is_empty());assert!(claims(&run.free).is_empty());}}
#[tokio::test]async fn cycle_groups_two_day_saved_zero_false_rows_and_alias_dedup_never_create_exploration(){let run=group_run(World::new("generic",7,NOW),"reset_2day",json!({"dry_run":false,"unknown":0}),Fault::None,GroupFault::None,None,true).await;let batch=run.result.unwrap();assert_eq!(batch.results.len(),1);assert_eq!(batch.results[0].task,"reset_2day");assert!(!matches!(batch.results[0].kind,Kind::Failed|Kind::Pending),"{}",batch.results[0].detail);assert!(run.trace.writes.is_empty());assert!(run.trace.commands.contains(&28602));assert!(run.trace.commands.contains(&28603));assert!(run.trace.commands.contains(&20600));assert!(!run.trace.commands.iter().any(|cmd|[28601,20601].contains(cmd)));}
#[tokio::test]async fn cycle_groups_ack_unknown_restart_alias_cannot_repeat_selected_claim(){let run=group_run(World::new("generic",7,NOW),"act_weekly",json!({"do":true,"dry_run":false}),Fault::MissingAck,GroupFault::None,None,false).await;let rows=claims(&run.free);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows.len(),1);assert_ne!(rows[0].1,"confirmed");let again=group_run(World::new("generic",7,NOW),"act_weekly",json!({"do":true,"dry_run":false}),Fault::None,GroupFault::None,Some((run.source.clone(),run.free.clone())),false).await;assert!(again.trace.writes.is_empty());assert_eq!(claims(&run.free),rows);}
#[tokio::test]async fn cycle_groups_role_day_source_partial_and_missing_credit_preserve_unknown(){for(fault,extra)in[(Fault::ForeignRole,GroupFault::None),(Fault::None,GroupFault::Day),(Fault::None,GroupFault::Source),(Fault::NoCredit,GroupFault::None),(Fault::PartialReply,GroupFault::None)]{let run=group_run(World::new("generic",7,NOW),"act_weekly",json!({"do":true,"dry_run":false}),fault,extra,None,false).await;if fault==Fault::PartialReply{assert!(run.trace.writes.is_empty());}else{assert_eq!(run.trace.writes.len(),1);assert!(claims(&run.free).iter().all(|row|row.1!="confirmed"));}}}

#[tokio::test]async fn cycle_groups_selected_weekly_does_not_query_or_claim_other_daily_page(){let mut world=World::new("generic",7,NOW);world.events.push(event(991028,16,1,8));let run=group_run(world,"act_weekly",json!({"do":true,"dry_run":false}),Fault::None,GroupFault::None,None,false).await;let row=&run.result.unwrap().results[0];assert_eq!(row.kind,Kind::Completed,"{}",row.detail);assert_eq!(row.done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(run.trace.writes[0].1["bid"],991027);}
#[tokio::test]
async fn cycle_groups_completed_two_day_cycle_never_reenters_or_sends_children() {
    let run=group_run(World::new("generic",7,NOW),"reset_2day",json!({}),Fault::None,GroupFault::Completed,None,true).await;
    let row=&run.result.unwrap().results[0];
    assert_eq!(row.kind,Kind::Ready,"{}",row.detail);
    assert_eq!(row.done,0);
    assert!(run.trace.writes.is_empty());
    assert_eq!(run.trace.commands.iter().filter(|c|**c==28603).count(),1);
    assert_eq!(run.trace.commands.iter().filter(|c|**c==20600).count(),2);
    assert_eq!(row.observations.len(),3);
    assert!(row.observations[..2].iter().all(|observation|observation.detail.contains("已核实本轮完成")));
    assert!(row.observations[2].detail.contains("未开放"));

    let strict=group_run(World::new("generic",7,NOW),"reset_2day",json!({}),Fault::None,GroupFault::CompletedStrict,None,true).await;
    let row=&strict.result.unwrap().results[0];
    assert_eq!(row.kind,Kind::Failed);
    assert!(row.detail.contains("盛典活躍挑戰当前未开放"));
    assert!(strict.trace.writes.is_empty());
}

#[tokio::test]
async fn cycle_groups_completed_maze_keeps_festival_tail_without_reentering_exploration() {
    let run=group_run(World::new("festival",7,NOW),"reset_2day",json!({}),Fault::None,GroupFault::Completed,None,true).await;
    let row=&run.result.unwrap().results[0];
    assert_eq!((row.kind.clone(),row.done),(Kind::Completed,1),"{}",row.detail);
    assert!(row.evidence.iter().any(|value|value["rewardKey"]=="festival"));
    assert!(row.observations.iter().any(|observation|observation.label=="盛典活躍挑戰"&&!observation.detail.is_empty()));
    assert!(!run.trace.commands.iter().any(|command|matches!(*command,28601|20601)));
    assert_eq!(run.trace.writes.iter().map(|entry|entry.0).collect::<Vec<_>>(),[24812]);
    assert_eq!(claims(&run.free).iter().map(|entry|entry.1.as_str()).collect::<Vec<_>>(),["confirmed"]);

    let preview=group_run(World::new("festival",7,NOW),"reset_2day",json!({"dry_run":true}),Fault::None,GroupFault::Completed,None,true).await;
    assert_eq!(preview.result.unwrap().results[0].kind,Kind::Skipped);
    assert!(!preview.trace.commands.contains(&16601));
    assert!(preview.trace.writes.is_empty());
}

#[tokio::test]
async fn cycle_groups_two_day_maze_requires_real_terminal_evidence_before_skipping_the_producer() {
    for (tag,fault,reaches_producer) in [
        ("generic",GroupFault::MazeStale,true),("generic",GroupFault::MazePortal,true),
        ("generic",GroupFault::MazeChest,true),("chest-off",GroupFault::MazeChest,false),
        ("generic",GroupFault::MazeClosed,false),
    ] {
        let mut world=World::new("generic",7,NOW);
        world.tag=tag;
        let run=group_run(world,"reset_2day",json!({}),Fault::None,fault,None,true).await;
        let row=&run.result.unwrap().results[0];
        assert_eq!(row.kind,Kind::Ready,"{tag}/{fault:?}: {}",row.detail);
        assert_eq!(run.trace.commands.contains(&20601),reaches_producer,"{tag}/{fault:?}");
        assert!(run.trace.writes.is_empty());
        assert_eq!(row.observations.len(),2);
    }
}

#[tokio::test]
async fn cycle_groups_two_day_maze_stops_on_changed_base_or_team_without_unknown_write() {
    for fault in [GroupFault::MazeBaseChanged,GroupFault::MazeTeamChanged] {
        let run=group_run(World::new("generic",7,NOW),"reset_2day",json!({}),Fault::None,fault,None,true).await;
        let row=&run.result.unwrap().results[0];
        assert_eq!(row.kind,Kind::Failed,"{}",row.detail);
        assert!(row.detail.contains("在复核时变化"));
        assert!(!run.trace.commands.contains(&20601));
        assert!(run.trace.writes.is_empty());
    }
}

#[tokio::test]
async fn cycle_groups_two_day_prior_unknown_refuses_even_when_both_maps_would_show_complete() {
    let run=group_run(World::new("generic",7,NOW),"reset_2day",json!({}),Fault::None,GroupFault::MazePending,None,true).await;
    let row=&run.result.unwrap().results[0];
    assert_eq!(row.kind,Kind::Pending,"{}",row.detail);
    assert!(row.detail.contains("待核实"));
    assert!(run.trace.commands.is_empty(),"{:?}",run.trace.commands);
    assert!(run.trace.writes.is_empty());
}

#[tokio::test]
async fn cycle_groups_two_day_cancel_during_settings_preparation_sends_nothing() {
    let run=group_run(World::new("generic",7,NOW),"reset_2day",json!({}),Fault::None,GroupFault::CancelledPreparation,None,true).await;
    assert!(run.result.unwrap_err().contains("准备期间已停止"));
    assert!(run.trace.commands.is_empty(),"{:?}",run.trace.commands);
    assert!(run.trace.writes.is_empty());
    assert!(!run.free.with_file_name("run-history-v1.sqlite3").exists());
}
#[tokio::test]async fn cycle_groups_unsupported_native_page_keeps_manual_no_claim_semantics(){let run=group_run(World::new("readonly30300",7,NOW),"act_weekly",json!({"do":true,"dry_run":false}),Fault::None,GroupFault::None,None,false).await;let row=&run.result.unwrap().results[0];assert_eq!(row.done,0);assert!(run.trace.commands.contains(&30300));assert!(run.trace.writes.is_empty());assert!(claims(&run.free).is_empty());}

#[tokio::test]
async fn cycle_groups_two_day_festival_tail_preserves_saved_preview_and_native_claim_source(){
 for extra in [GroupFault::None,GroupFault::Festival,GroupFault::Source]{
  let run=group_run(World::new("festival",7,NOW),"reset_2day",json!({"dry_run":false}),Fault::None,extra,None,true).await;
  let batch=run.result.unwrap();let row=&batch.results[0];assert_eq!(row.task,"reset_2day");
  assert_eq!(run.trace.writes.iter().map(|v|v.0).collect::<Vec<_>>(),if extra==GroupFault::None{vec![]}else{vec![24812]});
  if extra==GroupFault::Source{assert!(matches!(row.kind,Kind::Pending|Kind::Failed));assert!(claims(&run.free).iter().all(|r|r.1!="confirmed"));}
  else{assert!(!matches!(row.kind,Kind::Pending|Kind::Failed),"{}",row.detail);if extra==GroupFault::Festival{assert_eq!(claims(&run.free).iter().map(|r|r.1.as_str()).collect::<Vec<_>>(),vec!["confirmed"]);}else{assert!(claims(&run.free).is_empty());}}
 }
}
