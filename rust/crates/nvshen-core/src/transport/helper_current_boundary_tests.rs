//! Real current helper/ordinary/composite/Pass bidirectional final-SQL matrix.
use super::*;
use crate::transport::helper_current_sql_fixture as sql;
use super::super::festivalclaim_native_tests::helper_boundary as free;
use crate::transport::battlepass_executor::tests::daily_v8_peer;

async fn incoming_free(composite:bool,rid:u32,epoch:u32){
    let _reset=sql::Reset;let donor=Box::pin(free::free_donor(composite,rid)).await;let f=free::target_fixture(true,7,epoch,None,"helper-free-alias").await;
    let(proof,hook)=sql::delayed(vec![donor.image.clone()]);crate::receipts::helper_boundary::set_test_hook("helper-free-before-sql",hook);
    let mut world=HelperWorld::new(7);world.now=epoch;let run=run_helper_fixture(f,world,HelperFault::None).await;proof.finish();let path=run.root.path().join("free-rewards-v1.sqlite3");donor.image.assert_present(&path);assert_eq!(fs::read(&donor.free).unwrap(),donor.bytes);
    let result=run.result.unwrap();let rows=helper_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);
    if rid==7{assert_eq!(result.kind,Kind::Pending);assert_eq!(result.done,0);assert!(run.trace.writes.is_empty());assert_eq!(rows[0]["state"],"wire_entered");assert!(run.settings.guildboss_replacement_guard().is_err());}
    else{assert_eq!(result.kind,Kind::Completed);assert_eq!(result.done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows[0]["state"],"complete");}
}
#[tokio::test]async fn helper_current_original_ordinary_sign_unknown_in_final_free_sql_wait_blocks_same_role_alias(){incoming_free(false,7,NOW).await;}
#[tokio::test]async fn helper_current_original_composite_v2_unknown_in_final_free_sql_wait_blocks_same_role_alias(){incoming_free(true,7,NOW).await;}
#[tokio::test]async fn helper_current_original_ordinary_other_role_unknown_after_sql_wait_keeps_helper_usable(){incoming_free(false,9,NOW).await;}
#[tokio::test]async fn helper_current_original_composite_other_role_unknown_after_sql_wait_keeps_helper_usable(){incoming_free(true,9,NOW).await;}
#[tokio::test]async fn helper_current_both_real_free_origins_survive_day_change_without_helper_replay(){for composite in[false,true]{incoming_free(composite,7,NOW+86400).await;}}

