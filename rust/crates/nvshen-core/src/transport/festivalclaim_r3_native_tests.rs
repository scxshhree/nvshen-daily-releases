//! Real saved service, same Actor/native peer and original receipt database.
//! Source definitions only: UNCOMPILED / UNRUN.
use super::*;

fn saved(fixture:Fixture,mut world:World,fault:Fault)->std::pin::Pin<Box<dyn std::future::Future<Output=Run>>>{
    Box::pin(async move {
    let _entry=crate::tasks::recruit_entry180_fixture::FestivalclaimEntry::enter();let _reset=Reset;
    let Fixture{root,source,accounts:_,settings,authority,actor,peer,native_started}=fixture;
    let(service,execution,http)=authority.arena315_into_service().await;let free=execution.reward_admission().journal_path.clone();let rid=world.role["rid"].as_u64().unwrap()as u32;let mut peer=peer.unwrap();
    let caller=async{let result=service.run_admitted_tasks(vec!["festivalclaim".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;result};
    let(batch,(),trace)=tokio::join!(caller,actor.unwrap().run(),peer_loop(&mut peer,&mut world,fault,native_started));let _=http.completed();Run{batch,trace,root,source,free,settings}
    })
}
fn after_receipt(path:&Path)->Value{
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let raw:String=db.query_row("SELECT after_json FROM free_reward_receipts WHERE task='hangji' AND state='confirmed'",[],|row|row.get(0)).unwrap();serde_json::from_str(&raw).unwrap()
}
async fn idle_split(command:u16,item_reward:bool){
    let mut world=World::new("idle",7,NOW);world.bags.insert(command,vec![item(command,801,99110303,2)]);
    if item_reward{world.awards=std::collections::BTreeMap::from([(99110304,5)]);world.reward_storage=command;world.pages.insert(13017,native(13017,json!({"hook_time":600,"list":[{"bid":99110304,"num":5}]})));}
    let fixture=fixture(params("idle",false),7,NOW,None).await;let original=fs::read(fixture.source.join("task_params.json")).unwrap();let protected=fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let run=saved(fixture,world,if command==10500{Fault::SameWindow10504}else{Fault::SameWindow10505}).await;
    let result=&run.batch.as_ref().unwrap().results[0];assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,1);assert_eq!(run.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),vec![13018]);assert_eq!(rows(&run.free)[0].1,"confirmed");
    let after=after_receipt(&run.free);assert_eq!(after["poolResetConfirmed"],true);let delivery=&after["compositeDelivery"];assert_eq!(delivery["allLootVerified"],true);
    let supplement=if command==10500{10504}else{10505};assert!(delivery["completedReadWindows"].as_array().unwrap().iter().any(|window|window["command"]==command&&window["packets"].as_array().is_some_and(|packets|packets.iter().any(|p|p["command"]==command)&&packets.iter().any(|p|p["command"]==supplement))));
    assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),original);assert_eq!(fs::read(run.root.path().join("settings.protected")).unwrap(),protected);
}
#[tokio::test]
async fn festivalclaim_r3_real_idle_same_completed_10500_10504_and_10501_10505_windows_confirm_original_instance(){for command in[10500,10501]{idle_split(command,false).await;}}
#[tokio::test]
async fn festivalclaim_r3_real_idle_same_completed_split_window_confirms_actual_new_item_reward(){for command in[10500,10501]{idle_split(command,true).await;}}
#[tokio::test]
async fn festivalclaim_r3_idle_completed_pool_read_loss_cannot_adopt_future_supplement_despite_final_four_bag_restore(){
    for(command,fault)in[(10500,Fault::IdleCrossWindow10504),(10501,Fault::IdleCrossWindow10505)]{
        let mut world=World::new("idle",7,NOW);world.bags.insert(command,vec![item(command,801,99110303,2)]);
        let run=saved(fixture(params("idle",false),7,NOW,None).await,world,fault).await;let result=&run.batch.as_ref().unwrap().results[0];assert_eq!(result.kind,Kind::Pending);assert_eq!(result.done,0);assert_eq!(rows(&run.free)[0].1,"attempted");assert_eq!(run.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),vec![13018]);
        let write=run.trace.commands.iter().position(|c|*c==13018).unwrap();let after=&run.trace.commands[write+1..];assert!(after.contains(&13017));for read in[10500,10501,10502,10503,10300]{assert!(after.contains(&read));}
    }
}
#[tokio::test]
async fn festivalclaim_r3_each_enabled_saved_pair_child_reaches_original_native_sender_and_keeps_raw_order_duplicates(){
    for(tag,key,command)in[("festival","festival",24812),("generic","actclaim",16604),("idle","hangji",13018)]{
        let mut options=params(tag,false);options["festival"]=json!([["max_claim",0],["opaque",false],["max_claim",1],["allow_closed",false],["dry_run",true]]);
        options["actclaim"]=json!([["free_pyramid",false],["opaque",0],["dry_run",true]]);options["hangji"]=json!([["idle_headroom",0],["opaque",[]],["dry_run",true]]);
        let original_row=options[key].clone();let fixture=fixture(options,7,NOW,None).await;let raw=fs::read(fixture.source.join("task_params.json")).unwrap();let run=saved(fixture,World::new(tag,7,NOW),Fault::None).await;
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),vec![command]);assert!(rows(&run.free).iter().all(|(_,state,_)|state=="confirmed"));assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),raw);let current:Value=serde_json::from_slice(&raw).unwrap();assert_eq!(current[key],original_row);
    }
}
#[tokio::test]
async fn festivalclaim_r3_actual_saved_unsorted_mapping_pair_item_uses_held_source_order_and_replays_same_origin(){
    let source_root=tempfile::tempdir().unwrap();let source=source_root.path().join("legacy");fs::create_dir(&source).unwrap();let free=source_root.path().join("free-rewards-v1.sqlite3");
    let mut options=params("festival",false);options["festival"]=json!([{"z":0,"max_claim":0},["opaque",false]]);let canonical=serde_json::to_string(&options).unwrap();assert_eq!(canonical.matches("{\"max_claim\":0,\"z\":0}").count(),1);
    let raw=canonical.replacen("{\"max_claim\":0,\"z\":0}","{\"z\":0,\"max_claim\":0}",1).into_bytes();fs::write(source.join("task_params.json"),&raw).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();
    let run=saved(fixture(options,7,NOW,Some((source.clone(),free))).await,World::new("festival",7,NOW),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),vec![24812]);let receipts=rows(&run.free);assert_eq!(receipts[0].1,"confirmed");
    let before:Value=serde_json::from_str(&receipts[0].2).unwrap();assert_eq!(before[crate::receipts::ordinary::ORIGIN_KEY]["source"]["dictItemRows"]["festival"][0],json!([0,"z","max_claim"]));assert_eq!(fs::read(source.join("task_params.json")).unwrap(),raw);drop(source_root);
}
#[tokio::test]
async fn festivalclaim_r3_actual_theme_star_and_fixed_accept_ts_starup_pairs_with_original_forced_dry_and_do(){
    for(tag,commands)in[("theme",vec![30402,30417]),("starup",vec![29204]),("fixed",vec![29212])]{
        let mut options=params(tag,false);options["actclaim"]=json!([["free_pyramid",false],["opaque",0]]);options["ts"]=json!([["dry_run",true],["opaque",false]]);options["starup"]=json!([["do",false],["dry_run",true],["opaque",0]]);
        let fixture=fixture(options,7,NOW,None).await;let raw=fs::read(fixture.source.join("task_params.json")).unwrap();let run=saved(fixture,World::new(tag,7,NOW),Fault::None).await;
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,commands.len());assert_eq!(run.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),commands);assert!(rows(&run.free).iter().all(|(_,state,_)|state=="confirmed"));assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),raw);
    }
}
#[tokio::test]
async fn festivalclaim_r3_saved_invalid_pair_lengths_noniterables_unhashable_keys_and_top_array_refuse_without_mutation(){
    for bad in[json!([1]),json!([["max_claim"]]),json!([["max_claim",1,2]]),json!([[[],1]]),json!([[{},1]]),json!(["abc"])]{
        let mut options=params("festival",false);options["festival"]=bad;let fixture=fixture(options,7,NOW,None).await;let raw=fs::read(fixture.source.join("task_params.json")).unwrap();let run=saved(fixture,World::new("festival",7,NOW),Fault::None).await;assert!(run.trace.writes.is_empty());assert!(run.batch.is_err()||run.batch.as_ref().is_ok_and(|batch|batch.results[0].done==0));assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),raw);
    }
    let mut options=params("festival",false);options["festivalclaim"]=json!([["do_festival",true]]);let run=saved(fixture(options,7,NOW,None).await,World::new("festival",7,NOW),Fault::None).await;assert!(run.trace.writes.is_empty());assert!(run.batch.is_err());
}
#[tokio::test]
async fn festivalclaim_r3_dedicated_route_derives_both_nested_rows_while_generic_keeps_unused_bad_nested_rows_untouched(){
    for key in["ts","starup"]{
        let mut options=params("monday",false);options[key]=json!([["a"]]);let run=saved(fixture(options,7,NOW,None).await,World::new("monday",7,NOW),Fault::None).await;assert!(run.trace.writes.is_empty());assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);
        let mut options=params("generic",false);options[key]=json!([["a"]]);let run=saved(fixture(options,7,NOW,None).await,World::new("generic",7,NOW),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),vec![16604]);
    }
}
