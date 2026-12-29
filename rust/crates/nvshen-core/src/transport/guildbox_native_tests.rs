//! Real original Store/Account/Context/Actor/TCP/temporary SQLite definitions.
//! Every identity here is UNCOMPILED/UNRUN until the root fresh gate executes it.
use super::*;
use crate::free_rewards::Kind;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum BoxFault {None,MissingAck,Rejected,RejectedDebit,WrongType,WrongCount,MissingDebit,ExtraDebit,Refund,ItemRefund,ForeignRole,ForeignGuild,
    SourceAfterAck,Partial,DuplicateAck,LateQuota,LateWallet,LateBag,WarTheft,VoyageSubset,VoyageCounter,
    WarMissingAck,WarRejected,WarOwnPush,WarDuplicateAck,WarWrongAck,VoyageMissingAck,VoyageRejected,VoyageDuplicateAck,MalformedBefore}
struct BoxWorld {rid:u32,wallet:Value,items:Vec<Value>,count:u32,bought:u32,buff:u32,buff_end:u32,war:u32,war_end:u32,war_status:u32,orders:Vec<Value>,now:u32}
fn box_item(quantity:u32)->Value {
    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["10500"].iter().find(|f|f.name=="item_list").unwrap().fields;
    let mut value=defaults(fields);value["id"]=json!(801);value["base_id"]=json!(10020);value["quantity"]=json!(quantity);value["pos"]=json!(1);value
}
impl BoxWorld {
    fn new(rid:u32,item:u32)->Self {let mut wallet=ArenaWorld235::new(1).wallet;wallet["gold"]=json!(10000);wallet["red_gold"]=json!(40);wallet["lev"]=json!(80);
        Self {rid,wallet,items:vec![box_item(item)],count:0,bought:0,buff:0,buff_end:0,war:0,war_end:NOW+600,war_status:1,now:NOW,
            orders:vec![json!({"order_id":11,"order_bid":10003,"status":3,"end_time":NOW-1,"assign_ids":[]}),
                json!({"order_id":12,"order_bid":10003,"status":3,"end_time":NOW-1,"assign_ids":[]})]}}
    fn role(&self,fault:BoxFault)->Value {json!({"rid":if fault==BoxFault::ForeignRole{self.rid+1}else{self.rid},"srv_id":"ns_300","name":"Fixture","lev":80,
        "gid":if fault==BoxFault::ForeignGuild{4}else{3},"gsrv_id":"ns_300"})}
    fn quota(&self)->Value {json!({"fid":1001,"max_id":1001,"count":self.count,"buy_count":self.bought,"ref_time":0,"buff_lev":self.buff,"buff_end_time":self.buff_end,
        "info":[{"boss_id":10011,"hp":1000}],"combat_info":[]})}
    fn boxes(&self)->Value {json!({"result":1,"status":self.war_status,"end_time":self.war_end,"guild_war_box":[{"order":1,"rid":self.war,"sid":if self.war==0{""}else{"ns_300"},"name":"",
        "item_id":if self.war==0{0}else{3},"item_num":if self.war==0{0}else{100}}]})}
}
#[derive(Default)]
struct BoxTrace {commands:Vec<u16>,writes:Vec<(u16,Value)>}
fn box_update(item:&Value)->Vec<u8> {let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["10512"].iter().find(|f|f.name=="item_list").unwrap().fields;
    let mut value=defaults(fields);for f in fields {if let Some(v)=item.get(&f.name) {value[&f.name]=v.clone();}}value["storage"]=json!(1);frame(10512,json!({"item_list":[value]}))}
