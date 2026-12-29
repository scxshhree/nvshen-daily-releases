//! Definitions for real Store / AccountGuard / LoginService / Actor / TCP / SQL.
//! The author did not run these tests; root runs a fresh compiled executable.
use super::*;
use crate::free_rewards::{Kind,ResultSummary};
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
enum ShopFault {CrossWindowBag,LateBagTail,RollingShelf,SameCurrencyGross,SameCurrencyRefund,SecondMissingAck,RefreshPush,None,MissingAck,DuplicateAck,Reject,NoState,NoCredit,WrongOrder,WrongDebit,GoldDipRefund,PriceChange,StockChange,ForeignRole,GuildChange,DayChange,ExpiredShelf,SourceAfterAck,LateAck,BoundaryAck,RefreshWrongCount,RefreshUnexpectedDebit,PartialInput,SplitBag}
fn shop_native(command:u16,values:Value)->Value {
 fn fill(fields:&[crate::codec::Field],value:&Value)->Value {let mut object=serde_json::Map::new();for field in fields{let entry=value.get(&field.name);
  object.insert(field.name.clone(),if field.kind=="array"{Value::Array(entry.and_then(Value::as_array).map_or_else(Vec::new,|rows|rows.iter().map(|row|fill(&field.fields,row)).collect()))}else{entry.cloned().unwrap_or_else(||if field.kind=="string"{json!("")}else{json!(0)})});}Value::Object(object)}
 fill(&Codec::bundled().unwrap().schema.recv[&command.to_string()],&values)
}
fn shop_item(id:u32,bid:u32,count:u32)->Value {let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["10500"].iter().find(|field|field.name=="item_list").unwrap().fields;
 let mut row=defaults(fields);row["id"]=json!(id);row["base_id"]=json!(bid);row["quantity"]=json!(count);row["pos"]=json!(id%100);row}
fn shop_offer(bid:u32,order:u32,currency:u32,cost:u32)->Value {let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["13403"].iter().find(|field|field.name=="item_list").unwrap().fields;
 let mut row=defaults(fields);for(key,value)in json!({"item_id":bid,"item_num":2,"order":order,"price":cost+10,"discount":cost,"pay_type":currency,"limit_count":1}).as_object().unwrap(){row[key]=value.clone();}row}
