//! Original saved sources, canonical Windows paths and real multi-key producers.
use super::*;
use super::super::festivalclaim_native_tests::guildsecret_cross_peers as free;
const NAMED:&str="原始 来源 % 空格";
pub(crate) fn assert_imported_canonical(settings:&Store,source:&Path){
 let canonical=settings.legacy_source().unwrap().unwrap();assert_eq!(canonical,source.canonicalize().unwrap());
 #[cfg(windows)]{use std::path::{Component,Prefix};assert!(matches!(canonical.components().next(),Some(Component::Prefix(prefix)) if matches!(prefix.kind(),Prefix::VerbatimDisk(_))));}
 assert!(canonical.to_string_lossy().contains(NAMED));
}
fn sweep()->Value{let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);value["max_actions"]=json!(1);value}

#[inline(never)]
fn named_fixture(params: Value, rid: u32, account: &'static str)
    -> std::pin::Pin<Box<dyn std::future::Future<Output = Fixture>>>
{
    Box::pin(fixture_tasks(params, rid, None, NOW, account, NAMED))
}

async fn named_secret(rid:u32)->(tempfile::TempDir,PathBuf){
 let f=named_fixture(json!({"guildsecret":sweep()}),rid,"canonical-secret-alias").await;assert_imported_canonical(&f.settings,&f.source);
 let run=execute(f,World::new(rid),Fault::MissingAck).await;assert_eq!(run.trace.writes.len(),1);let path=run.source.join("diamond_spending.sqlite3");assert_eq!(rows(&path)[0]["state"],"wire_entered");(run.root,path)
}
async fn canonical_free_to_secret(composite:bool,rid:u32){
 let(_donor,path)=free::pending_donor_named(rid,composite,NAMED).await;let original=fs::read(&path).unwrap();
 let f=named_fixture(json!({"guildsecret":sweep()}),7,"canonical-secret-alias").await;assert_imported_canonical(&f.settings,&f.source);
 let rewards=f.root.path().join("free-rewards-v1.sqlite3");free::copy_free(&path,&rewards,true);assert!(rewards.is_file());
 let run=execute(f,World::new(7),Fault::None).await;let economic=run.source.join("diamond_spending.sqlite3");assert!(economic.is_file());assert!(rewards.is_file());
 if rid==7{assert!(run.trace.writes.is_empty());assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);}else{assert_eq!(run.trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),vec![26805]);assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(rows(&economic)[0]["state"],"complete");}
 assert_eq!(fs::read(path).unwrap(),original);
}
#[tokio::test]async fn guildsecret_r3_canonical_verbatim_space_unicode_existing_receipts_allow_other_role_and_block_same_role(){for composite in[false,true]{for rid in[7,9]{canonical_free_to_secret(composite,rid).await;}}}
#[tokio::test]async fn guildsecret_r3_canonical_verbatim_space_unicode_existing_economic_allows_other_role_and_blocks_same_role(){for composite in[false,true]{for rid in[7,9]{let(_donor,path)=named_secret(rid).await;free::receive_guildsecret_named(&path,rid,composite,false,NAMED).await;}}}
#[tokio::test]async fn guildsecret_r3_canonical_named_same_byte_receipt_replacement_is_zero_native_mutation(){
 let(_donor,path)=free::pending_donor_named(9,false,NAMED).await;let f=named_fixture(json!({"guildsecret":sweep()}),7,"canonical-secret-alias").await;assert_imported_canonical(&f.settings,&f.source);
 let target=f.root.path().join("free-rewards-v1.sqlite3");free::copy_free(&path,&target,true);crate::transport::guildsecret_native::set_test_hook("before-socket-enter",Box::new(move|_|equal_replace(&target)));
 let run=execute(f,World::new(7),Fault::None).await;assert!(run.trace.writes.is_empty());assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);
}
#[tokio::test]async fn guildsecret_r3_canonical_named_same_byte_economic_replacement_refuses_both_original_free_senders(){for composite in[false,true]{let(_donor,path)=named_secret(9).await;free::reject_named_economic_replacement(&path,composite).await;}}
#[tokio::test]async fn guildsecret_r3_admitted_free_sender_rejects_late_foreign_first_economic_creation(){for composite in[false,true]{let(_donor,path)=named_secret(9).await;free::reject_foreign_first_economic(&path,composite).await;}}
#[tokio::test]async fn guildsecret_r3_admitted_secret_sender_never_adopts_late_foreign_first_receipt_file(){
 let(_donor,path)=free::pending_donor_named(9,false,NAMED).await;let f=named_fixture(json!({"guildsecret":sweep()}),7,"canonical-secret-alias").await;let target=f.root.path().join("free-rewards-v1.sqlite3");assert!(!target.exists());let after=target.clone();
 crate::transport::guildsecret_native::set_test_hook("before-socket-enter",Box::new(move|_|free::copy_free(&path,&target,true)));
 let run=execute(f,World::new(7),Fault::None).await;assert!(after.is_file());assert!(run.trace.writes.is_empty());assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);
}