async fn box_peer(peer:&mut TcpStream,world:&mut BoxWorld,fault:BoxFault,started:Instant,source:&Path)->BoxTrace {
    let mut trace=BoxTrace::default();let mut paid=0u32;
    loop {
        let mut header=[0;4];if tokio::time::timeout(Duration::from_secs(95),peer.read_exact(&mut header)).await.expect("original90s watchdog").is_err(){break;}
        let size=u32::from_be_bytes(header)as usize;assert!((2..16*1024*1024).contains(&size));let mut bytes=vec![0;size];if peer.read_exact(&mut bytes).await.is_err(){break;}
        let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197 {continue;}
        let request=Request111 {command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)};let value=decoded(&request);trace.commands.push(command);
        let mut reply=match command {
            1199=>{let mut out=frame(1199,json!({"time":world.now+started.elapsed().as_secs()as u32}));
                if paid>0&&fault==BoxFault::LateQuota {out.extend(frame(21300,world.quota()));}
                out},
            10300=>{let mut out=frame(10301,world.role(if paid>0{fault}else{BoxFault::None}));out.extend(frame(10302,world.wallet.clone()));
                if paid>0&&fault==BoxFault::LateWallet {out.extend(frame(10305,json!({"assets":[{"label":3,"val":9999}]})));}
                if paid>0&&fault==BoxFault::LateBag {out.extend(box_update(&box_item(99)));}out},
            21300=>frame(21300,world.quota()),
            10500=>frame(10500,json!({"volume":100,"open_times":0,"item_list":world.items})),
            24220=>frame(24220,world.boxes()),
            24221=>{trace.writes.push((command,value.clone()));assert_eq!(value,json!({"order":1}));
                if fault==BoxFault::WarRejected {frame(24221,json!({"result":0,"msg":""}))}else{
                    world.war=if fault==BoxFault::WarTheft{world.rid+1}else{world.rid};if fault==BoxFault::WarMissingAck {continue;}
                    let mut out=frame(24221,json!({"result":if fault==BoxFault::WarWrongAck{255}else{1},"msg":""}));
                    if fault==BoxFault::WarDuplicateAck {out.extend(out.clone());}
                    if fault==BoxFault::WarOwnPush {out.extend(frame(24223,world.boxes()["guild_war_box"][0].clone()));}out
                }},
            23800=>frame(23800,json!({"free_times":0,"coin_times":if world.orders.len()<2&&fault==BoxFault::VoyageCounter {1}else{0},"order_list":world.orders})),
            23806=>{trace.writes.push((command,value.clone()));assert_eq!(value,json!({}));let mut claimed=vec![11,12];if fault==BoxFault::VoyageSubset {claimed=vec![11];}
                if fault==BoxFault::VoyageRejected {frame(23806,json!({"flag":0,"msg":"","order_list":[]}))}else{
                    world.orders.retain(|r|!claimed.contains(&(r["order_id"].as_u64().unwrap()as u32)));if fault==BoxFault::VoyageMissingAck {continue;}
                    let mut out=frame(23806,json!({"flag":1,"msg":"","order_list":claimed.into_iter().map(|id|json!({"order_id":id})).collect::<Vec<_>>()}));
                    if fault==BoxFault::VoyageDuplicateAck {out.extend(out.clone());}out
                }},
            21305|21312=>{
                paid+=1;trace.writes.push((command,value.clone()));assert_eq!(value,if command==21305{json!({})}else{json!({"type":0})});
                let rejected=matches!(fault,BoxFault::Rejected|BoxFault::RejectedDebit);
                let cost=if command==21305&&world.items[0]["quantity"].as_u64().unwrap()>0 {0}else if command==21305 {20}else{[20,30,40,60][world.bought as usize]};
                let mut extra=Vec::new();
                if !rejected {
                    if command==21305 {world.buff+=1;world.buff_end=NOW+600;if cost==0 {let old=world.items[0]["quantity"].as_u64().unwrap();world.items[0]["quantity"]=json!(old-1);
                        if fault==BoxFault::ItemRefund {let mut dipped=world.items[0].clone();dipped["quantity"]=json!(old.saturating_sub(2));extra.extend(box_update(&dipped));}extra.extend(box_update(&world.items[0]));
                    }}else{world.count=1;world.bought+=1;}
                    if fault!=BoxFault::MissingDebit&&cost>0 {let debit=cost+u32::from(fault==BoxFault::ExtraDebit);let red=debit.min(world.wallet["red_gold"].as_u64().unwrap()as u32);
                        world.wallet["red_gold"]=json!(world.wallet["red_gold"].as_u64().unwrap()-u64::from(red));world.wallet["gold"]=json!(world.wallet["gold"].as_u64().unwrap()-u64::from(debit-red));
                        if fault==BoxFault::Refund {extra.extend(frame(10305,json!({"assets":[{"label":3,"val":world.wallet["gold"].as_u64().unwrap()-1}]})));
                            extra.extend(frame(10305,json!({"assets":[{"label":3,"val":world.wallet["gold"]}]})));}
                    }
                }else if fault==BoxFault::RejectedDebit {world.wallet["gold"]=json!(9999);}
                if fault==BoxFault::SourceAfterAck {equal_replace(&source.join("task_params.json"));}
                if fault==BoxFault::MissingAck {continue;}
                let mut out=frame(command,if command==21305 {json!({"code":if rejected{0}else{1},"msg":""})}else{
                    json!({"code":if rejected{0}else{1},"type":if fault==BoxFault::WrongType{1}else{0},"count":if rejected{world.count}else if fault==BoxFault::WrongCount{2}else{1},"buy_count":world.bought,"msg":""})});
                if fault==BoxFault::DuplicateAck {out.extend(out.clone());}out.extend(extra);if fault==BoxFault::Partial {out.extend([0,0,0]);}out
            },
            _=>panic!("unowned guildbox command {command}"),
        };
        if fault==BoxFault::MalformedBefore&&trace.writes.is_empty()&&command==24220 {reply.push(0);let size=u32::from_be_bytes(reply[..4].try_into().unwrap())+1;reply[..4].copy_from_slice(&size.to_be_bytes());}
        if peer.write_all(&reply).await.is_err(){break;}
    }trace
}
async fn box_fixture(options:Value,rid:u32,shared:Option<PathBuf>,epoch:u32)->Fixture {
    let root=tempfile::tempdir().unwrap();let source=shared.unwrap_or_else(||root.path().join("legacy"));
    if !source.exists() {fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"guildbox":options})).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();}
    let settings=Store::new(root.path().join("settings.protected"));let saved=settings.import_folder(None,&source).unwrap();
    let mut care=saved.care;care["spending"]["reserve"]=json!(0);care["spending"]["categories"]["other"]=json!(200);care["spending"]["categories"]["guildboss"]=json!(200);
    settings.save_care(saved.revision.as_deref(),None,care).unwrap();
    let directory=root.path().join("accounts");fs::create_dir(&directory).unwrap();let accounts=directory.join("accounts.protected");let account_store=AccountStore::new(accounts.clone());
    let mut new=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);new.binding=Some(Binding {rid,server_id:"ns_300".into(),name:"Fixture".into()});let account=account_store.add(None,new).unwrap();
    let id=&account.accounts[0].id;let guard=account_store.select_batch(account.revision.as_deref(),std::slice::from_ref(id)).unwrap().guard_for(id).unwrap().unwrap();
    let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,epoch).await;actor.heartbeat_interval=Duration::from_secs(600);let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();
    let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();let role=crate::login::gateway::Role {rid,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    Fixture {root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}
struct BoxRun {batch:Result<crate::tasks::Batch,String>,trace:BoxTrace,root:tempfile::TempDir,source:PathBuf,settings:Store}
#[inline(never)]
fn run_box(fixture:Fixture,world:BoxWorld,fault:BoxFault)->std::pin::Pin<Box<dyn std::future::Future<Output=BoxRun>>> {Box::pin(run_box_inner(fixture,world,fault))}
async fn run_box_inner(fixture:Fixture,mut world:BoxWorld,fault:BoxFault)->BoxRun {
    let Fixture {root,source,accounts:_,settings,authority,actor,peer,native_started}=fixture;let(service,execution,_http)=authority.arena315_into_service().await;let mut peer=peer.unwrap();let rid=world.rid;
    let work=async {assert!(service.run_tasks(vec!["guildbox".into()],7,rid,"ns_300".into(),execution.reward_admission().clone()).await.is_err());
        let result=service.run_admitted_tasks(vec!["guildbox".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;result};
    let(batch,(),trace)=tokio::join!(Box::pin(work),actor.unwrap().run(),Box::pin(box_peer(&mut peer,&mut world,fault,native_started,&source)));
    BoxRun {batch,trace,root,source,settings}
}
fn box_rows(path:&Path)->Vec<Value> {if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='guildbox_attempts_v1')",[],|r|r.get(0)).unwrap();if !exists{return vec![];}
    let mut stmt=db.prepare("SELECT record_json FROM guildbox_attempts_v1 ORDER BY rowid").unwrap();stmt.query_map([],|r|r.get::<_,String>(0)).unwrap().map(|s|serde_json::from_str(&s.unwrap()).unwrap()).collect()}
fn box_options(buff:bool,buy:bool)->Value {json!({"claim_war":false,"claim_voyage":false,"add_buff":buff,"buy_count":buy,"dry_run":false})}

#[inline(never)]
fn guildbox_local_run<'a>(
    root: &'a Path,
    account: &'a str,
    mut world: BoxWorld,
    fault: BoxFault,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (crate::free_rewards::ResultSummary, BoxTrace)> + 'a>> {
    Box::pin(async move {
        let source = root.join("legacy");
        let saved = [root.join("settings-v1.protected"), root.join("accounts-v1.json")];
        let before = saved.each_ref().map(|path| fs::read(path).unwrap());
        let (authority, actor, mut peer, started) =
            Box::pin(bind_arena_workspace(root, account, world.now)).await;
        let (service, execution, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let caller = async {
            let result = service
                .run_prepared_tasks(vec!["guildbox".into()], 7, 7, "ns_300".into(), execution)
                .await;
            service.disconnect().await;
            let mut batch = result.unwrap();
            assert_eq!(batch.results.len(), 1);
            batch.results.remove(0)
        };
        let (result, (), trace) = tokio::join!(
            Box::pin(caller),
            Box::pin(actor.run()),
            Box::pin(box_peer(&mut peer, &mut world, fault, started, &source))
        );
        assert_eq!(http.completed().0, 0);
        assert_eq!(saved.each_ref().map(|path| fs::read(path).unwrap()), before);
        assert!(!source.join("task_params.json").exists());
        assert!(!source.join("unattended_settings.json").exists());
        (result, trace)
    })
}

#[tokio::test]
async fn guildbox_local_workspace_confirms_war_box_and_two_voyages_without_spending() {
    let root = create_arena_workspace("guildbox", json!({}));
    let (result, trace) =
        guildbox_local_run(root.path(), LOCAL_ARENA_ACCOUNTS[0], BoxWorld::new(7, 0), BoxFault::None).await;
    assert_eq!((result.kind, result.done), (Kind::Completed, 3), "{}", result.detail);
    assert_eq!(trace.writes, [(24221, json!({"order":1})), (23806, json!({}))]);
    let path = root.path().join("legacy/diamond_spending.sqlite3");
    let rows = box_rows(&path);
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row["state"] == "complete" && row["before"]["plan"]["cost"] == 0));
    assert_eq!(rows[1]["known"]["facts"]["claimedOrders"], json!([11,12]));
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM dispatch_rewards WHERE state='confirmed' AND diamonds IS NULL", [], |row| row.get(0)).unwrap(), 2);
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries", [], |row| row.get(0)).unwrap(), 0);
}