struct ShopWorld {rid:u32,now:u32,assets:Value,bag:Vec<Value>,shelf:Value,writes:u32,reads:u32,refresh_items:Vec<Value>}
impl ShopWorld {
 fn new()->Self {Self {rid:7,now:NOW,assets:shop_native(10302,json!({"lev":80,"coin":10_000_000,"gold":10000,"red_gold":100})),bag:vec![shop_item(801,10004,20)],
  shelf:shop_native(13403,json!({"type":4,"code":1,"num":1,"count":0,"free_count":5,"refresh_time":0,"item_list":[shop_offer(14001,11,1,100)]})),writes:0,reads:0,refresh_items:vec![]}}
 fn role(&self,fault:ShopFault)->Value {shop_native(10301,json!({"rid":if self.writes>0&&fault==ShopFault::ForeignRole{self.rid+1}else{self.rid},"srv_id":"ns_300","name":"Fixture","lev":80,"gid":if self.writes>0&&fault==ShopFault::GuildChange{3}else{0},"gsrv_id":""}))}
 fn balance(&self,bid:u32)->u64 {match bid {1=>self.assets["coin"].as_u64().unwrap(),3=>self.assets["gold"].as_u64().unwrap(),22=>self.assets["hero_exp"].as_u64().unwrap(),_=>self.bag.iter().filter(|row|row["base_id"]==bid).map(|row|row["quantity"].as_u64().unwrap()).sum()}}
 fn change(&mut self,bid:u32,amount:i64){let key=match bid{1=>Some("coin"),3=>Some("gold"),22=>Some("hero_exp"),_=>None};
  if let Some(key)=key{let previous=self.assets[key].as_i64().unwrap();self.assets[key]=json!(previous+amount);}else if let Some(row)=self.bag.iter_mut().find(|row|row["base_id"]==bid){row["quantity"]=json!(row["quantity"].as_i64().unwrap()+amount);}else{assert!(amount>=0);self.bag.push(shop_item(1000+bid,bid,amount as u32));}}
 fn execute(&mut self,command:u16,values:&Value,fault:ShopFault)->Value {
  self.writes+=1;if fault==ShopFault::Reject{return shop_native(command,json!({"code":0,"type":4,"order":values["order"],"num":1}));}
  if command==13407 {
   assert_eq!(values["type"],4);assert_eq!(values["buy_type"],1);assert_eq!(values["num"],1);
   let target=self.shelf["item_list"].as_array().unwrap().iter().find(|row|row["order"]==values["order"]).unwrap().clone();assert_eq!(target["has_buy"],0);
   if fault!=ShopFault::NoState {self.shelf["item_list"].as_array_mut().unwrap().iter_mut().find(|row|row["order"]==values["order"]).unwrap()["has_buy"]=json!(1);}
   let currency=target["pay_type"].as_u64().unwrap()as u32;let amount=target["discount"].as_u64().unwrap()as i64;
   self.change(currency,-amount-i64::from(fault==ShopFault::WrongDebit));if fault!=ShopFault::NoCredit{self.change(target["item_id"].as_u64().unwrap()as u32,target["item_num"].as_i64().unwrap());}
   shop_native(command,json!({"code":1,"type":4,"order":if fault==ShopFault::WrongOrder{999}else{values["order"].as_u64().unwrap()},"num":1}))
  }else{
   assert_eq!(command,13405);assert_eq!(values,&json!({"type":4}));let free=self.shelf["free_count"].as_u64().unwrap();
   if fault!=ShopFault::NoState{if free>0{self.shelf["free_count"]=json!(free-1);}else{self.shelf["count"]=json!(self.shelf["count"].as_u64().unwrap()+1);self.change(3,-20);}
    self.shelf["item_list"]=json!(self.refresh_items);self.shelf["num"]=json!(self.refresh_items.len());
    if fault==ShopFault::RollingShelf {for (index,row)in self.shelf["item_list"].as_array_mut().unwrap().iter_mut().enumerate(){row["order"]=json!(self.writes*10+index as u32+1);row["has_buy"]=json!(0);}}
   }
   if fault==ShopFault::RefreshWrongCount{self.shelf["count"]=json!(self.shelf["count"].as_u64().unwrap()+1);}
   if fault==ShopFault::RefreshUnexpectedDebit{self.change(3,-1);}self.shelf.clone()
  }
 }
}
#[derive(Default)]struct ShopTrace {commands:Vec<u16>,writes:Vec<(u16,Value)>,partial:Vec<u16>}
async fn shop_peer(peer:&mut TcpStream,world:&mut ShopWorld,fault:ShopFault,started:Instant,source:&Path)->ShopTrace {
 let mut trace=ShopTrace::default();let mut sign_used=false;loop{let mut header=[0;4];if tokio::time::timeout(Duration::from_secs(150),peer.read_exact(&mut header)).await.expect("blackshop peer watchdog").is_err(){break;}
  let size=u32::from_be_bytes(header)as usize;assert!((2..16*1024*1024).contains(&size));let mut bytes=vec![0;size];let mut have=0;
  while have<size {match peer.read(&mut bytes[have..]).await{Ok(0)|Err(_)=>{if have>=2{trace.partial.push(u16::from_be_bytes(bytes[..2].try_into().unwrap()));}return trace;},Ok(count)=>have+=count}}
  let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197{continue;}let values=decoded(&Request111 {command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)});trace.commands.push(command);
  let mut reply=match command {
   1199=>frame(1199,json!({"time":world.now+started.elapsed().as_secs()as u32+if world.writes>0&&fault==ShopFault::DayChange{86400}else{0}})),
   10300=>{let mut bytes=frame(10301,world.role(fault));bytes.extend(frame(10302,world.assets.clone()));
    if world.writes>0&&fault==ShopFault::LateBagTail {let mut value=world.bag[0].clone();value["quantity"]=json!(999);value["storage"]=json!(1);bytes.extend(frame(10512,shop_native(10512,json!({"item_list":[value]}))));}bytes},
   10500=>{let mut bytes=frame(10500,json!({"volume":100,"open_times":0,"item_list":if fault==ShopFault::SplitBag{vec![]}else{world.bag.clone()}}));
    if fault==ShopFault::SplitBag{bytes.extend(frame(10504,json!({"item_list":world.bag})));}bytes},
   13403=>{world.reads+=1;if world.writes==0&&world.reads==2{if fault==ShopFault::PriceChange{world.shelf["item_list"][0]["discount"]=json!(99);}if fault==ShopFault::StockChange{world.shelf["item_list"][0]["has_buy"]=json!(1);}}
    if fault==ShopFault::ExpiredShelf{world.shelf["refresh_time"]=json!(NOW);}
    let mut bytes=frame(13403,world.shelf.clone());if world.writes>0&&fault==ShopFault::CrossWindowBag {bytes.extend(frame(10500,json!({"volume":100,"open_times":0,"item_list":[]})));bytes.extend(frame(10504,json!({"item_list":world.bag})));}bytes},
   13405|13407=>{trace.writes.push((command,values.clone()));let value=world.execute(command,&values,fault);
    if fault==ShopFault::MissingAck||fault==ShopFault::SecondMissingAck&&world.writes==2{continue;}if fault==ShopFault::SourceAfterAck{equal_replace(&source.join("task_params.json"));}
    if fault==ShopFault::LateAck{tokio::time::sleep(Duration::from_millis(5500)).await;}if fault==ShopFault::BoundaryAck{tokio::time::sleep(Duration::from_secs(6)).await;}
    let mut bytes=frame(command,value);
    if matches!(fault,ShopFault::SameCurrencyGross|ShopFault::SameCurrencyRefund)&&command==13407{
     let target=world.shelf["item_list"].as_array().unwrap().iter().find(|row|row["order"]==values["order"]).unwrap();let currency=target["pay_type"].as_u64().unwrap();assert_eq!(target["item_id"],currency);let current=world.balance(currency as u32);let before=current+target["discount"].as_u64().unwrap()-target["item_num"].as_u64().unwrap();
     if fault==ShopFault::SameCurrencyGross{bytes.extend(frame(10305,json!({"assets":[{"label":currency,"val":before-target["discount"].as_u64().unwrap()}]})));}
     else{bytes.extend(frame(10305,json!({"assets":[{"label":currency,"val":current}]})));bytes.extend(frame(10305,json!({"assets":[{"label":currency,"val":current-1}]})));}
     bytes.extend(frame(10305,json!({"assets":[{"label":currency,"val":current}]})));
    }
    if fault==ShopFault::RefreshPush{bytes.extend(frame(13420,json!({"type":4,"count":world.shelf["count"],"free_count":world.shelf["free_count"],"refresh_time":world.shelf["refresh_time"]})));}if fault==ShopFault::DuplicateAck{bytes.extend(bytes.clone());}
    if fault==ShopFault::GoldDipRefund{bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":world.assets["gold"].as_u64().unwrap()-1}]})));bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":world.assets["gold"]}]})));}bytes},
   14100=>frame(14100,shop_native(14100,json!({"day":7+u32::from(sign_used),"status":u8::from(sign_used)}))),
   14101=>{assert!(!sign_used);trace.writes.push((command,values.clone()));sign_used=true;frame(14101,shop_native(14101,json!({"code":1,"day":8,"status":1})))},
   _=>panic!("Unowned blackshop command {command}"),
  };if fault==ShopFault::PartialInput&&command==13403{reply.extend([0,0,0]);}if peer.write_all(&reply).await.is_err(){break;}
 }trace
}
async fn shop_fixture(options:Value,budget:u64)->Fixture {shop_fixture_day_limit(options,budget,440).await}
async fn shop_fixture_day_limit(options:Value,budget:u64,day_limit:u64)->Fixture {
 let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"arena":options235(0),"blackshop":options})).unwrap()).unwrap();
 let settings=Store::new(root.path().join("settings.protected"));let saved=settings.import_folder(None,&source).unwrap();let mut care=explicit_care(budget as u32);care["spending"]["day_limit"]=json!(day_limit);care["spending"]["categories"]["merchant"]=json!(budget);settings.save_care(saved.revision.as_deref(),None,care).unwrap();
 let folder=root.path().join("accounts");fs::create_dir(&folder).unwrap();let accounts=folder.join("accounts.protected");let store=AccountStore::new(accounts.clone());let mut row=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);row.binding=Some(Binding {rid:7,server_id:"ns_300".into(),name:"Fixture".into()});store.add(None,row).unwrap();Fixture::bind(root,source,accounts,settings,Purpose::Manual).await
}
struct ShopRun {result:Result<ResultSummary,String>,trace:ShopTrace,root:tempfile::TempDir,source:PathBuf,settings:Store,accounts:PathBuf}
#[inline(never)]fn shop_run(fixture:Fixture,mut world:ShopWorld,fault:ShopFault)->std::pin::Pin<Box<dyn std::future::Future<Output=ShopRun>>>{Box::pin(async move{
 let _reset=crate::transport::blackshop_native::BlackshopHookReset;
 let Fixture {root,source,accounts,settings,authority,actor,peer,native_started}=fixture;let(service,execution,_http)=authority.arena315_into_service().await;let mut peer=peer.unwrap();
 let rid=world.rid;let caller=async{assert!(service.run_tasks(vec!["blackshop".into()],7,rid,"ns_300".into(),execution.reward_admission().clone()).await.is_err());let result=service.run_admitted_tasks(vec!["blackshop".into()],7,rid,"ns_300".into(),execution).await.map(|mut batch|{assert_eq!(batch.results.len(),1);assert_eq!(batch.results[0].task,"blackshop");batch.results.remove(0)});service.disconnect().await;result};
 let(result,(),trace)=tokio::join!(Box::pin(caller),actor.unwrap().run(),Box::pin(shop_peer(&mut peer,&mut world,fault,native_started,&source)));ShopRun {result,trace,root,source,settings,accounts}
})}
fn shop_rows(path:&Path)->Vec<Value>{if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='blackshop_attempts_v1')",[],|row|row.get(0)).unwrap();if !present{return vec![];}
 let mut statement=db.prepare("SELECT record_json FROM blackshop_attempts_v1 ORDER BY rowid").unwrap();let result=statement.query_map([],|row|row.get::<_,String>(0)).unwrap().map(|raw|serde_json::from_str(&raw.unwrap()).unwrap()).collect();result}
