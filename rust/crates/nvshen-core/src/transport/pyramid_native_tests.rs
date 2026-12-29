//! Real existing service/Actor/TCP/SQLite/Store definitions. UNCOMPILED/UNRUN.
use super::*;
use crate::free_rewards::Kind;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Fault{None,MissingAck,Rejected,DuplicateAck,NoCounter,NoReward,WrongSlot,WrongCamp,Expired,CrossDay,ForeignRole,GoldDip,TicketDebit,ExtraReward,Partial,Malformed,DuplicateState,LateBag,MissingHoliday}
struct World{rid:u32,now:u32,camp:u32,slot:u32,used:bool,open:bool,bags:std::collections::BTreeMap<u16,Vec<Value>>,wallet:Value,role:Value,queries:u32,draws:u32,end:u32,end_observer:Option<std::sync::Arc<std::sync::atomic::AtomicU32>>}
fn item(command:u16,id:u32,bid:u32,count:u32)->Value{
    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv[&command.to_string()].iter().find(|f|f.name=="item_list").unwrap().fields;
    let mut value=defaults(fields);value["id"]=json!(id);value["base_id"]=json!(bid);value["quantity"]=json!(count);value["pos"]=json!(id);value["bind"]=json!(1);value
}
fn push_row(value:&Value,storage:u32)->Value{
    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["10512"].iter().find(|f|f.name=="item_list").unwrap().fields;
    let mut result=defaults(fields);result.as_object_mut().unwrap().extend(value.as_object().unwrap().clone());result["storage"]=json!(storage);result
}
impl World{
    fn new(rid:u32)->Self{Self{rid,now:NOW,camp:260137,slot:6,used:false,open:true,bags:std::collections::BTreeMap::from([(10500,vec![item(10500,11,720009,100),item(10500,12,10403,10)]),(10501,vec![]),(10502,vec![]),(10503,vec![])]),
        wallet:data(10302,json!({"lev":80,"gold":10000,"red_gold":100,"coin":20000})),role:data(10301,json!({"rid":rid,"srv_id":"ns_300","name":"Fixture","lev":80})),queries:0,draws:0,end:NOW+7200,end_observer:None}}
    fn event(&self)->Value{json!({"holiday_list":if self.open{vec![data_event(self.camp)]}else{vec![]}})}
    fn state(&self)->Value{json!({"end_time":3600,"cnt":u32::from(self.used),"list":if self.used{vec![json!({"id":self.slot})]}else{vec![]}})}
    fn award(&mut self,fault:Fault)->Vec<u8>{
        self.draws+=1;if fault!=Fault::NoCounter{self.used=true;}
        if fault!=Fault::NoReward{let rules=crate::pyramid::Rules::bundled().unwrap();for(bid,count)in rules.rewards(self.camp,self.slot).unwrap(){
            if let Some(label)=rules.asset_labels.get(&bid){self.wallet[label]=json!(self.wallet[label].as_u64().unwrap()+count);}else{
                let command=if bid>=200000000{10501}else{10500};let bag=self.bags.get_mut(&command).unwrap();
                if let Some(row)=bag.iter_mut().find(|v|v["base_id"]==bid){row["quantity"]=json!(row["quantity"].as_u64().unwrap()+count);}else{let mut row=item(command,100,bid,count as u32);
                    if command==10501{row["gemstones"]=json!([{"lev":1}]);row["holy_eqm_attr"]=json!([{"pos":1,"attr_id":1,"attr_val":1}]);}bag.push(row);}
            }
        }}
        if fault==Fault::TicketDebit{self.bags.get_mut(&10500).unwrap()[0]["quantity"]=json!(0);}
        if fault==Fault::ExtraReward{self.bags.get_mut(&10500).unwrap().push(item(10500,200,10415,1));}
        let mut push=Vec::new();
        if fault==Fault::GoldDip{push.extend(frame(10305,json!({"assets":[{"label":3,"val":9999}]})));push.extend(frame(10305,json!({"assets":[{"label":3,"val":10000}]})));}
        if fault==Fault::ForeignRole{let mut role=self.role.clone();role["rid"]=json!(self.rid+1);push.extend(frame(10301,role));}
        if fault==Fault::CrossDay{self.now+=86400;}
        if fault==Fault::WrongCamp{self.camp=260168;}
        if fault==Fault::WrongSlot{self.slot=5;}
        push
    }
}
fn data_event(camp:u32)->Value{
    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["16601"].iter().find(|f|f.name=="holiday_list").unwrap().fields;
    let mut value=defaults(fields);value["bid"]=json!(993105);value["camp_id"]=json!(camp);value["panel_type"]=json!(207);value["cli_type"]=json!(55);value["remain_sec"]=json!(3600);value
}
#[derive(Default)]
struct Trace{commands:Vec<u16>,writes:Vec<Value>}
async fn peer_loop(peer:&mut TcpStream,world:&mut World,fault:Fault,started:Instant)->Trace{
    let mut trace=Trace::default();let mut baseline=false;
    loop{
        let mut head=[0;4];if tokio::time::timeout(Duration::from_secs(180),peer.read_exact(&mut head)).await.expect("original fixture watchdog").is_err(){break;}
        let length=u32::from_be_bytes(head)as usize;assert!((2..16*1024*1024).contains(&length));let mut bytes=vec![0;length];if peer.read_exact(&mut bytes).await.is_err(){break;}
        let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197{continue;}
        trace.commands.push(command);let request=Request111{command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)};let values=decoded(&request);
        let mut reply=match command{
            1199=>frame(1199,json!({"time":world.now+started.elapsed().as_secs()as u32})),
            16601=>frame(16601,world.event()),
            16605=>{assert_eq!(values,json!({"bid_list":[{"bid":993105}]}));
                if world.end==0 {
                    // The actual complete15-read snapshot precedes the final
                    // SQL hook. Keep this fixed native activity expiry alive
                    // through that read, then expire during its bounded wait.
                    world.end=world.now+started.elapsed().as_secs()as u32+11;
                }
                if let Some(observer)=&world.end_observer {observer.store(world.end,std::sync::atomic::Ordering::SeqCst);}
                frame(16605,json!({"status":[{"bid":993105,"code":1,"end_time":world.end}]}))},
            30111=>{world.queries+=1;let mut value=world.state();if fault==Fault::Expired&&world.draws>0{value["end_time"]=json!(0);}
                let mut bytes=frame(30111,value);if fault==Fault::DuplicateState&&world.draws==0{bytes.extend(bytes.clone());}bytes},
            10500..=10503=>frame(command,json!({"volume":1000,"open_times":0,"item_list":world.bags[&command]})),
            10302=>frame(10302,world.wallet.clone()),
            10400=>frame(10400,json!({"quest_list":crate::tasks::daily_task_ids().into_iter().map(|id|json!({"id":id,"finish":2,"progress":[],"accept_time":10})).collect::<Vec<_>>()})),
            20300=>frame(20300,json!({"activity_box":([25,50,75,100].map(|activity|json!({"activity":activity})).to_vec())})),
            10300=>{let mut bytes=frame(10301,world.role.clone());bytes.extend(frame(10302,world.wallet.clone()));
                if fault==Fault::LateBag&&world.draws>0{let mut row=world.bags[&10500][0].clone();row["quantity"]=json!(1);bytes.extend(frame(10512,json!({"item_list":[push_row(&row,1)]})));}bytes},
            30112=>{assert_eq!(values,json!({}));trace.writes.push(values);if fault==Fault::MissingAck{world.draws+=1;continue;}
                if fault==Fault::Rejected{world.draws+=1;frame(30112,json!({"code":0,"msg":"fixture rejected"}))}else{let push=world.award(fault);let mut bytes=frame(30112,json!({"code":1,"msg":"fixture accepted"}));if fault==Fault::DuplicateAck{bytes.extend(bytes.clone());}bytes.extend(push);bytes}},
            _=>panic!("unexpected Pyramid command {command}"),
        };
        if command==1199&&!baseline{baseline=true;if fault!=Fault::MissingHoliday{let mut prefix=frame(10350,json!({"holiday_assets":[{"id":700001,"val":100}]}));prefix.extend(reply);reply=prefix;}}
        if command==30111&&world.draws==0&&matches!(fault,Fault::Partial|Fault::Malformed){
            if fault==Fault::Partial{peer.write_all(&reply[..reply.len()-1]).await.unwrap();}else{peer.write_all(&codec::frame(30111,&[0]).unwrap()).await.unwrap();}continue;
        }
        if peer.write_all(&reply).await.is_err(){break;}
    }trace
}
fn options()->Value{json!({"pyramid_only":true,"bids":[993105],"generic_only":false,"dry_run":false,"free_pyramid":true})}
async fn fixture(options:Value,rid:u32,shared:Option<PathBuf>,epoch:u32)->Fixture{
    fixture_account(options,rid,shared,epoch,"recruit71").await
}
async fn fixture_account(options:Value,rid:u32,shared:Option<PathBuf>,epoch:u32,account:&str)->Fixture{
    let root=tempfile::tempdir().unwrap();let existing=shared.is_some();let source=shared.unwrap_or_else(||root.path().join("legacy"));
    if !existing{fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"arena":options235(0),"actclaim":options})).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();}
    let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();
    let directory=root.path().join("accounts");fs::create_dir(&directory).unwrap();let accounts=directory.join("accounts.protected");let store=AccountStore::new(accounts.clone());
    let mut row=NewAccount::temporary(account.into(),"synthetic-password".into(),Channel::Gjx);row.binding=Some(Binding{rid,server_id:"ns_300".into(),name:"Fixture".into()});
    let saved=store.add(None,row).unwrap();let id=saved.accounts[0].id.clone();let selected=store.select_batch(saved.revision.as_deref(),&[id.clone()]).unwrap();let guard=selected.guard_for(&id).unwrap().unwrap();
    let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,epoch).await;
    actor.heartbeat_interval=Duration::from_secs(600);let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role=crate::login::gateway::Role{rid,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    let authority=if account=="recruit71"{authority}else{authority.economic_combination_saved_account(&root.path().join("leases"),account).await};
    Fixture{root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}
struct Run{batch:Result<crate::tasks::Batch,String>,trace:Trace,root:tempfile::TempDir,source:PathBuf,accounts:PathBuf,settings:Store}
#[inline(never)]
fn public(fixture:Fixture,world:World,fault:Fault)->std::pin::Pin<Box<dyn std::future::Future<Output=Run>>>{Box::pin(public_inner(fixture,world,fault))}
async fn public_inner(fixture:Fixture,mut world:World,fault:Fault)->Run{
    let _gate=crate::tasks::recruit_entry180_fixture::PyramidEntry::enter();let Fixture{root,source,accounts,settings,authority,actor,peer,native_started}=fixture;
    let(service,execution,_http)=authority.arena315_into_service().await;let mut peer=peer.unwrap();let rid=world.rid;
    let queued=async{assert!(service.run_tasks(vec!["actclaim".into()],7,rid,"ns_300".into(),execution.reward_admission().clone()).await.is_err());
        let batch=service.run_admitted_tasks(vec!["actclaim".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;batch};
    let(batch,(),trace)=tokio::join!(Box::pin(queued),actor.unwrap().run(),Box::pin(peer_loop(&mut peer,&mut world,fault,native_started)));Run{batch,trace,root,source,accounts,settings}
}
fn records(path:&Path)->Vec<Value>{
    if !path.exists(){return vec![];}let db=Connection::open(path).unwrap();let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='pyramid_attempts_v1')",[],|r|r.get(0)).unwrap();if !exists{return vec![];}
    let mut statement=db.prepare("SELECT record_json FROM pyramid_attempts_v1 ORDER BY rowid").unwrap();let result=statement.query_map([],|r|r.get::<_,String>(0)).unwrap().map(|v|serde_json::from_str(&v.unwrap()).unwrap()).collect();result
}
fn receipt_path(source:&Path,rid:u32)->PathBuf{source.join("pyramid_free_receipts").join(format!("{}.json",crate::legacy_giftcode::role_digest(rid,"ns_300").unwrap()))}
fn legacy(source:&Path,rid:u32,pending:Value,completed:Value){let path=receipt_path(source,rid);fs::create_dir_all(path.parent().unwrap()).unwrap();fs::write(path,serde_json::to_vec(&json!({"version":1,"role":[rid,"ns_300"],"pending":pending,"completed":completed})).unwrap()).unwrap();}
#[tokio::test]
async fn pyramid_public_exact_first_item_free_keeps_original_bytes_and_no_diamond_entry(){
    let fixture=fixture(options(),7,None,NOW).await;let old=fs::read(fixture.source.join("task_params.json")).unwrap();let protected=fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let run=public(fixture,World::new(7),Fault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,1);assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(run.trace.writes,vec![json!({})]);assert!(batch.remaining.is_empty());
    assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),old);assert_eq!(fs::read(run.root.path().join("settings.protected")).unwrap(),protected);
    let rows=records(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["known"]["facts"]["slot"],6);
    let receipt:Value=serde_json::from_slice(&fs::read(receipt_path(&run.source,7)).unwrap()).unwrap();assert!(receipt["pending"].is_null());assert_eq!(receipt["completed"]["slot"],6);
    assert_eq!(Connection::open(run.source.join("diamond_spending.sqlite3")).unwrap().query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|r|r.get(0)).unwrap(),0);
}
#[tokio::test]
async fn pyramid_public_equipment_and_diamond_slots_confirm_full_bags_and_all_assets(){
    for slot in [1,2]{let mut world=World::new(7);world.slot=slot;let run=public(fixture(options(),7,None,NOW).await,world,Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,1,"slot {slot}");assert_eq!(run.trace.writes.len(),1);let rows=records(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows[0]["known"]["facts"]["allLootVerified"],true);}
}
#[tokio::test]
async fn pyramid_false_empty_and_preview_preserve_zero_write_and_no_statistics_creation(){
    for case in 0..3{let mut value=options();match case{0=>value["free_pyramid"]=json!(false),1=>value["bids"]=json!([]),_=>value["dry_run"]=json!(true)};
        let run=public(fixture(value,7,None,NOW).await,World::new(7),Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(!run.source.join("diamond_spending.sqlite3").exists());
        if case<2{assert!(run.trace.commands.is_empty());assert!(!run.source.join("pyramid_free_receipts").exists());}else{assert!(run.trace.commands.contains(&30111));}}
}
#[tokio::test]
async fn pyramid_unopened_and_free_already_used_never_query_resources_or_draw(){
    for used in [false,true]{let mut world=World::new(7);world.used=used;world.open=used;let run=public(fixture(options(),7,None,NOW).await,world,Fault::None).await;
        assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(!run.trace.commands.contains(&10500));}
}
#[tokio::test]
async fn pyramid_ack_alone_wrong_slot_batch_count_rewards_and_deadline_remain_pending(){
    for fault in [Fault::MissingAck,Fault::Rejected,Fault::DuplicateAck,Fault::NoCounter,Fault::NoReward,Fault::WrongSlot,Fault::WrongCamp,Fault::Expired,Fault::CrossDay,Fault::ForeignRole]{
        let run=public(fixture(options(),7,None,NOW).await,World::new(7),fault).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,0,"{fault:?}");assert_eq!(batch.results[0].kind,Kind::Pending,"{fault:?}");assert_eq!(run.trace.writes.len(),1);assert_ne!(records(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");
        assert!(!serde_json::from_slice::<Value>(&fs::read(receipt_path(&run.source,7)).unwrap()).unwrap()["pending"].is_null());}
}
#[tokio::test]
async fn pyramid_gross_diamond_dip_ticket_debit_unrelated_credit_and_late_bag_never_settle(){
    for fault in [Fault::GoldDip,Fault::TicketDebit,Fault::ExtraReward,Fault::LateBag]{let run=public(fixture(options(),7,None,NOW).await,World::new(7),fault).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,0);assert_eq!(batch.results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);}
}
#[tokio::test]
async fn pyramid_partial_malformed_duplicate_and_missing_login_holiday_close_read_without_draw(){
    for fault in [Fault::Partial,Fault::Malformed,Fault::DuplicateState,Fault::MissingHoliday]{let run=public(fixture(options(),7,None,NOW).await,World::new(7),fault).await;assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(records(&run.source.join("diamond_spending.sqlite3")).is_empty());}
}
#[tokio::test]
async fn pyramid_original_legacy_pending_and_completed_fence_do_not_restart_free_draw(){
    for completed in [false,true]{let fixture=fixture(options(),7,None,NOW).await;legacy(&fixture.source,7,if completed{Value::Null}else{json!({"camp_id":260137,"end_time":NOW+7200,"day":1})},if completed{json!({"camp_id":260137,"end_time":NOW+7200,"slot":6})}else{Value::Null});
        let old=fs::read(receipt_path(&fixture.source,7)).unwrap();let run=public(fixture,World::new(7),Fault::None).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);assert!(run.trace.writes.is_empty());assert_eq!(fs::read(receipt_path(&run.source,7)).unwrap(),old);}
}
#[tokio::test]
async fn pyramid_old_unknown_blocks_same_role_next_day_while_other_role_same_database_runs(){
    let unknown=public(fixture(options(),7,None,NOW).await,World::new(7),Fault::MissingAck).await;let old=records(&unknown.source.join("diamond_spending.sqlite3"));
    let mut later=World::new(7);later.now=NOW+86400;let retry=public(fixture(options(),7,Some(unknown.source.clone()),NOW+86400).await,later,Fault::None).await;
    assert_eq!(retry.batch.unwrap().results[0].kind,Kind::Pending);assert!(retry.trace.writes.is_empty());assert_eq!(records(&unknown.source.join("diamond_spending.sqlite3")),old);
    let other=public(fixture(options(),9,Some(unknown.source.clone()),NOW).await,World::new(9),Fault::None).await;assert_eq!(other.batch.unwrap().results[0].done,1);assert_eq!(records(&unknown.source.join("diamond_spending.sqlite3"))[0],old[0]);
}
#[tokio::test]
async fn pyramid_each_commit_preserves_original_not_sent_or_unknown_and_completed_prefix(){
    for phase in ["reserved","handed","wire_entered","ack","complete"]{let fixture=fixture(options(),7,None,NOW).await;let params=fixture.source.join("task_params.json");
        crate::transport::pyramid_native::set_commit_fixture(phase,Box::new(move||equal_replace(&params)));
        let run=public(fixture,World::new(7),Fault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,usize::from(phase=="complete"),"{phase}");assert_eq!(run.trace.writes.len(),usize::from(matches!(phase,"ack"|"complete")),"{phase}");
        let rows=records(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);if phase=="complete"{assert_eq!(rows[0]["state"],"complete");}else if phase!="ack"{assert_eq!(rows[0]["state"],"not_sent");}}
}
#[tokio::test]
async fn pyramid_sql_wait_rechecks_cancel_before_actual_socket_entry(){
    let fixture=fixture(options(),7,None,NOW).await;let path=fixture.source.join("diamond_spending.sqlite3");let(done,wait)=std::sync::mpsc::channel();
    crate::transport::pyramid_native::set_test_hook("wire-sql",Box::new(move|cancel|{let db=Connection::open(&path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));cancel.cancel();db.execute_batch("ROLLBACK").unwrap();done.send(()).unwrap();});}));
    let run=public(fixture,World::new(7),Fault::None).await;wait.recv_timeout(Duration::from_secs(5)).unwrap();assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert_eq!(records(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"not_sent");
}
#[tokio::test]
async fn pyramid_receipt_cleanup_failure_keeps_confirmed_native_result_once(){
    let fixture=fixture(options(),7,None,NOW).await;let target=receipt_path(&fixture.source,7);let changed=target.clone();
    crate::transport::pyramid_native::set_test_hook("before-receipt-clear",Box::new(move|_|equal_replace(&changed)));
    let run=public(fixture,World::new(7),Fault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(records(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");assert!(!serde_json::from_slice::<Value>(&fs::read(target).unwrap()).unwrap()["pending"].is_null());
}
#[tokio::test]
async fn pyramid_pending_and_receipt_roots_block_update_and_source_switch_without_second_lock(){
    let run=public(fixture(options(),7,None,NOW).await,World::new(7),Fault::MissingAck).await;let saved=run.settings.snapshot().unwrap();let old=records(&run.source.join("diamond_spending.sqlite3"));
    assert!(run.settings.guildboss_replacement_guard().is_err());let other=run.root.path().join("other");fs::create_dir(&other).unwrap();fs::write(other.join("task_params.json"),b"{}").unwrap();assert!(run.settings.import_folder(saved.revision.as_deref(),&other).is_err());assert_eq!(records(&run.source.join("diamond_spending.sqlite3")),old);
}
#[tokio::test]
async fn pyramid_dirty_sql_schema_is_rejected_before_actual_draw(){
    for sql in ["CREATE TABLE pyramid_attempts_v1(id TEXT)","CREATE TABLE pyramid_attempts_v1 (id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,record_json TEXT NOT NULL);CREATE INDEX extra_pyramid ON pyramid_attempts_v1(identity)"]{
        let fixture=fixture(options(),7,None,NOW).await;Connection::open(fixture.source.join("diamond_spending.sqlite3")).unwrap().execute_batch(sql).unwrap();let run=public(fixture,World::new(7),Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());}
}
#[tokio::test]
async fn pyramid_same_role_alias_journal_retains_unknown_without_affecting_other_role(){
    let run=public(fixture(options(),7,None,NOW).await,World::new(7),Fault::MissingAck).await;let path=run.source.join("diamond_spending.sqlite3");let old=records(&path);
    let alias=crate::spending::identity("different-account-alias","obug",7,"ns_300").unwrap();let same=crate::economic::Journal::for_role(&path,&alias,7,"ns_300").unwrap();assert!(same.pyramid_pending().unwrap());assert_eq!(same.check_admission(crate::economic::Domain::Donation),Err(crate::economic::Error::Pending));
    let other=crate::spending::identity("another-role","obug",9,"ns_300").unwrap();assert!(!crate::economic::Journal::for_role(&path,&other,9,"ns_300").unwrap().pyramid_pending().unwrap());assert_eq!(records(&path),old);
}
#[tokio::test]
async fn pyramid_completed_native_journal_fences_rolled_back_legacy_and_server_state(){
    let run=public(fixture(options(),7,None,NOW).await,World::new(7),Fault::None).await;let old=records(&run.source.join("diamond_spending.sqlite3"));
    // Simulate an old external receipt restore inside the isolated fixture.
    fs::remove_file(receipt_path(&run.source,7)).unwrap();let again=public(fixture(options(),7,Some(run.source.clone()),NOW).await,World::new(7),Fault::None).await;
    assert_eq!(again.batch.unwrap().results[0].kind,Kind::Pending);assert!(again.trace.writes.is_empty());assert_eq!(records(&run.source.join("diamond_spending.sqlite3")),old);
}
#[tokio::test]
async fn pyramid_old_lock_and_tmp_are_preserved_and_never_become_send_authority(){
    for suffix in ["lock","tmp"]{let fixture=fixture(options(),7,None,NOW).await;legacy(&fixture.source,7,Value::Null,Value::Null);let target=receipt_path(&fixture.source,7).with_extension(suffix);fs::write(&target,b"").unwrap();
        let run=public(fixture,World::new(7),Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert_eq!(fs::read(target).unwrap(),b"");}
}

#[path="pyramid_revision_tests.rs"]
mod revision;

async fn revision_daily_fixture(local:bool)->Fixture{
    let rid=7;let epoch=NOW;
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");
    let settings=Store::new(root.path().join("settings.protected"));
    let saved=if local {
        settings.create_local_workspace(None).unwrap()
    } else {
        fs::create_dir(&source).unwrap();
        fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"arena":options235(0),"actclaim":options()})).unwrap()).unwrap();
        fs::write(source.join("unattended.lock"),b"").unwrap();
        settings.import_folder(None,&source).unwrap()
    };
    let mut care=saved.care;
    care["daily"]["enabled"]=json!(true);care["daily"]["time"]=json!("00:00");care["daily"]["catch_up"]=json!(true);
    for key in ["gem","goldtouch","exploration","dispatch"]{care[key]["enabled"]=json!(false);}care["dispatch"]["idle_enabled"]=json!(false);
    settings.save_care(saved.revision.as_deref(),None,care).unwrap();
    let directory=root.path().join("accounts");fs::create_dir(&directory).unwrap();let accounts=directory.join("accounts.protected");let store=AccountStore::new(accounts.clone());
    let mut row=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);row.binding=Some(Binding{rid,server_id:"ns_300".into(),name:"Fixture".into()});
    let saved=store.add(None,row).unwrap();let id=saved.accounts[0].id.clone();let selected=store.select_batch(saved.revision.as_deref(),&[id.clone()]).unwrap();let guard=selected.guard_for(&id).unwrap().unwrap();
    let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let(session,mut actor,mut peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,epoch).await;
    // The real finalizer reads current activity before Pyramid's own10300.
    // Seed the original login's complete native asset frame through this same
    // TCP peer; all13 submitted daily objectives represent135 actual activity.
    let mut assets=World::new(rid).wallet;assets["activity"]=json!(135);
    peer.write_all(&frame(10302,assets)).await.unwrap();
    let input=actor.stonedun_reads.input_counter();
    let packet=stonedun_native_read::read_observed_packet(&mut actor.stream,&mut actor.buffer,&actor.codec,&mut actor.sequence,&input).await.unwrap();
    assert_eq!(packet.command,10302);actor.remember(packet).unwrap();
    actor.heartbeat_interval=Duration::from_secs(600);let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role=crate::login::gateway::Role{rid,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    Fixture{root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}
#[path="pyramid_daily_revision_tests.rs"]
mod daily_revision;

#[tokio::test]
async fn combination_pyramid_unknown_blocks_all_real_reserve_and_foreign_checks_across_role_alias(){
    let run=public(fixture(options(),7,None,NOW).await,World::new(7),Fault::MissingAck).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);
    let path=run.source.join("diamond_spending.sqlite3");let before=fs::read(&path).unwrap();
    crate::economic::assert_combination_pending_original(&path,7,"ns_300",true);
    crate::economic::assert_combination_pending_original(&path,9,"ns_300",false);
    assert_eq!(fs::read(&path).unwrap(),before);assert!(run.settings.guildboss_replacement_guard().is_err());
}