#[tokio::test]
async fn guildbox_local_workspace_lost_voyage_reply_keeps_confirmed_prefix_and_blocks_alias() {
    let root = create_arena_workspace("guildbox", json!({}));
    let path = root.path().join("legacy/diamond_spending.sqlite3");
    let (result, trace) =
        guildbox_local_run(root.path(), LOCAL_ARENA_ACCOUNTS[0], BoxWorld::new(7, 0), BoxFault::VoyageMissingAck).await;
    assert_eq!((result.kind, result.done), (Kind::Pending, 1), "{}", result.detail);
    assert_eq!(trace.writes, [(24221, json!({"order":1})), (23806, json!({}))]);
    let rows = box_rows(&path);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["state"], "complete");
    assert_eq!(rows[1]["state"], "wire_entered");

    let mut next_day = BoxWorld::new(7, 0);
    next_day.now += 86400;
    next_day.war_end += 86400;
    let (result, retry) =
        guildbox_local_run(root.path(), LOCAL_ARENA_ACCOUNTS[1], next_day, BoxFault::None).await;
    assert_eq!(result.kind, Kind::Pending, "{}", result.detail);
    assert!(retry.commands.is_empty());
    assert_eq!(box_rows(&path), rows);
}

#[tokio::test]
async fn guildbox_local_workspace_paid_buy_requires_saved_role_policy_in_addition_to_switch() {
    let root = create_arena_workspace("guildbox", box_options(false, true));
    let path = root.path().join("legacy/diamond_spending.sqlite3");
    let (result, denied) =
        guildbox_local_run(root.path(), LOCAL_ARENA_ACCOUNTS[0], BoxWorld::new(7, 0), BoxFault::None).await;
    assert_eq!(result.kind, Kind::Failed, "{}", result.detail);
    assert!(denied.writes.is_empty());
    assert!(!path.exists());

    let store = Store::new(root.path().join("settings-v1.protected"));
    let saved = store.snapshot().unwrap();
    let identity = crate::spending::identity(LOCAL_ARENA_ACCOUNTS[0], "gjx", 7, "ns_300").unwrap();
    let mut policy = saved.care.clone();
    policy["spending"]["categories"]["guildboss"] = json!(20);
    store.save_care(saved.revision.as_deref(), Some(&identity), policy).unwrap();
    let (result, alias) =
        guildbox_local_run(root.path(), LOCAL_ARENA_ACCOUNTS[1], BoxWorld::new(7, 0), BoxFault::None).await;
    assert_eq!(result.kind, Kind::Failed, "{}", result.detail);
    assert!(alias.writes.is_empty());
    assert!(!path.exists());

    let (result, allowed) =
        guildbox_local_run(root.path(), LOCAL_ARENA_ACCOUNTS[0], BoxWorld::new(7, 0), BoxFault::None).await;
    assert_eq!((result.kind, result.done), (Kind::Completed, 1), "{}", result.detail);
    assert_eq!(allowed.writes, [(21312, json!({"type":0}))]);
    let rows = box_rows(&path);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["state"], "complete");
    assert_eq!(rows[0]["known"]["facts"]["diamondSpent"], 20);
}