fn cart()->Value {json!({"auto_coin":false,"items":"14001:1","auto_refresh":false,"coin_reserve":0})}

const LOCAL_ACCOUNTS: [&str; 2] = ["blackshop-local-primary", "blackshop-local-alias"];

fn shop_workspace(options: Value, merchant: Option<u32>) -> (tempfile::TempDir, Store, AccountStore) {
    let root = tempfile::tempdir().unwrap();
    let settings = Store::new(root.path().join("settings.protected"));
    let saved = settings.create_local_workspace(None).unwrap();
    let mut options=options;
    options["dry_run"]=json!(false);
    let saved = settings.save_task(saved.revision.as_deref(), "blackshop", options).unwrap();
    if let Some(merchant) = merchant {
        let mut care = explicit_care(0);
        care["spending"]["categories"]["merchant"] = json!(merchant);
        let identity = crate::spending::identity(LOCAL_ACCOUNTS[0], "gjx", 7, "ns_300").unwrap();
        settings.save_care(saved.revision.as_deref(), Some(&identity), care).unwrap();
    }
    let accounts = AccountStore::new(root.path().join("accounts.protected"));
    let mut revision = None;
    for name in LOCAL_ACCOUNTS {
        let mut row = NewAccount::temporary(name.into(), "synthetic-password".into(), Channel::Gjx);
        row.binding = Some(Binding { rid: 7, server_id: "ns_300".into(), name: "Fixture".into() });
        revision = accounts.add(revision.as_deref(), row).unwrap().revision;
    }
    (root, settings, accounts)
}

