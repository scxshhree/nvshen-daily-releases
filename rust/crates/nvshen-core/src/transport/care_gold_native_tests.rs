//! Real saved-profile reservation, admitted scheduler time and native free sender.
use super::*;
use super::super::super::Fixture as BaseFixture;
use crate::care::runtime_store::Store as RuntimeStore;
async fn gold_peer(peer:&mut TcpStream,started:Instant,unknown:bool)->Vec<u16>{let mut commands=Vec::new();let mut used=0u8;loop{let mut header=[0;4];if tokio::time::timeout(Duration::from_secs(120),peer.read_exact(&mut header)).await.unwrap().is_err(){break;}let n=u32::from_be_bytes(header)as usize;let mut bytes=vec![0;n];if peer.read_exact(&mut bytes).await.is_err(){break;}let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197{continue;}commands.push(command);let value=decoded(&Request111{command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)});let response=match command{
1199=>frame(command,native(command,json!({"time":NOW+started.elapsed().as_secs()as u32}))),
10300=>{let mut out=frame(10301,native(10301,json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80})));out.extend(frame(10302,native(10302,json!({"lev":80,"gold":10000,"red_gold":0,"coin":20000+100*u32::from(used)}))));out},
23606=>frame(command,native(command,json!({"ref_time":100,"camp_type":0,"list":[{"id":1,"price":0,"gain":100,"num":used,"max":2},{"id":2,"price":20,"gain":200,"num":0,"max":10},{"id":3,"price":50,"gain":500,"num":0,"max":10}]}))),
23607=>{assert_eq!(value,json!({"id":1}));if unknown{continue;}used+=1;frame(command,native(command,json!({"code":1,"id":1,"msg":"free"})))},
_=>panic!("unexpected scheduled point-gold native {command} {value}"),};if peer.write_all(&response).await.is_err(){break;}}commands}
#[inline(never)]fn gold_case(unknown:bool,local:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>>{Box::pin(async move{
    let (root,source,accounts,settings)=if local {
        let root=tempfile::tempdir().unwrap();
        let source=root.path().join("legacy");
        let accounts=root.path().join("accounts.protected");
        let mut row=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);
        row.binding=Some(Binding{rid:7,server_id:"ns_300".into(),name:"Fixture".into()});
        AccountStore::new(accounts.clone()).add(None,row).unwrap();
        let settings=Store::new(root.path().join("settings.protected"));
        let saved=settings.create_local_workspace(None).unwrap();
        settings.save_task(saved.revision.as_deref(),"goldtouch",json!({"dry_run":true,"do_base":false})).unwrap();
        (root,source,accounts,settings)
    }else{
        let fixture=fixture(json!({"goldtouch":{"dry_run":true,"do_base":false,"do_adv":true,"future":{"false":false,"zero":0}},"dispatch":{"max_orders":0,"claim_first":false,"dry_run":true}}),7,NOW,None).await;
        let Fixture{root,source,accounts,settings,authority,actor,peer,..}=fixture;drop((authority,actor,peer));
        (root,source,accounts,settings)
    };
    let saved=settings.snapshot().unwrap();let mut care=saved.care;for key in["daily","gem","exploration","dispatch"]{care[key]["enabled"]=json!(false);}care["dispatch"]["idle_enabled"]=json!(false);care["goldtouch"]["enabled"]=json!(true);care["goldtouch"]["interval_min"]=json!(15);settings.save_care(saved.revision.as_deref(),None,care).unwrap();
    let f=BaseFixture::bind(root,source,accounts.clone(),settings,Purpose::Manual).await;let BaseFixture{root,source,settings,authority,actor,peer,native_started,..}=f;let(service,execution,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(2);
    let store=AccountStore::new(accounts);let all=store.snapshot().unwrap();let selection=store.select_batch(all.revision.as_deref(),&[all.accounts[0].id.clone()]).unwrap();let guard=selection.guard_for(&all.accounts[0].id).unwrap().unwrap();let role=crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    service.recruit180_connected_guard_fixture(guard.clone()).await.unwrap();
    let read=execution.preflight_all_dispatch_reads(&[("recruit71".into(),"gjx".into(),role.clone())],crate::dispatch_plan::Entry::Maintenance).unwrap().selected(&execution,"recruit71","gjx",&role).unwrap().bind_account_guard(Some(guard.clone())).unwrap();
    let bytes=if local {None}else{Some(fs::read(source.join("task_params.json")).unwrap())};let protected=fs::read(root.path().join("settings.protected")).unwrap();let runtime=RuntimeStore::new(root.path().join("caretaker.protected")).unwrap();runtime.set_enabled(None,true).unwrap();let mut peer=peer.unwrap();
    let caller=async{
        let clock=service.scheduler_time(7,execution.clone(),read).await.unwrap();let saved=settings.snapshot().unwrap();let before=runtime.snapshot().unwrap();let at=clock.fresh_seconds().unwrap();let plan=before.plan_native_complete_v8(&all.accounts,&saved.care,at,&execution.daily_complete_original().unwrap()).unwrap().unwrap();assert_eq!(plan.kind(),"goldtouch");
        let selected=execution.prepare_caretaker_source(&selection,&saved.care,CancellationToken::new()).unwrap();let reservation=runtime.reserve_selected(before.revision.as_deref(),&plan,&selection).unwrap();let bound=runtime.bind_exploration(&reservation,&plan,&selected,&selection,&clock).unwrap();let owner=bound.select(guard,"recruit71","gjx",&role).unwrap();let selected=selected.with_exploration(owner.clone()).unwrap();
        let batch=service.run_prepared_tasks(vec!["goldtouch".into()],7,7,"ns_300".into(),selected).await.unwrap();assert_eq!(batch.results[0].done,if unknown{0}else{2},"{}",batch.results[0].detail);assert_eq!(batch.results[0].kind,if unknown{Kind::Pending}else{Kind::Completed});
        let after=bound.settle(&reservation).unwrap();let id=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();let row=&after.ledger.value()["roles"][&id];assert_eq!(row["goldtouch_state"],if unknown{"blocked"}else{"done"});assert!(row["goldtouch_next_at"].as_f64().unwrap()>=(at+900)as f64);assert_eq!(row.get("goldtouch_success_at").is_some(),!unknown);
        assert!(after.plan_native_complete_v8(&all.accounts,&saved.care,at+1,&execution.daily_complete_original().unwrap()).unwrap().is_none());service.disconnect().await;
    };
    let((),(),commands)=tokio::join!(Box::pin(caller),Box::pin(actor.unwrap().run()),Box::pin(gold_peer(&mut peer,native_started,unknown)));assert_eq!(commands.iter().filter(|c|**c==23607).count(),if unknown{1}else{2});assert!(!commands.iter().any(|c|[13004,30703].contains(c)));
    if let Some(bytes)=bytes {assert_eq!(fs::read(source.join("task_params.json")).unwrap(),bytes);}
    else {assert!(!source.join("task_params.json").exists());assert_eq!(fs::read(source.join("unattended.lock")).unwrap(),b"");}
    assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),protected);assert_eq!(http.completed().0,0);
})}
#[tokio::test]async fn care_periodic_gold_saved_false_manual_row_still_uses_original_caretaker_free_only_and_cadence(){gold_case(false,false).await;}
#[tokio::test]async fn care_periodic_gold_actual_unknown_stays_blocked_without_paid_or_second_free_send(){gold_case(true,false).await;}
#[tokio::test]async fn care_periodic_gold_local_workspace_uses_free_only_and_cadence(){gold_case(false,true).await;}
#[tokio::test]async fn care_periodic_gold_local_workspace_unknown_keeps_original_reservation_outcome(){gold_case(true,true).await;}

#[test]
fn care_periodic_gold_local_workspace_rejects_missing_or_equal_byte_replacement_lock(){
    let root=tempfile::tempdir().unwrap();
    let settings=Store::new(root.path().join("settings.protected"));
    let saved=settings.create_local_workspace(None).unwrap();
    let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let original=execution.daily_complete_original().unwrap();
    let lock=original.source().unwrap().join("unattended.lock");
    let retained=lock.with_extension("retained");
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let held=crate::legacy_admission::Guard::acquire_scheduled_gold(&original,&identity).unwrap();
    drop(held);
    fs::rename(&lock,&retained).unwrap();
    assert!(crate::legacy_admission::Guard::acquire_scheduled_gold(&original,&identity).is_err());
    assert!(!lock.exists());
    fs::write(&lock,b"").unwrap();
    assert!(crate::legacy_admission::Guard::acquire_scheduled_gold(&original,&identity).is_err());
    assert_eq!(fs::read(retained).unwrap(),b"");
    assert!(!root.path().join("free-rewards-v1.sqlite3").exists());
}