#[tokio::test]
async fn guildbox_complete_original_four_phases_confirm_war_buff_buy_and_two_dispatch_rewards_in_order() {
    let options=json!({"claim_war":true,"claim_voyage":true,"add_buff":true,"buy_count":true,"dry_run":false,"future":{"false":false,"zero":0,"empty":[]}});
    let fixture=box_fixture(options.clone(),7,None,NOW).await;let protected=fs::read(fixture.root.path().join("settings.protected")).unwrap();let params=fs::read(fixture.source.join("task_params.json")).unwrap();
    let run=run_box(fixture,BoxWorld::new(7,2),BoxFault::None).await;let batch=run.batch.unwrap();let result=&batch.results[0];assert_eq!(result.kind,Kind::Completed,"{result:#?}");assert_eq!(result.done,5);
    assert_eq!(run.trace.writes.iter().map(|v|v.0).collect::<Vec<_>>(),vec![24221,21305,21312,23806]);
    let rows=box_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),4);assert!(rows.iter().all(|r|r["state"]=="complete"&&r["before"]["options"]==options));
    assert_eq!(rows[0]["before"]["plan"]["phase"],"War");assert_eq!(rows[1]["known"]["facts"]["buffItemsSpent"],1);assert_eq!(rows[2]["known"]["facts"]["diamondSpent"],20);assert_eq!(rows[2]["known"]["facts"]["redGoldSpent"],20);assert_eq!(rows[3]["known"]["facts"]["claimedOrders"],json!([11,12]));
    assert_eq!(fs::read(run.root.path().join("settings.protected")).unwrap(),protected);assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),params);
}
#[tokio::test]
async fn guildbox_preview_and_all_flags_false_still_query_each_original_state_without_mutation_or_diamond_journal() {
    for options in [json!({"dry_run":true,"add_buff":true,"buy_count":true}),box_options(false,false)] {
        let run=run_box(box_fixture(options,7,None,NOW).await,BoxWorld::new(7,2),BoxFault::None).await;
        let batch=run.batch.unwrap();assert!(matches!(batch.results[0].kind,Kind::Ready|Kind::Queried));assert_eq!(batch.results[0].done,0);assert!(run.trace.writes.is_empty());
        for command in [24220,21300,23800] {assert!(run.trace.commands.contains(&command));}assert!(!run.source.join("diamond_spending.sqlite3").exists());
    }
}
#[tokio::test]
async fn guildbox_buff_item_and_combined_diamonds_and_four_buy_tiers_use_independent_native_replay() {
    for (buff,buy,item,bought) in [(true,false,2,0),(true,false,0,0),(false,true,0,0),(false,true,0,1),(false,true,0,2),(false,true,0,3)] {
        let mut world=BoxWorld::new(7,item);world.bought=bought;let run=run_box(box_fixture(box_options(buff,buy),7,None,NOW).await,world,BoxFault::None).await;
        assert_eq!(run.batch.unwrap().results[0].kind,Kind::Completed);assert_eq!(run.trace.writes.len(),1);let rows=box_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");
        let guard=crate::economic::guildboss::replacement_guard(&run.source.join("diamond_spending.sqlite3")).unwrap();guard.current().unwrap();
    }
}
#[tokio::test]
async fn guildbox_ack_without_debit_wrong_type_count_gross_refund_and_late_packets_keep_one_unknown_and_do_not_continue() {
    for fault in [BoxFault::MissingAck,BoxFault::RejectedDebit,BoxFault::WrongType,BoxFault::WrongCount,BoxFault::MissingDebit,BoxFault::ExtraDebit,BoxFault::Refund,
        BoxFault::ForeignRole,BoxFault::ForeignGuild,BoxFault::SourceAfterAck,BoxFault::Partial,BoxFault::DuplicateAck,BoxFault::LateQuota,BoxFault::LateWallet,BoxFault::LateBag] {
        let run=run_box(box_fixture(box_options(false,true),7,None,NOW).await,BoxWorld::new(7,0),fault).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending,"{fault:?}");
        assert_eq!(run.trace.writes.len(),1,"{fault:?}");let rows=box_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");assert_ne!(rows[0]["state"],"not_sent");
    }
}
#[tokio::test]
async fn guildbox_explicit_rejection_with_unchanged_native_state_records_zero_spend_terminal_and_stops() {
    let run=run_box(box_fixture(box_options(false,true),7,None,NOW).await,BoxWorld::new(7,0),BoxFault::Rejected).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Failed);let rows=box_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["known"]["facts"]["diamondSpent"],0);assert_eq!(rows[0]["known"]["facts"]["rejected"],true);
}
#[tokio::test]
async fn guildbox_item_transient_double_debit_return_is_unknown_even_with_final_net_one() {
    let run=run_box(box_fixture(box_options(true,false),7,None,NOW).await,BoxWorld::new(7,3),BoxFault::ItemRefund).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);assert_eq!(box_rows(&run.source.join("diamond_spending.sqlite3")).len(),1);
}
#[tokio::test]
async fn guildbox_confirmed_war_prefix_survives_unknown_purchase_and_voyage_is_not_sent() {
    let mut options=box_options(false,true);options["claim_war"]=json!(true);options["claim_voyage"]=json!(true);
    let run=run_box(box_fixture(options,7,None,NOW).await,BoxWorld::new(7,0),BoxFault::MissingAck).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending);assert_eq!(batch.results[0].done,1);
    assert_eq!(run.trace.writes.iter().map(|w|w.0).collect::<Vec<_>>(),vec![24221,21312]);
}
#[tokio::test]
async fn guildbox_unknown_attempt_survives_restart_alias_newday_and_source_switch_while_other_role_settles() {
    let run=run_box(box_fixture(box_options(false,true),7,None,NOW).await,BoxWorld::new(7,0),BoxFault::MissingAck).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);
    let path=run.source.join("diamond_spending.sqlite3");let original=box_rows(&path);let source=run.source.clone();
    let other_identity=crate::spending::identity("other-alias","other-channel",7,"ns_300").unwrap();assert!(crate::economic::Journal::for_role(&path,&other_identity,7,"ns_300").unwrap().guildbox_pending().unwrap());
    assert!(crate::economic::guildboss::replacement_guard(&path).is_err());
    let target=run.root.path().join("new-source");fs::create_dir(&target).unwrap();fs::write(target.join("task_params.json"),b"{}").unwrap();let snapshot=run.settings.snapshot().unwrap();assert!(run.settings.import_folder(snapshot.revision.as_deref(),&target).is_err());
    let retry=run_box(box_fixture(box_options(false,true),7,Some(source.clone()),NOW+86400).await,BoxWorld::new(7,0),BoxFault::None).await;
    assert_eq!(retry.batch.unwrap().results[0].kind,Kind::Pending);assert!(retry.trace.writes.is_empty());assert_eq!(box_rows(&path),original);
    let other=run_box(box_fixture(box_options(false,true),9,Some(source),NOW).await,BoxWorld::new(9,0),BoxFault::None).await;
    assert_eq!(other.batch.unwrap().results[0].kind,Kind::Completed);let rows=box_rows(&path);assert_eq!(rows.len(),2);assert_eq!(rows[0],original[0]);assert_eq!(rows[1]["state"],"complete");
}
#[tokio::test]
async fn guildbox_same_live_cancel_after_handed_is_proven_not_sent_and_keeps_original_receipt() {
    crate::transport::guildbox_native::set_test_hook("after-handed",Box::new(|cancel|cancel.cancel()));
    let run=run_box(box_fixture(box_options(false,true),7,None,NOW).await,BoxWorld::new(7,0),BoxFault::None).await;
    assert!(run.trace.writes.is_empty());let rows=box_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"not_sent");
}
#[tokio::test]
async fn guildbox_war_theft_and_partial_voyage_preserve_exact_confirmed_prefix_without_retry() {
    for fault in [BoxFault::WarTheft,BoxFault::VoyageSubset,BoxFault::VoyageCounter] {
        let options=json!({"claim_war":true,"claim_voyage":true,"add_buff":false,"buy_count":false,"dry_run":false});
        let run=run_box(box_fixture(options,7,None,NOW).await,BoxWorld::new(7,0),fault).await;let batch=run.batch.unwrap();assert!(matches!(batch.results[0].kind,Kind::Failed|Kind::Pending));
        if fault==BoxFault::WarTheft {assert_eq!(batch.results[0].done,0);assert_eq!(run.trace.writes.len(),1);}else{assert_eq!(batch.results[0].done,if fault==BoxFault::VoyageSubset{2}else{1});assert_eq!(run.trace.writes.iter().filter(|w|w.0==23806).count(),1);}
    }
}
#[tokio::test]
async fn guildbox_original_sql_reservation_and_wire_wait_recheck_source_and_cancel_before_actual_socket_entry() {
    for point in ["before-journal-create","wire-sql"] {for change_source in [false,true] {
        let fixture=box_fixture(box_options(false,true),7,None,NOW).await;let path=fixture.source.join("diamond_spending.sqlite3");drop(Connection::open(&path).unwrap());
        let source=fixture.source.clone();let worker=Arc::new(std::sync::Mutex::new(None));let retained=worker.clone();
        crate::transport::guildbox_native::set_test_hook(point,Box::new(move|cancel|{
            let(ready,receive)=std::sync::mpsc::channel();let job=std::thread::spawn(move||{
                let db=Connection::open(&path).unwrap();db.busy_timeout(Duration::from_secs(5)).unwrap();db.execute_batch("BEGIN IMMEDIATE").unwrap();ready.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(150));if change_source {equal_replace(&source.join("task_params.json"));}else{cancel.cancel();}db.execute_batch("ROLLBACK").unwrap();
            });receive.recv().unwrap();*retained.lock().unwrap()=Some(job);
        }));
        let run=run_box(fixture,BoxWorld::new(7,0),BoxFault::None).await;worker.lock().unwrap().take().unwrap().join().unwrap();assert!(run.trace.writes.is_empty(),"{point}/{change_source}");
        let rows=box_rows(&run.source.join("diamond_spending.sqlite3"));assert!(rows.is_empty()||rows.iter().all(|r|r["state"]=="not_sent"));
    }}
}
#[tokio::test]
async fn guildbox_every_commit_boundary_recovers_same_original_attempt_without_false_zero_replay_or_double_count() {
    for phase in ["reserved","handed","wire_entered","ack","complete"] {
        crate::transport::guildbox_native::set_test_hook("before-journal-create",Box::new(move|cancel|{
            crate::transport::guildbox_native::set_commit_fixture(phase,Box::new(move||cancel.cancel()));
        }));
        let run=run_box(box_fixture(box_options(false,true),7,None,NOW).await,BoxWorld::new(7,0),BoxFault::None).await;let batch=run.batch.unwrap();let rows=box_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1,"{phase}");
        match phase {
            "reserved"|"handed"|"wire_entered"=>{assert!(run.trace.writes.is_empty());assert_eq!(rows[0]["state"],"not_sent");assert_eq!(batch.results[0].done,0);},
            "ack"=>{assert_eq!(run.trace.writes.len(),1);assert_eq!(rows[0]["state"],"ack");assert_eq!(batch.results[0].kind,Kind::Pending);},
            _=>{assert_eq!(run.trace.writes.len(),1);assert_eq!(rows[0]["state"],"complete");assert_eq!(batch.results[0].done,1);assert_eq!(rows[0]["known"]["facts"]["done"],1);},
        }
    }
}
#[tokio::test]
async fn guildbox_complete_commit_source_identity_drift_keeps_native_prefix_once_and_update_replays_terminal_rows() {
    let fixture=box_fixture(box_options(false,true),7,None,NOW).await;let source=fixture.source.clone();
    crate::transport::guildbox_native::set_test_hook("before-journal-create",Box::new(move|_|{
        crate::transport::guildbox_native::set_commit_fixture("complete",Box::new(move||equal_replace(&source.join("task_params.json"))));
    }));
    let run=run_box(fixture,BoxWorld::new(7,0),BoxFault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,1);assert_eq!(run.trace.writes.len(),1);
    let path=run.source.join("diamond_spending.sqlite3");let rows=box_rows(&path);assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["known"]["facts"]["diamondSpent"],20);
    let guard=crate::economic::guildboss::replacement_guard(&path).unwrap();guard.current().unwrap();drop(guard);
    let db=Connection::open(&path).unwrap();let mut changed=rows[0].clone();changed["known"]["facts"]["diamondSpent"]=json!(19);
    db.execute("UPDATE guildbox_attempts_v1 SET record_json=?",[serde_json::to_string(&changed).unwrap()]).unwrap();drop(db);assert!(crate::economic::guildboss::replacement_guard(&path).is_err());
}
#[tokio::test]
async fn guildbox_old_schema_one_paid_receipt_pending_blocks_all_consuming_phases_without_erasing_original_bytes() {
    let fixture=box_fixture(json!({"claim_war":true,"claim_voyage":true,"add_buff":true,"buy_count":true}),7,None,NOW).await;
    let folder=fixture.source.join("guildboss_paid_receipts");fs::create_dir(&folder).unwrap();let path=folder.join(format!("{}.json",crate::legacy_giftcode::role_digest(7,"ns_300").unwrap()));
    let raw=serde_json::to_vec(&json!({"schema":1,"role":[7,"ns_300"],"pending":{"before":"oldday"}})).unwrap();fs::write(&path,&raw).unwrap();
    let run=run_box(fixture,BoxWorld::new(7,3),BoxFault::None).await;assert!(run.trace.writes.is_empty());assert_eq!(fs::read(path).unwrap(),raw);assert!(!run.source.join("diamond_spending.sqlite3").exists());
}
#[tokio::test]
async fn guildbox_old_paid_pending_and_orphan_lock_tmp_block_switch_and_update_without_creating_native_db() {
    for leaf in ["pending","lock","tmp"] {
        let fixture=box_fixture(box_options(true,false),7,None,NOW).await;let root=fixture.source.join("guildboss_paid_receipts");fs::create_dir(&root).unwrap();let name=crate::legacy_giftcode::role_digest(7,"ns_300").unwrap();
        let path=match leaf {"pending"=>root.join(format!("{name}.json")),"lock"=>root.join(format!("{name}.lock")),_=>root.join("tmp-incomplete-publisher")};
        let raw=if leaf=="pending" {serde_json::to_vec(&json!({"schema":1,"role":[7,"ns_300"],"pending":{"old":true}})).unwrap()}else{b"incomplete".to_vec()};fs::write(&path,&raw).unwrap();
        let run=run_box(fixture,BoxWorld::new(7,2),BoxFault::None).await;assert!(run.trace.writes.is_empty());assert_eq!(fs::read(&path).unwrap(),raw);
        let next=run.root.path().join("next");fs::create_dir(&next).unwrap();fs::write(next.join("task_params.json"),b"{}").unwrap();let snapshot=run.settings.snapshot().unwrap();assert!(run.settings.import_folder(snapshot.revision.as_deref(),&next).is_err());
        assert!(run.settings.guildboss_replacement_guard().is_err());assert!(!run.source.join("diamond_spending.sqlite3").exists());assert_eq!(fs::read(path).unwrap(),raw);
    }
}
#[tokio::test]
async fn guildbox_foreign_role_old_paid_pending_keeps_other_role_native_action_independent_on_same_source() {
    let fixture=box_fixture(box_options(true,false),7,None,NOW).await;let root=fixture.source.join("guildboss_paid_receipts");fs::create_dir(&root).unwrap();let path=root.join(format!("{}.json",crate::legacy_giftcode::role_digest(9,"ns_300").unwrap()));
    let raw=serde_json::to_vec(&json!({"schema":1,"role":[9,"ns_300"],"pending":{"old":true}})).unwrap();fs::write(&path,&raw).unwrap();
    let run=run_box(fixture,BoxWorld::new(7,2),BoxFault::None).await;assert_eq!(run.batch.unwrap().results[0].kind,Kind::Completed);assert_eq!(run.trace.writes.len(),1);assert_eq!(fs::read(path).unwrap(),raw);
    assert!(run.settings.guildboss_replacement_guard().is_err());
}
// Historical dispatch statistics live in a real original spending database.
// Use its normal public reader to initialize the original empty entries schema.
fn seed_box_original_spending_schema(path:&Path) {
    let gate=crate::spending::Gate::new(path,"recruit71","gjx",7,"ns_300",crate::spending::Policy::default()).unwrap();
    let summary=gate.summary(i64::from(NOW)).unwrap();
    assert_eq!(summary.spent,0);assert_eq!(summary.pending,0);assert_eq!(summary.income,0);
}
#[tokio::test]
async fn guildbox_voyage_native_claim_keeps_original_expected_statistics_days_amounts_and_zero_income_semantics() {
    let mut options=box_options(false,false);options["claim_voyage"]=json!(true);let fixture=box_fixture(options,7,None,NOW).await;
    fs::write(fixture.source.join("dispatch_cfg.json"),include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"),"/../../data/guildbox-dispatch-statistics.json"))).unwrap();
    seed_box_original_spending_schema(&fixture.source.join("diamond_spending.sqlite3"));
    let path=fixture.source.join("diamond_spending.sqlite3");let db=Connection::open(&path).unwrap();db.execute_batch("CREATE TABLE dispatch_rewards (identity TEXT NOT NULL,order_key TEXT NOT NULL,day INTEGER NOT NULL,diamonds INTEGER,state TEXT NOT NULL,PRIMARY KEY(identity,order_key))").unwrap();
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();let order=crate::free_rewards::dispatch_claim_native::State::parse(json!({"free_times":0,"coin_times":0,"order_list":BoxWorld::new(7,0).orders})).unwrap();
    let key=crate::guildbox_statistics::key(&order.order_list[0]).unwrap();let old_day=(i64::from(NOW)+28800)/86400-1;
    db.execute("INSERT INTO dispatch_rewards VALUES (?,?,?,777,'pending')",rusqlite::params![identity,key,old_day]).unwrap();drop(db);
    let run=run_box(fixture,BoxWorld::new(7,0),BoxFault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,2);assert_eq!(run.trace.writes.len(),1);assert_eq!(run.trace.writes[0].0,23806);
    let db=Connection::open(&path).unwrap();let row:(i64,i64,String)=db.query_row("SELECT day,diamonds,state FROM dispatch_rewards WHERE identity=? AND order_key=?",rusqlite::params![identity,key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();assert_eq!(row,(old_day,777,"confirmed".into()));
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM dispatch_rewards WHERE state='confirmed'",[],|r|r.get(0)).unwrap(),2);assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|r|r.get(0)).unwrap(),0);
    assert!(batch.results[0].evidence[0]["nativeFacts"].as_array().unwrap().iter().any(|r|r["kind"]=="configured-dispatch-rewards"&&r["walletCreditProven"]==false&&r["spendingDebit"]==false));
}
#[tokio::test]
async fn guildbox_voyage_statistics_schema_warning_keeps_native_settlement_without_touching_the_foreign_table() {
    let mut options=box_options(false,false);options["claim_voyage"]=json!(true);let fixture=box_fixture(options,7,None,NOW).await;let path=fixture.source.join("diamond_spending.sqlite3");
    seed_box_original_spending_schema(&fixture.source.join("diamond_spending.sqlite3"));
    let db=Connection::open(&path).unwrap();db.execute_batch("CREATE TABLE dispatch_rewards (marker TEXT);INSERT INTO dispatch_rewards VALUES ('retain-foreign')").unwrap();drop(db);
    let run=run_box(fixture,BoxWorld::new(7,0),BoxFault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,2);assert_eq!(run.trace.writes.len(),1);
    let db=Connection::open(path).unwrap();assert_eq!(db.query_row::<String,_,_>("SELECT marker FROM dispatch_rewards",[],|r|r.get(0)).unwrap(),"retain-foreign");
    assert!(batch.results[0].evidence[0]["nativeFacts"].as_array().unwrap().iter().any(|r|r["kind"]=="dispatch-statistics-warning"));
}
#[tokio::test]
async fn guildbox_each_reward_missing_or_duplicate_ack_and_wrong_acceptance_remains_one_durable_unknown() {
    for (war,fault) in [(true,BoxFault::WarMissingAck),(true,BoxFault::WarDuplicateAck),(true,BoxFault::WarWrongAck),
        (false,BoxFault::VoyageMissingAck),(false,BoxFault::VoyageDuplicateAck)] {
        let mut options=box_options(false,false);options[if war{"claim_war"}else{"claim_voyage"}]=json!(true);
        let run=run_box(box_fixture(options,7,None,NOW).await,BoxWorld::new(7,0),fault).await;let batch=run.batch.unwrap();
        assert_eq!(batch.results[0].kind,Kind::Pending,"{fault:?}");assert_eq!(batch.results[0].done,0);assert_eq!(run.trace.writes.len(),1);
        let rows=box_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert!(!matches!(rows[0]["state"].as_str(),Some("complete"|"not_sent")));
    }
}
#[tokio::test]
async fn guildbox_each_reward_explicit_zero_and_unchanged_complete_state_stops_without_retry_or_spending() {
    for (war,fault) in [(true,BoxFault::WarRejected),(false,BoxFault::VoyageRejected)] {
        let mut options=box_options(false,false);options[if war{"claim_war"}else{"claim_voyage"}]=json!(true);
        let run=run_box(box_fixture(options,7,None,NOW).await,BoxWorld::new(7,0),fault).await;let batch=run.batch.unwrap();
        assert_eq!(batch.results[0].kind,Kind::Failed);assert_eq!(batch.results[0].done,0);assert_eq!(run.trace.writes.len(),1);
        let rows=box_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");
        assert_eq!(rows[0]["known"]["facts"]["rejected"],true);assert_eq!(rows[0]["known"]["facts"]["partial"],false);assert_eq!(rows[0]["known"]["facts"]["diamondSpent"],0);
    }
}
#[tokio::test]
async fn guildbox_war_own_24223_push_then_independent_complete_reread_settles_one_original_box() {
    let mut options=box_options(false,false);options["claim_war"]=json!(true);
    let run=run_box(box_fixture(options,7,None,NOW).await,BoxWorld::new(7,0),BoxFault::WarOwnPush).await;let batch=run.batch.unwrap();
    assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,1);assert_eq!(run.trace.writes.len(),1);
    let rows=box_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows[0]["state"],"complete");
    assert!(rows[0]["known"]["history"].as_array().unwrap().iter().any(|r|r["command"]==24223));
}
#[tokio::test]
async fn guildbox_expired_or_already_owned_war_and_empty_or_unmatured_voyage_do_not_create_a_native_attempt() {
    for case in 0..5 {
        let mut options=box_options(false,false);let mut world=BoxWorld::new(7,0);
        if case<3 {options["claim_war"]=json!(true);if case==0{world.war_end=NOW;}else if case==1{world.war=7;}else{world.war_status=0;}}
        else {options["claim_voyage"]=json!(true);if case==3{world.orders.clear();}else{for row in &mut world.orders{row["status"]=json!(2);row["end_time"]=json!(NOW+600);}}}
        let run=run_box(box_fixture(options,7,None,NOW).await,world,BoxFault::None).await;
        assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(box_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());
    }
}
#[tokio::test]
async fn guildbox_partial_voyage_preserves_done_and_persists_unknown_across_alias_restart_and_newday_without_new_queries() {
    let mut options=box_options(false,false);options["claim_voyage"]=json!(true);
    let run=run_box(box_fixture(options.clone(),7,None,NOW).await,BoxWorld::new(7,0),BoxFault::VoyageSubset).await;let batch=run.batch.unwrap();
    assert_eq!(batch.results[0].kind,Kind::Pending);assert_eq!(batch.results[0].done,1);assert_eq!(run.trace.writes.len(),1);
    let path=run.source.join("diamond_spending.sqlite3");let rows=box_rows(&path);assert_eq!(rows[0]["state"],"partial");assert_eq!(rows[0]["known"]["facts"]["partial"],true);
    let identity=crate::spending::identity("alias-channel","obug",7,"ns_300").unwrap();assert!(crate::economic::Journal::for_role(&path,&identity,7,"ns_300").unwrap().guildbox_pending().unwrap());
    assert!(run.settings.guildboss_replacement_guard().is_err());
    let retry=run_box(box_fixture(options,7,Some(run.source.clone()),NOW+86400).await,BoxWorld::new(7,0),BoxFault::None).await;
    assert_eq!(retry.batch.unwrap().results[0].kind,Kind::Pending);assert!(retry.trace.commands.is_empty());assert!(retry.trace.writes.is_empty());assert_eq!(box_rows(&path),rows);
}
#[tokio::test]
async fn guildbox_record_state_is_bound_to_replayed_partial_and_rejects_changed_terminal_markers_or_partial_types() {
    for case in ["partial-as-complete","complete-as-partial","partial-as-zero","partial-missing"] {
        let mut options=box_options(false,false);options["claim_voyage"]=json!(true);let partial=case!="complete-as-partial";
        let run=run_box(box_fixture(options,7,None,NOW).await,BoxWorld::new(7,0),if partial{BoxFault::VoyageSubset}else{BoxFault::None}).await;
        let path=run.source.join("diamond_spending.sqlite3");let db=Connection::open(&path).unwrap();let raw:String=db.query_row("SELECT record_json FROM guildbox_attempts_v1",[],|r|r.get(0)).unwrap();
        let changed=match case {
            "partial-as-complete"=>raw.replacen("\"state\":\"partial\"","\"state\":\"complete\"",1),
            "complete-as-partial"=>raw.replacen("\"state\":\"complete\"","\"state\":\"partial\"",1),
            "partial-as-zero"=>raw.replacen("\"partial\":true","\"partial\":0",1),
            _=>raw.replacen("\"partial\":true,","",1),
        };assert_ne!(changed,raw);db.execute("UPDATE guildbox_attempts_v1 SET record_json=?",[&changed]).unwrap();drop(db);
        assert!(crate::economic::guildboss::replacement_guard(&path).is_err(),"{case}");
        let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();assert!(crate::economic::Journal::for_role(&path,&identity,7,"ns_300").unwrap().guildbox_pending().is_err(),"{case}");
        let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();assert_eq!(db.query_row::<String,_,_>("SELECT record_json FROM guildbox_attempts_v1",[],|r|r.get(0)).unwrap(),changed);
    }
}
#[tokio::test]
async fn guildbox_fresh_voyage_creates_original_expected_statistics_with_unknown_or_pinned_amounts_and_no_income() {
    for configured in [false,true] {
        let mut options=box_options(false,false);options["claim_voyage"]=json!(true);let fixture=box_fixture(options,7,None,NOW).await;
        assert!(!fixture.source.join("diamond_spending.sqlite3").exists());
        if configured {fs::write(fixture.source.join("dispatch_cfg.json"),include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"),"/../../data/guildbox-dispatch-statistics.json"))).unwrap();}
        let run=run_box(fixture,BoxWorld::new(7,0),BoxFault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,2);
        let db=Connection::open(run.source.join("diamond_spending.sqlite3")).unwrap();let mut stmt=db.prepare("SELECT day,diamonds,state FROM dispatch_rewards ORDER BY order_key").unwrap();
        let rows=stmt.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,Option<i64>>(1)?,r.get::<_,String>(2)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert_eq!(rows.len(),2);
        for (day,diamonds,state) in rows {assert_eq!(day,crate::spending::server_day(i64::from(NOW)).unwrap());assert_eq!(state,"confirmed");assert_eq!(diamonds,if configured{Some(15)}else{None});}
        assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries WHERE income<>0",[],|r|r.get(0)).unwrap(),0);
        assert!(batch.results[0].evidence[0]["nativeFacts"].as_array().unwrap().iter().any(|r|r["kind"]=="configured-dispatch-rewards"&&r["walletCreditProven"]==false&&r["spendingDebit"]==false));
    }
}
#[tokio::test]
async fn guildbox_malformed_native_frame_before_any_write_stops_without_reservation_or_persisted_attempt() {
    let run=run_box(box_fixture(box_options(false,true),7,None,NOW).await,BoxWorld::new(7,0),BoxFault::MalformedBefore).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Failed);assert!(run.trace.writes.is_empty());assert!(box_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());
}
async fn box_selected_batch(fixture:Fixture,mut world:BoxWorld,fault:BoxFault)->(crate::batch::Snapshot,BoxTrace,(tempfile::TempDir,PathBuf)) {
    let Fixture {root,source,accounts,settings:_,authority,actor,peer,native_started}=fixture;let store=AccountStore::new(accounts);let saved=store.snapshot().unwrap();
    let selection=store.select_batch(saved.revision.as_deref(),&[saved.accounts[0].id.clone()]).unwrap();
    let (service,admission,http)=authority.recruit180_into_service();http.repeat_first_pending_for_fixture(1);let controller=crate::batch::Controller::connected_recruit180_fixture(service);
    let id=controller.start(crate::batch::Request {accounts:selection,mode:crate::batch::Mode::Tasks,concurrency:1,keys:vec!["guildbox".into()],admission}).unwrap();let mut peer=peer.unwrap();
    let monitor=async {tokio::time::timeout(Duration::from_secs(95),async {loop {if !controller.snapshot().await.active {break;}tokio::time::sleep(Duration::from_millis(20)).await;}}).await.unwrap();controller.disconnect_all(&id).await.unwrap();};
    let ((),(),trace)=tokio::join!(Box::pin(monitor),actor.unwrap().run(),Box::pin(box_peer(&mut peer,&mut world,fault,native_started,&source)));let state=controller.snapshot().await;
    assert_eq!(state.rows.len(),1);assert_eq!(state.rows[0].role.rid,world.rid);assert_eq!(state.keys,vec!["guildbox"]);assert_eq!(http.completed().0,0);(state,trace,(root,source))
}
#[tokio::test]
async fn guildbox_selected_batch_uses_same_saved_account_settings_native_actor_and_retains_prefix_pending_without_resource_prefetch() {
    for fault in [BoxFault::None,BoxFault::MissingAck] {
        let mut options=box_options(false,true);options["claim_war"]=json!(true);options["claim_voyage"]=json!(true);
        let(state,trace,(_root,source))=box_selected_batch(box_fixture(options,7,None,NOW).await,BoxWorld::new(7,0),fault).await;let row=&state.rows[0];
        assert_eq!(row.status,if fault==BoxFault::None{crate::batch::Status::Completed}else{crate::batch::Status::Pending});assert_eq!(row.resources_queried,0);assert_eq!(row.results[0].task,"guildbox");
        assert_eq!(row.results[0].done,if fault==BoxFault::None{4}else{1});assert_eq!(trace.writes.len(),if fault==BoxFault::None{3}else{2});assert_eq!(box_rows(&source.join("diamond_spending.sqlite3")).len(),trace.writes.len());
        if fault==BoxFault::None{assert!(row.remaining.is_empty());}else{assert_eq!(row.remaining,vec!["guildbox"]);}
    }
}
fn box_copy_native_table(from:&Path,to:&Path,table:&str) {
    assert!(matches!(table,"guildboss_attempts_v1"|"usegift_attempts_v1"|"story_sweep_attempts_v1"));let original=Connection::open_with_flags(from,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let sql:String=original.query_row("SELECT sql FROM sqlite_master WHERE name=?",[table],|r|r.get(0)).unwrap();let mut stmt=original.prepare(&format!("SELECT id,identity,role_key,record_json FROM {table} ORDER BY rowid")).unwrap();
    let rows=stmt.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    let db=Connection::open(to).unwrap();db.execute_batch(&sql).unwrap();for row in rows{db.execute(&format!("INSERT INTO {table} VALUES (?,?,?,?)"),rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}
}
#[tokio::test]
async fn guildbox_story_boss_gift_rows_use_original_single_connection_guard_and_each_actual_pending_blocks_replacement() {
    for blocker in 0..5 {
        let boss=Box::pin(crate::transport::recruit_native_read::action::guildboss_native_journal_fixture(blocker==1)).await;
        let gift=Box::pin(crate::transport::recruit_native_read::action::usegift_native_journal_fixture(blocker==2)).await;
        let(story_root,story_path)=Box::pin(super::story_sweep_native_tests::native_story_journal_directory(blocker==3)).await;
        let run=run_box(box_fixture(box_options(true,false),7,None,NOW).await,BoxWorld::new(7,2),if blocker==4{BoxFault::MissingAck}else{BoxFault::None}).await;
        assert_eq!(run.batch.unwrap().results[0].done,usize::from(blocker!=4));let path=run.source.join("diamond_spending.sqlite3");
        box_copy_native_table(&boss.path().join("legacy/diamond_spending.sqlite3"),&path,"guildboss_attempts_v1");box_copy_native_table(&gift.path().join("legacy/diamond_spending.sqlite3"),&path,"usegift_attempts_v1");box_copy_native_table(&story_path,&path,"story_sweep_attempts_v1");
        let before=fs::read(&path).unwrap();let guard=run.settings.guildboss_replacement_guard();
        if blocker==0 {let guard=guard.unwrap();guard.recheck().unwrap();let second=Connection::open(&path).unwrap();second.busy_timeout(Duration::ZERO).unwrap();assert!(second.execute_batch("BEGIN IMMEDIATE").is_err());drop(second);guard.recheck().unwrap();drop(guard);}
        else{assert!(guard.is_err(),"blocker{blocker}");}
        assert_eq!(fs::read(&path).unwrap(),before);drop(story_root);
    }
}
async fn box_read_lifecycle(cancel_after_read:bool) {
    let Fixture {root:_root,source,accounts:_,settings:_,authority,actor,peer,native_started}=box_fixture(box_options(false,true),7,None,NOW).await;
    let(service,execution,_http)=authority.arena315_into_service().await;let actor=actor.unwrap();
    let observer=Observer {connected:actor.status.subscribe(),stop:actor.stop.clone(),activity_epoch:actor.activity_epoch.clone(),inventory_epoch:actor.inventory_epoch.clone(),diagnostic:actor.diagnostic.clone()};let mut peer=peer.unwrap();
    let active=async {
        let batch=service.run_admitted_tasks(vec!["guildbox".into()],7,7,"ns_300".into(),execution.clone()).await.unwrap();
        assert_eq!(batch.results[0].done,0);assert_eq!(batch.results[0].kind,Kind::Failed);
        tokio::time::timeout(Duration::from_secs(3),async {while observer.is_connected(){tokio::task::yield_now().await;}}).await.unwrap();assert!(!observer.is_connected());
        assert!(service.run_admitted_tasks(vec!["guildbox".into()],7,7,"ns_300".into(),execution).await.is_err());service.disconnect().await;
    };
    let scripted=async {
        let started=Instant::now();let world=BoxWorld::new(7,0);let mut commands=Vec::new();let mut operation=None;
        loop {
            let mut head=[0;4];if tokio::time::timeout(Duration::from_secs(12),peer.read_exact(&mut head)).await.unwrap().is_err(){break;}
            let size=u32::from_be_bytes(head)as usize;let mut bytes=vec![0;size];if peer.read_exact(&mut bytes).await.is_err(){break;}
            let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197{continue;}commands.push(command);
            let reply=match command {
                10300=>{let mut out=frame(10301,world.role(BoxFault::None));out.extend(frame(10302,world.wallet.clone()));out},
                1199=>frame(1199,json!({"time":world.now+native_started.elapsed().as_secs()as u32})),
                24220=>{
                    if cancel_after_read {service.cancel();}
                    else {tokio::time::sleep(Duration::from_secs(7)).await;}
                    let _=peer.write_all(&frame(24220,world.boxes())).await;let mut one=[0u8;1];
                    assert!(tokio::time::timeout(Duration::from_secs(3),peer.read(&mut one)).await.unwrap().map_or(true,|n|n==0));operation=Some(command);break;
                },
                _=>panic!("unowned pre-mutation read {command}"),
            };if peer.write_all(&reply).await.is_err(){break;}
        }
        assert_eq!(operation,Some(24220));assert_eq!(commands.iter().filter(|c|**c==24220).count(),1);assert!(!commands.iter().any(|c|matches!(*c,24221|21305|21312|23806)));assert!(started.elapsed()<Duration::from_secs(20));
    };
    let((),(),())=tokio::join!(Box::pin(active),actor.run(),Box::pin(scripted));assert!(box_rows(&source.join("diamond_spending.sqlite3")).is_empty());
}
#[tokio::test]
async fn guildbox_pre_mutation_read_timeout_closes_original_socket_and_late_reply_cannot_supply_a_second_invocation() {box_read_lifecycle(false).await;}
#[tokio::test]
async fn guildbox_cancelled_read_closes_original_socket_before_any_mutation_and_preserves_no_attempt() {box_read_lifecycle(true).await;}

// Actual native cost-zero item-buff attempt. Its unknown cannot be detected by
// the generic spending entries scan, so this isolates the guildbox row boundary.
#[inline(never)]
pub(super) fn guildbox_real_pending_for_gift_boundary(rid:u32,alias:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=(tempfile::TempDir,PathBuf)>>>{Box::pin(guildbox_real_pending_for_gift_boundary_inner(rid,alias))}
async fn guildbox_real_pending_for_gift_boundary_inner(rid:u32,alias:bool)->(tempfile::TempDir,PathBuf) {
    let fixture=box_fixture(box_options(true,false),rid,None,NOW).await;
    let Fixture {root,source,accounts,settings:_,authority,actor,peer,native_started}=fixture;
    let(service,execution,http)=authority.arena315_into_service().await;
    if alias {
        let store=AccountStore::new(accounts);let before=store.snapshot().unwrap();
        let mut row=NewAccount::temporary("box-boundary-alias".into(),"synthetic-password".into(),Channel::Gjx);
        row.binding=Some(Binding {rid,server_id:"ns_300".into(),name:"Fixture".into()});
        let saved=store.add(before.revision.as_deref(),row).unwrap();let id=saved.accounts.iter().find(|row|row.account=="box-boundary-alias").unwrap().id.clone();
        let selection=store.select_batch(saved.revision.as_deref(),&[id]).unwrap();let selected=selection.into_iter().next().unwrap().1;
        service.arena315_fixture_account("box-boundary-alias","synthetic-password").await.unwrap();
        service.recruit180_connected_selected_fixture(selected).await.unwrap();
    }
    let mut peer=peer.unwrap();let mut world=BoxWorld::new(rid,1);
    let work=async {let result=service.run_admitted_tasks(vec!["guildbox".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;result};
    let(batch,(),trace)=tokio::join!(Box::pin(work),actor.unwrap().run(),Box::pin(box_peer(&mut peer,&mut world,BoxFault::MissingAck,native_started,&source)));
    let batch=batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending);assert_eq!(batch.results[0].done,0);
    assert_eq!(trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),vec![21305]);assert_eq!(http.completed().0,0);
    let rows=box_rows(&source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"wire_entered");
    assert_eq!(rows[0]["before"]["plan"]["cost"],0);assert_eq!(rows[0]["before"]["role"]["rid"],rid);
    assert_eq!(rows[0]["before"]["account"],if alias{"box-boundary-alias"}else{"recruit71"});
    let db=Connection::open_with_flags(source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap(),0);drop(db);
    (root,source)
}

// Test-only forwarding to the actual original Box native pending producer.
impl Actor{pub(in crate::transport) async fn shared25231_real_box_pending_fixture(rid:u32)->(tempfile::TempDir,PathBuf){guildbox_real_pending_for_gift_boundary(rid,true).await}}

#[path="bossrealm_r2_guildbox_post_lock_tests.rs"]mod bossrealm_r2_post_lock;

#[path="endless2_r2_guildbox_post_lock_tests.rs"]mod endless2_r2_post_lock;