fn shop_workspace_admission(root: &Path, settings: &Store) -> ExecutionAdmission {
    let revision = settings.snapshot().unwrap().revision;
    ExecutionAdmission::load(settings, revision.as_deref(), &root.join("free-rewards-v1.sqlite3")).unwrap()
}

#[inline(never)]
fn shop_workspace_run<'a>(
    root: &'a Path, accounts: &'a AccountStore, execution: ExecutionAdmission,
    account: &'a str, mut world: ShopWorld, fault: ShopFault,
) -> std::pin::Pin<Box<dyn std::future::Future<Output=(Result<crate::tasks::Batch, String>, ShopTrace)> + 'a>> {
    Box::pin(async move {
        let _reset = crate::transport::blackshop_native::BlackshopHookReset;
        let saved = accounts.snapshot().unwrap();
        let id = &saved.accounts.iter().find(|row| row.account == account).unwrap().id;
        let guard = accounts.select_batch(saved.revision.as_deref(), std::slice::from_ref(id))
            .unwrap().guard_for(id).unwrap().unwrap();
        let (session, mut actor, mut peer, scope, _) =
            crate::transport::close_diagnostic_tests::seeded_actor274(world.rid, world.now).await;
        actor.heartbeat_interval = Duration::from_secs(600);
        let native = actor.native_clock.as_ref().unwrap();
        let started = native.sampled_at_for_test();
        let clock = native.observation(session.scope_nonce()).unwrap();
        let rid = world.rid;
        let role = crate::login::gateway::Role { rid, server_id: "ns_300".into(), name: "Fixture".into(), level: 80 };
        let authority = Authority::selected_account274(&root.join("leases"), session, scope, clock,
            Constraints::role_day(), execution, guard, Purpose::Manual, role, account).await;
        let (service, execution, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let source = root.join("legacy");
        let caller = async {
            let result = service.run_prepared_tasks(vec!["blackshop".into()], 7, rid, "ns_300".into(), execution).await;
            service.disconnect().await;
            result
        };
        let (result, (), trace) = tokio::join!(Box::pin(caller), Box::pin(actor.run()),
            Box::pin(shop_peer(&mut peer, &mut world, fault, started, &source)));
        (result, trace)
    })
}