#[inline(never)]
fn combination_pyramid_service_case(unknown:bool,local:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>> {Box::pin(async move{
    use crate::care::runtime_store::Store as RuntimeStore;
    let Fixture{root,source,accounts,settings,authority,actor,peer,native_started}=revision_daily_fixture(local).await;
    let(service,admission,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(2);let account_store=AccountStore::new(accounts);let all=account_store.snapshot().unwrap();
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let day=chrono::DateTime::from_timestamp(i64::from(NOW),0).unwrap().with_timezone(&chrono::FixedOffset::east_opt(28800).unwrap()).format("%Y-%m-%d").to_string();
    let mut ledger=json!({"schema":1,"enabled":true,"roles":{}});
    ledger["roles"][&identity]=json!({"daily_day":day,"daily_state":"done","daily_next_at":NOW-1,"daily_retry":["actclaim"],"daily_attempts":1,"daily_attempt_day":day,"daily_blocked":{}});
    let runtime_path=root.path().join("caretaker.protected");fs::write(&runtime_path,crate::credentials::protect(&serde_json::to_vec(&json!({"schema":1,"state":ledger,"pending":null})).unwrap()).unwrap()).unwrap();
    let runtime=RuntimeStore::new(runtime_path.clone()).unwrap();let before=runtime.snapshot().unwrap();let saved=settings.snapshot().unwrap();let original=admission.daily_complete_original().unwrap();
    let plan=before.ledger.plan_native_complete_v8(&all.accounts,&saved.care,i64::from(NOW),&original).unwrap().unwrap();assert!(plan.daily_native_keys315(&identity).unwrap().contains(&"actclaim".to_owned()));
    let selection=account_store.select_batch(all.revision.as_deref(),&plan.account_ids()).unwrap();
    let admission=if local {
        assert!(admission.pyramid_original().is_err());
        let donation=admission.select(&["donate".into()]).unwrap();
        assert!(matches!(admission.prepare_economic(&donation,&identity),
            Err(reason) if reason=="本机经济操作缺少原角色"));
        let probed=admission.prepare_caretaker_probe_source(&selection,&saved.care,CancellationToken::new()).unwrap();
        probed.prepare_caretaker_source(&selection,&saved.care,CancellationToken::new()).unwrap()
    }else{admission};
    if local&&!unknown {
        let runtime_before=fs::read(&runtime_path).unwrap();
        let lock=fs::OpenOptions::new().read(true).write(true).open(source.join("unattended.lock")).unwrap();
        fs2::FileExt::try_lock_exclusive(&lock).unwrap();
        assert!(runtime.reserve_daily190(before.revision.as_deref(),&plan,&admission,&selection,&||Ok(())).is_err());
        assert_eq!(fs::read(&runtime_path).unwrap(),runtime_before);
        assert!(!runtime.snapshot().unwrap().has_pending());
    }
    let(reservation,execution)=runtime.reserve_daily190(before.revision.as_deref(),&plan,&admission,&selection,&||Ok(())).unwrap();
    let guard=selection.guard_for(&all.accounts[0].id).unwrap().unwrap();
    let role=crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};let owner=execution.select(guard,"recruit71","gjx",&role).unwrap();
    let(_,selected)=selection.into_iter().next().unwrap();service.recruit180_connected_selected_fixture(selected).await.unwrap();
    let params=if local {None}else{Some(fs::read(source.join("task_params.json")).unwrap())};
    let protected=fs::read(root.path().join("settings.protected")).unwrap();
    let mut peer=peer.unwrap();let mut world=World::new(7);world.wallet["activity"]=json!(135);let fault=if unknown{Fault::MissingAck}else{Fault::None};
    let caller=async{
        let finalizer=service.run_daily_complete_step_v8(7,admission.clone(),owner.clone(),"$finalizer".into()).await.unwrap();assert!(!finalizer.pending,"{}",finalizer.summary.detail);assert!(owner.complete_step_may_begin_v8("actclaim").unwrap(),"{}; evidence={}",finalizer.summary.detail,serde_json::to_string(&finalizer.summary.evidence).unwrap());
        let run=service.run_daily_complete_step_v8(7,admission.clone(),owner.clone(),"actclaim".into()).await.unwrap();
        let duplicate=service.run_daily_complete_step_v8(7,admission.clone(),owner.clone(),"actclaim".into()).await;assert!(duplicate.is_err());if !unknown{assert!(duplicate.err().unwrap().contains("完整日常步骤"));}service.disconnect().await;run
    };
    let(run,(),trace)=tokio::join!(Box::pin(caller),actor.unwrap().run(),Box::pin(peer_loop(&mut peer,&mut world,fault,native_started)));
    assert!(trace.commands.contains(&10400));let(remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),4);assert_eq!(requests[0],requests[requests.len()-1]);assert_ne!(requests[0],requests[1]);
    if let Some(params)=params{assert_eq!(fs::read(source.join("task_params.json")).unwrap(),params);}
    else{for name in ["task_params.json","unattended_settings.json","unattended.json"]{assert!(!source.join(name).exists());}}
    assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),protected);
    if unknown{assert!(run.pending);assert_eq!(run.summary.kind,Kind::Pending);assert!(owner.complete_step_reported_v8("actclaim").unwrap().is_none());assert!(execution.settle(&reservation).is_err());assert!(runtime.snapshot().unwrap().has_pending());assert_eq!(trace.writes.len(),1);}
    else{assert!(!run.pending,"{}",run.summary.detail);assert_eq!(run.summary.done,1);assert_eq!(trace.writes,vec![json!({})]);let report=owner.complete_step_reported_v8("actclaim").unwrap().unwrap();assert_eq!(report.disposition(),crate::daily_complete::StepDisposition::Confirmed);}
    if local {
        assert_eq!(fs::read(source.join("unattended.lock")).unwrap(),b"");
        let finalizer=trace.commands.iter().position(|&command|command==20300).unwrap();
        let draw=trace.commands.iter().position(|&command|command==30112).unwrap();
        assert!(finalizer<draw);
        let journal=source.join("diamond_spending.sqlite3");
        let rows=records(&journal);
        assert_eq!(rows.len(),1);
        assert_eq!(rows[0]["state"],if unknown{"wire_entered"}else{"complete"});
        assert_eq!(Connection::open(&journal).unwrap().query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap(),0);
        if !unknown {
            let settled=execution.settle(&reservation).unwrap();
            assert!(!settled.has_pending());
            assert_eq!(settled.ledger.value()["roles"][&identity]["daily_retry"],json!([]));
        }
    }

})}
#[tokio::test]
async fn combination_pyramid_actual_v8_service_reports_real_private_native_facts_once(){combination_pyramid_service_case(false,false).await;}
#[tokio::test]
async fn combination_pyramid_actual_v8_service_unknown_preserves_started_and_store_reservation(){combination_pyramid_service_case(true,false).await;}
#[tokio::test]
async fn caretaker_local_workspace_pyramid_prepares_and_settles_first_free_draw(){combination_pyramid_service_case(false,true).await;}
#[tokio::test]
async fn caretaker_local_workspace_pyramid_preserves_reservation_when_ack_is_lost(){combination_pyramid_service_case(true,true).await;}