pub(crate) async fn prefix_donor()->(tempfile::TempDir,PathBuf){
    prefix_donor_role(7).await
}
pub(crate) async fn prefix_donor_role(rid:u32)->(tempfile::TempDir,PathBuf){
    let run=run_helper_fixture(helper_fixture(json!({"dj_2":true,"guild_donate":1}),rid,None,NOW).await,HelperWorld::new(rid),HelperFault::DonationActualMissing16).await;
    assert_eq!(run.result.as_ref().unwrap().done,1);assert_eq!(run.trace.writes.len(),1);let path=run.source.join("diamond_spending.sqlite3");let rows=helper_rows(&path);assert_eq!(rows[0]["state"],"ack_prefix");assert_eq!(rows[0]["prefix"]["facts"]["confirmedCategories"],json!([1]));(run.root,path)
}
struct PassRun{result:Result<ResultSummary,String>,commands:Vec<u16>,root:tempfile::TempDir,source:PathBuf,settings:Store}
#[inline(never)]fn pass_run(f:Fixture,missing:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=PassRun>>>{Box::pin(async move{
    let Fixture{root,source,accounts:_,settings,authority,actor,peer,native_started:_}=f;let(service,execution,_http)=authority.arena315_into_service().await;let mut actor=actor.unwrap();let mut socket=peer.unwrap();
    // Match the unchanged original Pass peer's login wallet through the same
    // real TCP input before its producer selects any resource/receipt target.
    let codec=Codec::bundled().unwrap();let mut assets=defaults(&codec.schema.recv["10302"]);for(key,value)in json!({"lev":80,"activity":120,"gold":5000,"red_gold":200,"coin":90000}).as_object().unwrap(){assets[key]=value.clone();}
    socket.write_all(&frame(10302,assets)).await.unwrap();let input=actor.stonedun_reads.input_counter();let packet=stonedun_native_read::read_observed_packet(&mut actor.stream,&mut actor.buffer,&actor.codec,&mut actor.sequence,&input).await.unwrap();assert_eq!(packet.command,10302);actor.remember(packet).unwrap();
    let options=crate::battlepass::Options::parse(execution.reward_admission().params.get("battlepass")).unwrap();let saved=settings.snapshot().unwrap();let server=daily_v8_peer(socket,0,missing,options,actor.index as usize,settings.clone(),saved.revision);
    let work=async{let result=service.helper_pass_original_fixture(execution).await;service.disconnect().await;result};let(result,())=tokio::join!(work,actor.run());let commands=server.finish().await;PassRun{result,commands,root,source,settings}
})}
async fn pass_donor()->(tempfile::TempDir,PathBuf,sql::Image){
    let run=pass_run(free::target_fixture(false,7,NOW,None,"pass-original").await,true).await;let result=run.result.as_ref().unwrap();assert_eq!(result.done,0);assert_eq!(run.commands.iter().filter(|&&c|c==29622).count(),1,"real Pass donor must send its mutation");
    let path=run.source.join("diamond_spending.sqlite3");let image=sql::image(&path,"battlepass_runs");let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let progress:String=db.query_row("SELECT progress_json FROM battlepass_runs",[],|r|r.get(0)).unwrap();let value:Value=serde_json::from_str(&progress).unwrap();assert!(value["steps"][0]["wire"].is_object());assert!(value["unknown"].as_array().is_some_and(|rows|!rows.is_empty()));drop(db);(run.root,path,image)
}
async fn incoming_pass(rid:u32,epoch:u32){
    let _reset=sql::Reset;let(_donor,path,image)=pass_donor().await;let before=fs::read(&path).unwrap();let f=helper_fixture(json!({"dj_1":1}),rid,None,epoch).await;let target=f.source.join("diamond_spending.sqlite3");let images=vec![image.clone()];let(proof,hook)=sql::delayed(images);
    crate::transport::helper_native::set_test_hook("socket-before-lock",Box::new(move|_|hook(&target)));let mut world=HelperWorld::new(rid);world.now=epoch;let run=run_helper_fixture(f,world,HelperFault::None).await;proof.finish();image.assert_present(&run.source.join("diamond_spending.sqlite3"));assert_eq!(fs::read(path).unwrap(),before);
    if rid==7{assert_eq!(run.result.unwrap().kind,Kind::Pending);assert!(run.trace.writes.is_empty());}else{assert_eq!(run.result.unwrap().done,1);assert_eq!(run.trace.writes.len(),1);}
}
#[tokio::test]async fn helper_current_original_pass_unknown_during_real_helper_sql_wait_blocks_same_role(){incoming_pass(7,NOW).await;}
#[tokio::test]async fn helper_current_original_pass_unknown_other_role_keeps_helper_final_socket_usable(){incoming_pass(9,NOW).await;}
#[tokio::test]async fn helper_current_original_pass_previous_day_unknown_still_blocks_helper_final_socket(){incoming_pass(7,NOW+86400).await;}
async fn reverse_pass(rid:u32){
    let _reset=sql::Reset;let(_donor,path)=Box::pin(helper_unknown_donor(rid)).await;let before=fs::read(&path).unwrap();let image=sql::image(&path,"helper_attempts_v1");let f=free::target_fixture(false,7,NOW,None,"pass-helper-alias").await;let target=f.source.join("diamond_spending.sqlite3");let(proof,hook)=sql::delayed(vec![image.clone()]);
    crate::economic::battlepass::review_v8::arm("helper-final-before-sql",Box::new(move||hook(&target)));let run=pass_run(f,false).await;proof.finish();image.assert_present(&run.source.join("diamond_spending.sqlite3"));assert_eq!(fs::read(path).unwrap(),before);
    if rid==7{assert_eq!(run.result.as_ref().map_or(0,|r|r.done),0);assert!(!run.commands.contains(&29622));assert!(run.settings.guildboss_replacement_guard().is_err());}
    else{assert_eq!(run.result.unwrap().done,1);assert_eq!(run.commands.iter().filter(|&&c|c==29622).count(),1);}
}
#[tokio::test]async fn helper_current_original_helper_unknown_during_canonical_pass_final_sql_wait_blocks_saved_alias(){reverse_pass(7).await;}
#[tokio::test]async fn helper_current_original_helper_other_role_unknown_preserves_canonical_pass_claim(){reverse_pass(9).await;}