#[tokio::test]
async fn blackshop_local_workspace_cart_confirms_coin_debit_and_delivery_in_original_journal() {
    let (root, settings, accounts) = shop_workspace(cart(), None);
    let saved = [root.path().join("settings.protected"), root.path().join("accounts.protected")];
    let before = saved.each_ref().map(|path| fs::read(path).unwrap());
    let source = root.path().join("legacy");
    crate::transport::blackshop_native::set_owner_test_hook("before-journal-create", Box::new(|owner| {
        let path = owner.admission().source_folder().unwrap().join("unattended.lock");
        let file = fs::OpenOptions::new().read(true).write(true).open(path).unwrap();
        assert!(fs2::FileExt::try_lock_exclusive(&file).is_err());
    }));
    let (result, trace) = shop_workspace_run(root.path(), &accounts, shop_workspace_admission(root.path(), &settings),
        LOCAL_ACCOUNTS[0], ShopWorld::new(), ShopFault::None).await;
    let batch = result.unwrap();
    let summary = &batch.results[0];
    assert_eq!((&summary.kind, summary.done), (&Kind::Completed, 1), "{}", summary.detail);
    assert!(batch.history_error.is_none());
    assert!(batch.remaining.is_empty());
    assert_eq!(trace.writes, [(13407, json!({"order":11,"type":4,"buy_type":1,"num":1}))]);
    let path = source.join("diamond_spending.sqlite3");
    let rows = shop_rows(&path);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["state"], "complete");
    let facts = &rows[0]["known"]["facts"];
    assert_eq!(facts["coinSpent"], 100);
    assert_eq!(facts["diamondSpent"], 0);
    assert_eq!(facts["deliveredBid"], 14001);
    assert_eq!(facts["deliveredQuantity"], 2);
    let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries", [], |row| row.get(0)).unwrap(), 0);
    let role = crate::legacy_giftcode::role_digest(7, "ns_300").unwrap();
    let mirror: Value = serde_json::from_slice(&fs::read(source.join("blackshop_receipts").join(format!("{role}.json"))).unwrap()).unwrap();
    assert_eq!(mirror["state"], "confirmed");
    assert_eq!(mirror["beforeQuantity"], 0);
    assert_eq!(mirror["afterQuantity"], 2);
    assert_eq!(saved.each_ref().map(|path| fs::read(path).unwrap()), before);
    assert!(!source.join("task_params.json").exists());
    assert_eq!(fs::read(source.join("unattended.lock")).unwrap(), b"");
}

#[tokio::test]
async fn blackshop_local_workspace_paid_offer_requires_applicable_merchant_budget() {
    for (merchant, expected) in [(None, 0), (Some(79), 0), (Some(80), 1)] {
        let mut options = cart();
        options["allow_diamonds"] = json!(true);
        let (root, settings, accounts) = shop_workspace(options, merchant);
        let mut world = ShopWorld::new();
        world.shelf["item_list"] = json!([shop_offer(14001, 11, 3, 80)]);
        let (result, trace) = shop_workspace_run(root.path(), &accounts, shop_workspace_admission(root.path(), &settings),
            LOCAL_ACCOUNTS[0], world, ShopFault::None).await;
        let summary = result.unwrap().results.remove(0);
        assert_eq!(summary.done, expected, "{}", summary.detail);
        assert_eq!(trace.writes.len(), expected);
        let path = root.path().join("legacy/diamond_spending.sqlite3");
        if expected == 0 {
            assert!(shop_rows(&path).is_empty());
        } else {
            assert_eq!(summary.kind, Kind::Completed);
            let facts = &shop_rows(&path)[0]["known"]["facts"];
            assert_eq!(facts["diamondSpent"], 80);
            assert_eq!(facts["deliveredQuantity"], 2);
            let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            let row: (String,i64,i64,String) = db.query_row("SELECT category,reserved,spent,state FROM entries", [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))).unwrap();
            assert_eq!(row, ("merchant".into(), 80, 80, "confirmed".into()));
        }
    }
}