/// Real native pending producer for late Arena tests, never builds a Record.
#[inline(never)]
pub(super) fn pyramid_pending_for_arena(rid:u32,alias:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=(tempfile::TempDir,PathBuf)>>>{Box::pin(pyramid_pending_for_arena_inner(rid,alias))}
async fn pyramid_pending_for_arena_inner(rid:u32,alias:bool)->(tempfile::TempDir,PathBuf){
    let account=if alias{"pyramid-late-alias"}else{"recruit71"};
    // Capture the original saved alias before AccountGuard/source custody and
    // the real native authority; do not edit accounts underneath that owner.
    let fixture=fixture_account(options(),rid,None,NOW,account).await;let _entry=crate::tasks::recruit_entry180_fixture::PyramidEntry::enter();
    let Fixture{root,source,accounts:_,settings:_,authority,actor,peer,native_started}=fixture;let(service,execution,http)=authority.arena315_into_service().await;
    let mut peer=peer.unwrap();let mut world=World::new(rid);let caller=async{let result=service.run_admitted_tasks(vec!["actclaim".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;result};
    let(batch,(),trace)=tokio::join!(Box::pin(caller),actor.unwrap().run(),Box::pin(peer_loop(&mut peer,&mut world,Fault::MissingAck,native_started)));let batch=batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending,"alias={alias} detail={} commands={:?} writes={:?}",batch.results[0].detail,trace.commands,trace.writes);assert_eq!(trace.writes.len(),1);assert_eq!(http.completed().0,0);
    let rows=records(&source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");assert_eq!(rows[0]["before"]["account"],if alias{"pyramid-late-alias"}else{"recruit71"});(root,source.join("diamond_spending.sqlite3"))
}

#[path="bossrealm_pyramid_combination_tests.rs"]mod bossrealm_combination;

#[path="bossrealm_r2_pyramid_post_lock_tests.rs"]mod bossrealm_r2_post_lock;

#[path="endless2_r2_pyramid_post_lock_tests.rs"]mod endless2_r2_post_lock;