// This peer implements only real original messages. A preceding producer must
// actually mutate and commit; no prepared Entry/Step/Summary is injected.
async fn mixed_peer(peer:&mut TcpStream,world:&mut World,started:Instant,tower_first:bool)->Trace{
 let mut trace=Trace::default();let mut tower_count=2u8;let mut tower_daily=0u8;let mut date_quota=5u8;let mut date_point=0u32;let mut sign_done=false;let mut date_started=!tower_first;
 let date_rules=crate::free_rewards::hotel_date::rules::Rules::bundled().unwrap();
 loop{let mut header=[0;4];if tokio::time::timeout(Duration::from_secs(95),peer.read_exact(&mut header)).await.expect("original mixed producer watchdog").is_err(){break;}
  let length=u32::from_be_bytes(header)as usize;assert!((2..16*1024*1024).contains(&length));let mut body=vec![0;length];if peer.read_exact(&mut body).await.is_err(){break;}let command=u16::from_be_bytes(body[..2].try_into().unwrap());if command==1197{continue;}
  let value=decoded(&Request111{command,body:body[2..].to_vec(),complete:true,signature:needs_signature(command)});trace.commands.push(command);
  let bytes=match command{
   1199=>{let elapsed=started.elapsed();frame(command,json!({"time":world.now+elapsed.as_secs()as u32+u32::from(elapsed.subsec_nanos()!=0)}))},
   // The original Tower set orders role->quota->daily->combat->wallet.
   // 10300 is its wallet query; a new10301 after combat correctly invalidates
   // that set. Date's native producer may return its role once it has begun.
   10300=>{let mut bytes=if date_started{frame(10301,world.role(Fault::None,false))}else{Vec::new()};bytes.extend(frame(10302,world.wallet.clone()));bytes},
   11320=>frame(command,json!({"result":1,"msg":"","max_tower":77,"count":tower_count,"buy_count":0,"award_list":[{"id":1,"status":0}]})),
   10400=>frame(command,json!({"quest_list":[{"id":90012,"finish":0,"accept_time":NOW-1000,"progress":[{"id":1,"finish":0,"target":0,"target_val":3,"value":tower_daily,"ext_data":[]}]}]})),
   11324=>{assert_eq!(value,json!({"tower":55}));assert!(tower_count>0);trace.writes.push((command,value));tower_count-=1;tower_daily+=1;frame(command,json!({"result":1,"msg":"","count":tower_count,"buy_count":0}))},
   20030=>frame(command,json!({"is_in_combat":0})),
   11025=>{date_started=true;let mut hero=world.heroes[0].clone();hero["bid"]=json!(10512);frame(command,json!({"sort_type":0,"num":100,"buy_num":0,"partners":[hero]}))},
   11027=>{assert_eq!(value,json!({"partner_id":10512}));frame(command,json!({"partner_id":10512,"plot_num":date_quota,"max_times":5}))},
   11023=>{assert_eq!(value,json!({"partner_bid":10512,"plot_id":103,"skip":0}));assert!(date_quota>0);date_quota-=1;trace.writes.push((command,value));frame(command,json!({"code":1,"msg":"","skip":0}))},
   11024=>{assert_eq!(value["partner_bid"],10512);let plot=value["plot_id"].as_u64().unwrap()as u32;let progress=value["progress"].as_u64().unwrap()as u32;let node=date_rules.node(plot,progress).unwrap();assert!(!node.reward.is_empty());date_point+=node.point;trace.writes.push((command,value));frame(command,json!({"code":1,"msg":"","add_point":node.point,"total_point":date_point,"rewards":node.reward.iter().map(|row|json!({"item_id":row[0],"item_num":row[1]})).collect::<Vec<_>>()}))},
   14100=>frame(command,json!({"day":if sign_done{8}else{7},"status":u8::from(sign_done)})),
   14101=>{assert!(!sign_done);sign_done=true;trace.writes.push((command,value));frame(command,json!({"code":1,"day":8,"status":1}))},
   26800=>frame(command,world.state.clone()),26810=>frame(command,json!({"vitality":world.vitality})),13518=>frame(command,world.guild.clone()),13519=>frame(command,world.members.clone()),
   10500..=10503=>frame(command,json!({"volume":100,"open_times":0,"item_list":[]})),
   26805=>{trace.writes.push((command,value));assert!(world.state["count"].as_u64().unwrap()>0);world.state["count"]=json!(world.state["count"].as_u64().unwrap()-1);world.state["hp"]=json!(world.state["hp"].as_u64().unwrap().saturating_sub(100));world.sweeps+=1;frame(command,json!({"flag":1,"msg":"accepted"}))},
   other=>panic!("unexpected original multi-key message {other}"),
  };if peer.write_all(&bytes).await.is_err(){break;}
 }trace.final_vitality=world.vitality;trace.ended=Some(Instant::now());trace
}
#[inline(never)]
fn run_mixed(params:Value,keys:Vec<String>)->std::pin::Pin<Box<dyn std::future::Future<Output=Run>>>{Box::pin(async move{
 let f=named_fixture(params,7,"recruit71").await;assert_imported_canonical(&f.settings,&f.source);assert!(!f.source.join("diamond_spending.sqlite3").exists());
 let Fixture{root,source,accounts:_,settings,authority,actor,peer,native_started}=f;let(service,execution,http)=authority.arena315_into_service().await;let mut peer=peer.unwrap();let mut world=World::new(7);
 let tower_first=keys.first().is_some_and(|key|key=="tower");
 let caller=async{let result=service.run_admitted_tasks(keys,7,7,"ns_300".into(),execution).await;service.disconnect().await;result};
 let(batch,(),trace)=tokio::join!(Box::pin(caller),Box::pin(actor.unwrap().run()),mixed_peer(&mut peer,&mut world,native_started,tower_first));assert_eq!(http.completed().0,0);eprintln!("[guildsecret-mixed-result] batch={batch:?}");Run{batch,trace,root,source,settings}
})}
#[tokio::test]async fn guildsecret_r3_original_multikey_tower_first_creates_economic_then_date_finishes_its_real_canonical_run(){
 let run=run_mixed(json!({"tower":{"times":1,"max_buy":0,"daily_only":false,"sweep_to":55,"dry_run":false,"mode":"sweep"},"date":{"partner":10512,"plot":103,"skip":false,"times":1,"dry_run":false}}),vec!["tower".into(),"date".into()]).await;
 let batch=run.batch.as_ref().unwrap();assert_eq!(batch.results.iter().map(|row|row.task).collect::<Vec<_>>(),vec!["tower","date"]);assert!(batch.results.iter().all(|row|row.kind==Kind::Completed&&row.done==1));assert!(batch.remaining.is_empty());
 let writes=run.trace.writes.iter().map(|(command,_)|*command).collect::<Vec<_>>();assert_eq!(writes[0],11324);assert_eq!(writes.iter().filter(|c|**c==11023).count(),1);assert_eq!(writes.iter().filter(|c|**c==11024).count(),4);
 let db=Connection::open_with_flags(run.source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM tower_sweeps WHERE state='confirmed'",[],|r|r.get(0)).unwrap(),1);
 let free=Connection::open_with_flags(run.root.path().join("free-rewards-v1.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();assert_eq!(free.query_row::<u32,_,_>("SELECT COUNT(*) FROM hotel_date_runs WHERE state='confirmed'",[],|r|r.get(0)).unwrap(),1);
}
#[tokio::test]
pub(crate) async fn activation_secret_then_sign(){
 assert_eq!(crate::tasks::ENABLED.get(66),Some(&"guildsecret"));let run=run_mixed(json!({"guildsecret":sweep(),"sign":{"dry_run":false}}),vec!["guildsecret".into(),"sign".into()]).await;
 let batch=run.batch.as_ref().unwrap();assert_eq!(batch.results.iter().map(|row|row.task).collect::<Vec<_>>(),vec!["guildsecret","sign"]);assert!(batch.results.iter().all(|row|row.kind==Kind::Completed&&row.done==1));assert!(batch.remaining.is_empty());assert_eq!(run.trace.writes.iter().map(|(command,_)|*command).collect::<Vec<_>>(),vec![26805,14101]);
 assert_eq!(rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");let free=Connection::open_with_flags(run.root.path().join("free-rewards-v1.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();assert_eq!(free.query_row::<u32,_,_>("SELECT COUNT(*) FROM free_reward_receipts WHERE task='sign' AND state='confirmed'",[],|r|r.get(0)).unwrap(),1);
}