#[tokio::test]
async fn blackshop_local_workspace_missing_second_reply_preserves_prefix_across_next_day_alias() {
    let mut options = cart();
    options["items"] = json!("14001:2");
    let (root, settings, accounts) = shop_workspace(options, None);
    let mut world = ShopWorld::new();
    world.shelf["num"] = json!(2);
    world.shelf["item_list"] = json!([shop_offer(14001, 11, 1, 100), shop_offer(14001, 22, 1, 120)]);
    let (result, trace) = shop_workspace_run(root.path(), &accounts, shop_workspace_admission(root.path(), &settings),
        LOCAL_ACCOUNTS[0], world, ShopFault::SecondMissingAck).await;
    let batch = result.unwrap();
    let summary = &batch.results[0];
    assert_eq!((&summary.kind, summary.done), (&Kind::Pending, 1), "{}", summary.detail);
    assert_eq!(trace.writes.iter().map(|(_, values)| values["order"].as_u64().unwrap()).collect::<Vec<_>>(), [11, 22]);
    let source = root.path().join("legacy");
    let path = source.join("diamond_spending.sqlite3");
    let rows = shop_rows(&path);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["state"], "complete");
    assert_eq!(rows[1]["state"], "wire_entered");
    let role = crate::legacy_giftcode::role_digest(7, "ns_300").unwrap();
    let pointer_path = source.join("blackshop_receipts").join(format!("{role}.json"));
    let pointer = fs::read(&pointer_path).unwrap();
    let pending: Value = serde_json::from_slice(&pointer).unwrap();
    assert_eq!(pending["state"], "pending");
    assert_eq!(pending["target"]["order"], 22);
    let bytes = fs::read(&path).unwrap();
    let mut next_day = ShopWorld::new();
    next_day.now += 86400;
    let (retry, trace) = shop_workspace_run(root.path(), &accounts, shop_workspace_admission(root.path(), &settings),
        LOCAL_ACCOUNTS[1], next_day, ShopFault::None).await;
    let summary = retry.unwrap().results.remove(0);
    assert_eq!((summary.kind, summary.done), (Kind::Pending, 0), "{}", summary.detail);
    assert!(!trace.commands.contains(&13403));
    assert!(trace.writes.is_empty());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(fs::read(&pointer_path).unwrap(), pointer);
}

#[tokio::test]
async fn blackshop_local_workspace_refuses_busy_missing_or_replaced_original_lock() {
    for (busy, replace) in [(false, false), (false, true), (true, false)] {
        let (root, settings, accounts) = shop_workspace(cart(), None);
        let admission = shop_workspace_admission(root.path(), &settings);
        let source = root.path().join("legacy");
        let lock = source.join("unattended.lock");
        let old = root.path().join("unattended.original.lock");
        let held = if busy {
            let file = fs::OpenOptions::new().read(true).write(true).open(&lock).unwrap();
            fs2::FileExt::try_lock_exclusive(&file).unwrap();
            Some(file)
        } else {
            fs::rename(&lock, &old).unwrap();
            if replace {fs::write(&lock, b"").unwrap();}
            None
        };
        let (result, trace) = shop_workspace_run(root.path(), &accounts, admission,
            LOCAL_ACCOUNTS[0], ShopWorld::new(), ShopFault::None).await;
        if busy {
            let summary = result.unwrap().results.remove(0);
            assert_eq!((summary.kind, summary.done), (Kind::Failed, 0));
        } else {
            assert!(result.is_err(), "{result:?}");
            assert!(trace.commands.is_empty(), "{:?}", trace.commands);
            assert_eq!(fs::read(old).unwrap(), b"");
        }
        assert!(!trace.commands.contains(&13403));
        assert!(trace.writes.is_empty());
        assert_eq!(lock.exists(), busy || replace);
        assert!(!source.join("diamond_spending.sqlite3").exists());
        assert!(!source.join("blackshop_receipts").exists());
        drop(held);
    }
}

#[tokio::test]async fn blackshop_actual_coin_purchase_confirms_shelf_debit_and_credit_without_diamond_entry(){let run=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),ShopFault::None).await;
 let summary=run.result.unwrap();assert_eq!(summary.kind,Kind::Completed,"{}",summary.detail);assert_eq!(summary.done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(run.trace.writes[0].0,13407);let rows=shop_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["known"]["facts"]["coinSpent"],100);
 let db=Connection::open(run.source.join("diamond_spending.sqlite3")).unwrap();assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap(),0);}