#[tokio::test]
async fn helper_current_canonical_pass_actual_partial_socket_write_retains_original_wire_and_unknown(){
    let _reset=sql::Reset;crate::receipts::helper_boundary::partial_next(29622);let run=pass_run(free::target_fixture(false,7,NOW,None,"partial-pass").await,false).await;
    let writes=crate::receipts::helper_boundary::take_partial_written();assert_eq!(writes.len(),1);assert_eq!(writes[0].0,29622);assert!(writes[0].1>0&&writes[0].1<writes[0].2);assert!(!run.commands.contains(&29622));assert_eq!(run.result.as_ref().map_or(0,|r|r.done),0);let db=Connection::open_with_flags(run.source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let(state,raw):(String,String)=db.query_row("SELECT state,progress_json FROM battlepass_runs",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();assert_ne!(state,"confirmed");let value:Value=serde_json::from_str(&raw).unwrap();assert!(value["steps"][0]["wire"].is_object());assert!(value["unknown"].as_array().is_some_and(|rows|!rows.is_empty()));
}

#[tokio::test]
async fn helper_current_canonical_pass_final_wait_preserves_helper_confirmed_prefix_and_entries_then_restart_source_update_refuse(){
    let _reset=sql::Reset;let(_root,donor)=prefix_donor().await;let before=fs::read(&donor).unwrap();let images=vec![sql::image(&donor,"helper_attempts_v1"),sql::image(&donor,"entries")];let f=free::target_fixture(false,7,NOW,None,"prefix-pass-alias").await;let target=f.source.join("diamond_spending.sqlite3");let(proof,hook)=sql::delayed(images.clone());
    crate::economic::battlepass::review_v8::arm("helper-final-before-sql",Box::new(move||hook(&target)));let run=pass_run(f,false).await;proof.finish();assert!(!run.commands.contains(&29622));assert_eq!(run.result.as_ref().map_or(0,|r|r.done),0);let path=run.source.join("diamond_spending.sqlite3");for image in &images{image.assert_present(&path);}assert_eq!(fs::read(&donor).unwrap(),before);
    let snapshot=fs::read(&path).unwrap();let old=sql::image(&path,"battlepass_runs");let next=run.root.path().join("new-source");fs::create_dir(&next).unwrap();fs::write(next.join("task_params.json"),b"{}").unwrap();assert!(run.settings.import_folder(run.settings.snapshot().unwrap().revision.as_deref(),&next).is_err());assert!(run.settings.guildboss_replacement_guard().is_err());
    let f=free::target_fixture(false,7,NOW,Some((run.source.clone(),run.root.path().join("free-rewards-v1.sqlite3"))),"restart-pass-alias").await;let replay=pass_run(f,false).await;assert!(replay.commands.is_empty());assert!(replay.result.is_err()||replay.result.as_ref().unwrap().done==0);for image in &images{image.assert_present(&path);}old.assert_present(&path);assert_eq!(fs::read(path).unwrap(),snapshot);
}

#[derive(Clone,Copy,Debug)]enum OwnPassChanged{Raw,Target,Role,Schema,Trigger,Index}
#[tokio::test]
async fn helper_current_canonical_pass_final_immediate_rechecks_own_raw_target_role_schema_trigger_index_after_wait(){
    for changed in[OwnPassChanged::Raw,OwnPassChanged::Target,OwnPassChanged::Role,OwnPassChanged::Schema,OwnPassChanged::Trigger,OwnPassChanged::Index]{let _reset=sql::Reset;let f=free::target_fixture(false,7,NOW,None,"own-pass-alias").await;let target=f.source.join("diamond_spending.sqlite3");let(proof,hook)=sql::delayed_with(vec![],Box::new(move|db|{match changed{
        OwnPassChanged::Raw=>{db.execute("UPDATE battlepass_runs SET progress_json=progress_json||' '",[]).unwrap();},
        OwnPassChanged::Target=>{db.execute("UPDATE battlepass_runs SET target_json=target_json||' '",[]).unwrap();},
        OwnPassChanged::Role=>{db.execute("UPDATE battlepass_runs SET role_key=?",["0".repeat(64)]).unwrap();},
        OwnPassChanged::Schema=>{db.execute_batch("ALTER TABLE battlepass_runs ADD COLUMN unexpected TEXT").unwrap();},
        OwnPassChanged::Trigger=>{db.execute_batch("CREATE TRIGGER helper_pass_untrusted AFTER UPDATE ON battlepass_runs BEGIN SELECT 1; END").unwrap();},
        OwnPassChanged::Index=>{db.execute_batch("CREATE INDEX helper_pass_untrusted ON battlepass_runs(identity)").unwrap();},
    }}));crate::economic::battlepass::review_v8::arm("helper-final-before-sql",Box::new(move||hook(&target)));let run=pass_run(f,false).await;proof.finish();assert!(!run.commands.contains(&29622),"{changed:?}");assert_eq!(run.result.as_ref().map_or(0,|r|r.done),0);let db=Connection::open_with_flags(run.source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let state:String=db.query_row("SELECT state FROM battlepass_runs",[],|r|r.get(0)).unwrap();assert_ne!(state,"confirmed");}
}

#[tokio::test]
async fn helper_current_canonical_pass_final_sql_refuses_equal_physical_database_replacement(){
    let _reset=sql::Reset;let f=free::target_fixture(false,7,NOW,None,"physical-pass-alias").await;let path=f.source.join("diamond_spending.sqlite3");let reached=Arc::new(std::sync::atomic::AtomicUsize::new(0));let signal=reached.clone();crate::economic::battlepass::review_v8::arm("helper-final-before-open",Box::new(move||{signal.fetch_add(1,std::sync::atomic::Ordering::SeqCst);equal_replace(&path);}));let run=pass_run(f,false).await;assert_eq!(reached.load(std::sync::atomic::Ordering::SeqCst),1);assert!(!run.commands.contains(&29622));assert_eq!(run.result.as_ref().map_or(0,|r|r.done),0);
}

#[tokio::test]
async fn helper_current_helper_final_free_sql_refuses_equal_physical_free_database_replacement(){
    let _reset=sql::Reset;let f=helper_fixture(json!({"dj_1":1}),7,None,NOW).await;let reached=Arc::new(std::sync::atomic::AtomicUsize::new(0));let signal=reached.clone();crate::receipts::helper_boundary::set_test_hook("helper-free-before-sql",Box::new(move|path|{signal.fetch_add(1,std::sync::atomic::Ordering::SeqCst);equal_replace(path);}));let run=run_helper_fixture(f,HelperWorld::new(7),HelperFault::None).await;assert_eq!(reached.load(std::sync::atomic::Ordering::SeqCst),1);assert_eq!(run.result.unwrap().kind,Kind::Pending);assert!(run.trace.writes.is_empty());assert_eq!(helper_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"wire_entered");
}
