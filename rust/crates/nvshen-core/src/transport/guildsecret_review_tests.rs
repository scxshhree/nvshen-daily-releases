//! Real saved service/Actor/peer regressions for the independent r1 findings.
use super::*;
async fn changed_open_state(fault:Fault){
 let mut value=options();value["claim"]=json!(false);value["start"]=json!(true);value["boss_id"]=json!(91001);value["allow_guild_spend"]=json!(true);
 let mut world=World::new(7);world.ready();let before=world.vitality;
 let run=execute(fixture(value,7,None,NOW).await,world,fault).await;
 no_mutation(&run);assert!(!run.trace.commands.contains(&26801));assert_eq!(run.trace.final_vitality,before);assert_eq!(before,2000);
}
#[tokio::test]async fn guildsecret_open_boss_list_full_state_drift_stops_before_shared1500_wire(){changed_open_state(Fault::OpenBossListDrift).await;}
#[tokio::test]async fn guildsecret_open_loss_list_full_state_drift_stops_before_shared1500_wire(){changed_open_state(Fault::OpenLossListDrift).await;}
#[tokio::test]async fn guildsecret_open_button_full_state_drift_stops_before_shared1500_wire(){changed_open_state(Fault::OpenButtonDrift).await;}

fn one_fight()->Value{let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);value["sweep"]=json!(false);value["max_actions"]=json!(1);value}
#[tokio::test]async fn guildsecret_actual_silent_primary10_refreshes1199_then_real_backup11000_and_one_fight(){
 let run=execute(fixture(one_fight(),7,None,NOW).await,World::new(7),Fault::SilentPrimary).await;
 let a=run.trace.commands.iter().position(|command|*command==11025).unwrap();let b=run.trace.commands.iter().position(|command|*command==11000).unwrap();assert!(a<b);assert!(run.trace.commands[a+1..b].contains(&1199));
 assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.iter().map(|(command,_)|*command).collect::<Vec<_>>(),vec![26802]);assert_eq!(rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");
}
#[tokio::test]async fn guildsecret_actual_partial_bad_and_complete_empty_primary_never_use_backup_or_mutate(){
 for fault in[Fault::PartialPrimary,Fault::BadPrimary,Fault::EmptyPrimary]{let run=execute(fixture(one_fight(),7,None,NOW).await,World::new(7),fault).await;no_mutation(&run);assert!(!run.trace.commands.contains(&11000));}
}
#[tokio::test]async fn guildsecret_actual_saved_team_zero_power_duplicate_species_and_illegal_position_refuse_before_fight(){
 for fault in[Fault::ZeroPower,Fault::DuplicateSpecies,Fault::IllegalPosition]{let run=execute(fixture(one_fight(),7,None,NOW).await,World::new(7),fault).await;no_mutation(&run);assert!(!run.trace.commands.contains(&11000));}
}
#[tokio::test]async fn guildsecret_actual_committed_claim_prefix_survives_next_owned_roster_failure(){
 let mut value=one_fight();value["claim"]=json!(true);let mut world=World::new(7);world.state["hp"]=json!(600);world.state["dps"]=json!(0);
 let run=execute(fixture(value,7,None,NOW).await,world,Fault::TeamAfterClaim).await;
 assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.iter().map(|(command,_)|*command).collect::<Vec<_>>(),vec![26804]);assert!(run.trace.commands.contains(&11211));
 let records=rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(records.len(),1);assert_eq!(records[0]["state"],"complete");
}
#[tokio::test]async fn guildsecret_actual_foreign_guild_or_duplicate_owned_member_never_authorizes_participation(){
 for fault in[Fault::ForeignGuild,Fault::DuplicateMember]{let run=execute(fixture(one_fight(),7,None,NOW).await,World::new(7),fault).await;no_mutation(&run);}
}
#[tokio::test]async fn guildsecret_actual_partial_socket_holds_cross_pair_then_keeps_unknown_and_never_replays_next_day(){
 let mut value=one_fight();value["sweep"]=json!(true);crate::transport::guildsecret_native::partial_next();let run=execute(fixture(value,7,None,NOW).await,World::new(7),Fault::None).await;
 assert_eq!(run.trace.partial,vec![26805]);assert!(run.trace.writes.is_empty());assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);let path=run.source.join("diamond_spending.sqlite3");let original=rows(&path);assert_eq!(original.len(),1);assert_eq!(original[0]["state"],"wire_entered");
 let f=reopen_fixture(run,7,NOW+86400).await;let mut world=World::new(7);world.now=NOW+86400;let resumed=execute(f,world,Fault::None).await;assert!(resumed.trace.writes.is_empty());assert_eq!(rows(&path),original);
}
#[tokio::test]async fn guildsecret_actual_account_physical_replacement_after_handed_is_zero_socket(){
 let f=fixture(one_fight(),7,None,NOW).await;let accounts=f.accounts.clone();crate::transport::guildsecret_native::set_test_hook("before-socket-enter",Box::new(move|_|equal_replace(&accounts)));
 let run=execute(f,World::new(7),Fault::None).await;assert!(run.trace.writes.is_empty());assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);
}
#[tokio::test]async fn guildsecret_actual_elapsed_native_sample_refuses_before_socket_without_refresh_or_fake_clock(){
 crate::transport::guildsecret_native::set_test_hook("after-handed",Box::new(|_|std::thread::sleep(Duration::from_secs(9))));
 let run=execute(fixture(one_fight(),7,None,NOW).await,World::new(7),Fault::None).await;assert!(run.trace.writes.is_empty());assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);
}
#[tokio::test]async fn guildsecret_actual_selected_account_batch_worker_keeps_native_completed_and_pending_results(){
 for fault in[Fault::None,Fault::MissingAck]{
  let mut value=one_fight();value["sweep"]=json!(true);
  let Fixture{root:_root,source,accounts,settings:_,authority,actor,peer,native_started}=fixture(value,7,None,NOW).await;
  let store=AccountStore::new(accounts);let saved=store.snapshot().unwrap();let selection=store.select_batch(saved.revision.as_deref(),&[saved.accounts[0].id.clone()]).unwrap();
  let(service,admission,http)=authority.recruit180_into_service();http.repeat_first_pending_for_fixture(1);let controller=crate::batch::Controller::connected_recruit180_fixture(service);
  let id=controller.start(crate::batch::Request{accounts:selection,mode:crate::batch::Mode::Tasks,concurrency:1,keys:vec!["guildsecret".into()],admission}).unwrap();
  let mut peer=peer.unwrap();let mut world=World::new(7);let monitor=async{tokio::time::timeout(Duration::from_secs(95),async{loop{if !controller.snapshot().await.active{break;}tokio::time::sleep(Duration::from_millis(20)).await;}}).await.unwrap();controller.disconnect_all(&id).await.unwrap();};
  let((),(),trace)=tokio::join!(monitor,actor.unwrap().run(),peer_loop(&mut peer,&mut world,fault,native_started,&source));let snapshot=controller.snapshot().await;assert_eq!(snapshot.rows.len(),1);let row=&snapshot.rows[0];assert_eq!(row.role.rid,7);assert_eq!(row.resources_queried,0);assert_eq!(row.results.len(),1);assert_eq!(row.results[0].task,"guildsecret");
  assert_eq!(row.status,if fault==Fault::None{crate::batch::Status::Completed}else{crate::batch::Status::Pending});assert_eq!(row.results[0].done,usize::from(fault==Fault::None));assert_eq!(trace.writes.len(),1);assert_eq!(rows(&source.join("diamond_spending.sqlite3"))[0]["state"],if fault==Fault::None{"complete"}else{"wire_entered"});assert_eq!(http.completed().0,0);
 }
}