#[tokio::test]async fn blackshop_actual_diamond_cart_obeys_merchant_budget_and_original_discount(){let mut options=cart();options["allow_diamonds"]=json!(true);let mut world=ShopWorld::new();world.shelf["item_list"]=json!([shop_offer(14001,11,3,80)]);
 let run=shop_run(shop_fixture(options,1000).await,world,ShopFault::None).await;assert_eq!(run.result.unwrap().done,1);let db=Connection::open(run.source.join("diamond_spending.sqlite3")).unwrap();let row:(String,i64,i64,String)=db.query_row("SELECT category,reserved,spent,state FROM entries",[],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?))).unwrap();assert_eq!(row,("merchant".into(),80,80,"confirmed".into()));}
#[tokio::test]async fn blackshop_actual_zero_merchant_budget_refuses_paid_wire(){let mut options=cart();options["allow_diamonds"]=json!(true);let mut world=ShopWorld::new();world.shelf["item_list"]=json!([shop_offer(14001,11,3,80)]);let run=shop_run(shop_fixture(options,0).await,world,ShopFault::None).await;assert_eq!(run.result.unwrap().done,0);assert!(run.trace.writes.is_empty());}
#[tokio::test]async fn blackshop_actual_free_refresh_changes_only_free_counter_and_paid_refresh_uses_independent_authorization(){
 for paid in[false,true]{let mut options=cart();options["auto_refresh"]=json!(true);options["max_refresh"]=json!(1);options["allow_paid"]=json!(paid);let mut world=ShopWorld::new();world.shelf["item_list"]=json!([]);world.shelf["num"]=json!(0);world.shelf["free_count"]=json!(if paid{0}else{5});world.refresh_items=vec![shop_offer(14001,22,1,100)];
 let run=shop_run(shop_fixture(options,1000).await,world,ShopFault::None).await;assert_eq!(run.result.unwrap().done,1);assert_eq!(run.trace.writes.iter().map(|(command,_)|*command).collect::<Vec<_>>(),vec![13405,13407]);let rows=shop_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),2);assert!(rows.iter().all(|row|row["state"]=="complete"));assert_eq!(rows[1]["before"]["plan"]["progress"]["refreshes"],1);}
}
#[tokio::test]async fn blackshop_actual_preview_reads_shelf_without_mutation_and_no_cart_disables_all_wire(){for preview in[false,true]{let options=if preview{json!({"dry_run":true})}else{json!({"auto_coin":false,"items":""})};let run=shop_run(shop_fixture(options,0).await,ShopWorld::new(),ShopFault::None).await;assert_eq!(run.result.unwrap().done,0);assert!(run.trace.writes.is_empty());assert!(!run.source.join("diamond_spending.sqlite3").exists());if !preview{assert!(run.trace.commands.is_empty());}}}
#[tokio::test]async fn blackshop_actual_material_currency_and_asset_reward_keep_original_item_bid_semantics(){let mut world=ShopWorld::new();world.shelf["item_list"]=json!([shop_offer(22,11,10004,2)]);let options=json!({"auto_coin":false,"items":"22:1","auto_refresh":false});let run=shop_run(shop_fixture(options,0).await,world,ShopFault::None).await;assert_eq!(run.result.unwrap().done,1);assert_eq!(run.trace.writes.len(),1);}
#[tokio::test]async fn blackshop_actual_budget_skips_expensive_offer_buys_affordable_and_does_not_refresh(){let mut options=cart();options["auto_coin"]=json!(true);options["coin_budget"]=json!(150);options["auto_refresh"]=json!(true);let mut world=ShopWorld::new();world.shelf["item_list"]=json!([shop_offer(14002,10,1,200),shop_offer(14001,11,1,100)]);world.shelf["num"]=json!(2);let run=shop_run(shop_fixture(options,0).await,world,ShopFault::None).await;assert_eq!(run.result.unwrap().done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(run.trace.writes[0].1["order"],11);}
#[tokio::test]async fn blackshop_actual_missing_duplicate_rejected_ack_and_missing_credit_keep_pending_without_replay(){for fault in[ShopFault::MissingAck,ShopFault::DuplicateAck,ShopFault::Reject,ShopFault::NoState,ShopFault::NoCredit,ShopFault::WrongOrder,ShopFault::WrongDebit,ShopFault::GoldDipRefund]{let run=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),fault).await;assert_eq!(run.result.unwrap().done,0,"{fault:?}");assert_eq!(run.trace.writes.len(),1);assert_ne!(shop_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");}}
#[tokio::test]async fn blackshop_actual_shelf_price_stock_expiry_and_partial_input_refuse_before_purchase(){for fault in[ShopFault::PriceChange,ShopFault::StockChange,ShopFault::ExpiredShelf,ShopFault::PartialInput]{let run=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),fault).await;assert_eq!(run.result.unwrap().done,0,"{fault:?}");assert!(run.trace.writes.is_empty(),"{fault:?}");}}
#[tokio::test]async fn blackshop_actual_role_guild_day_and_source_change_preserve_unknown_after_one_send(){for fault in[ShopFault::ForeignRole,ShopFault::GuildChange,ShopFault::DayChange,ShopFault::SourceAfterAck]{let run=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),fault).await;assert_eq!(run.result.unwrap().done,0,"{fault:?}");assert_eq!(run.trace.writes.len(),1);assert_ne!(shop_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");}}
#[tokio::test]async fn blackshop_actual_late_ack_positive_keeps_original_six_second_boundary(){let run=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),ShopFault::LateAck).await;assert_eq!(run.result.unwrap().done,1);let run=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),ShopFault::BoundaryAck).await;assert_eq!(run.result.unwrap().done,0);assert_eq!(run.trace.writes.len(),1);}
#[tokio::test]async fn blackshop_actual_free_refresh_does_not_accept_wrong_paid_count_or_unexpected_diamond_debit(){for fault in[ShopFault::RefreshWrongCount,ShopFault::RefreshUnexpectedDebit]{let mut options=cart();options["auto_refresh"]=json!(true);options["max_refresh"]=json!(1);let mut world=ShopWorld::new();world.shelf["item_list"]=json!([]);world.shelf["num"]=json!(0);let run=shop_run(shop_fixture(options,0).await,world,fault).await;assert_eq!(run.result.unwrap().done,0);assert_eq!(run.trace.writes.len(),1);assert_ne!(shop_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");}}
#[tokio::test]async fn blackshop_actual_split_bag_snapshot_uses_same_complete_native_collection(){let run=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),ShopFault::SplitBag).await;assert_eq!(run.result.unwrap().done,1);}
#[path="blackshop_boundary_tests.rs"]mod boundaries;

#[tokio::test]
async fn blackshop_actual_second_cart_item_is_reselected_after_refresh_from_new_slot(){
 let mut options=cart();options["items"]=json!("14001:1,14002:1");options["auto_refresh"]=json!(true);options["max_refresh"]=json!(1);
 let mut world=ShopWorld::new();world.refresh_items=vec![shop_offer(14002,77,1,200)];let run=shop_run(shop_fixture(options,0).await,world,ShopFault::None).await;
 assert_eq!(run.result.unwrap().done,2);assert_eq!(run.trace.writes.iter().filter(|(command,_)|*command==13407).map(|(_,value)|value["order"].clone()).collect::<Vec<_>>(),vec![json!(11),json!(77)]);
 let rows=shop_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),3);assert_eq!(rows[2]["before"]["plan"]["progress"]["coin_spent"],100);assert!(rows.iter().all(|row|row["state"]=="complete"));
}

#[tokio::test]
async fn blackshop_actual_same_currency_item_uses_exact_atomic_net_and_cart_quantity(){
 let mut options=cart();options["items"]=json!("1:1");let mut world=ShopWorld::new();world.shelf["item_list"]=json!([shop_offer(1,11,1,100)]);
 let run=shop_run(shop_fixture(options,0).await,world,ShopFault::None).await;assert_eq!(run.result.unwrap().done,1);assert_eq!(run.trace.writes.len(),1);
}

#[path="blackshop_foreign_tests.rs"]mod foreign;

#[tokio::test]
async fn blackshop_actual_owned_refresh13420_push_matches_independent_current_shelf(){
 let mut options=cart();options["auto_refresh"]=json!(true);options["max_refresh"]=json!(1);let mut world=ShopWorld::new();world.shelf["item_list"]=json!([]);world.shelf["num"]=json!(0);world.refresh_items=vec![shop_offer(14001,22,1,100)];
 let run=shop_run(shop_fixture(options,0).await,world,ShopFault::RefreshPush).await;assert_eq!(run.result.unwrap().done,1);assert_eq!(run.trace.writes.len(),2);
}

#[path="blackshop_r2_native_tests.rs"]mod revision2;

#[path="blackshop_r3_native_tests.rs"]
mod revision3;

#[path="blackshop_helper_current_tests.rs"]
pub(crate) mod current_cross;

#[tokio::test]
async fn blackshop_actual_slow_owned_send_preparation_keeps_original_six_second_ack_window(){
    crate::transport::blackshop_native::set_test_hook("socket-before-lock",Box::new(|_|std::thread::sleep(Duration::from_millis(600))));
    let run=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),ShopFault::LateAck).await;
    let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,1);
    assert_eq!(run.trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),[13407]);
    let rows=shop_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");
}
