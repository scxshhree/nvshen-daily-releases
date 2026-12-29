//! Child of the original Festival fixture: actual public-service adapters only.
use super::*;
pub(crate) fn pending_donor(rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=(tempfile::TempDir,PathBuf)>>>{Box::pin(async move{
 let run=public(fixture(params("generic",false),rid,NOW,None).await,World::new("generic",rid,NOW),Fault::MissingAck).await;
 assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);(run.root,run.free)
})}
pub(crate) fn reverse_composite(from:&Path,rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=()>+'_>>{Box::pin(async move{
 let fixture=fixture(params("generic",false),rid,NOW,None).await;fs::copy(from,fixture.source.join("diamond_spending.sqlite3")).unwrap();
 let run=public(fixture,World::new("generic",rid,NOW),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,usize::from(rid==9));assert_eq!(run.trace.writes.len(),usize::from(rid==9));
})}

pub(crate) fn reverse_ordinary(from:&Path,rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=()>+'_>>{Box::pin(async move{
    let Fixture {root,source,authority,actor,peer,native_started,..}=fixture(params("none",false),rid,NOW,None).await;
    fs::copy(from,source.join("diamond_spending.sqlite3")).unwrap();let(service,execution,_http)=authority.arena315_into_service().await;
    let mut peer=peer.unwrap();let mut world=World::new("generic",rid,NOW);
    let caller=async{let batch=service.run_admitted_tasks(vec!["sign".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;batch};
    let(batch,(),trace)=tokio::join!(caller,actor.unwrap().run(),peer_loop(&mut peer,&mut world,Fault::None,native_started));
    assert_eq!(batch.as_ref().unwrap().results[0].done,usize::from(rid==9));assert_eq!(trace.writes.len(),usize::from(rid==9));drop(root);
})}

pub(crate) fn ordinary_pending_donor(rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=(tempfile::TempDir,PathBuf)>>>{Box::pin(async move{
    let Fixture {root,source:_,authority,actor,peer,native_started,..}=fixture(params("none",false),rid,NOW,None).await;
    let(service,execution,_http)=authority.arena315_into_service().await;let free=execution.reward_admission().journal_path.clone();let mut peer=peer.unwrap();let mut world=World::new("generic",rid,NOW);
    let caller=async{let result=service.run_admitted_tasks(vec!["sign".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;result};
    let(batch,(),trace)=tokio::join!(caller,actor.unwrap().run(),peer_loop(&mut peer,&mut world,Fault::MissingAck,native_started));assert_eq!(batch.as_ref().unwrap().results[0].done,0);assert_eq!(trace.writes.iter().map(|(command,_)|*command).collect::<Vec<_>>(),vec![14101]);
    let entries=rows(&free);assert_eq!(entries.len(),1);assert_eq!(entries[0].1,"attempted");let before:Value=serde_json::from_str(&entries[0].2).unwrap();assert!(before.get(crate::receipts::ordinary::ORIGIN_KEY).is_none());(root,free)
})}
pub(crate) async fn blackshop_saved_alias_fixture(options:Value)->Fixture{
    let mut values=params("none",false);values["blackshop"]=options;fixture_as(values,7,NOW,None,"blackshop-alias").await
}
pub(crate) fn ordinary_markerless_receiver(from:&Path,blocked:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=()>+'_>>{Box::pin(async move{
    let Fixture {root,authority,actor,peer,native_started,..}=fixture_as(params("none",false),7,NOW,None,"ordinary-alias").await;
    let target=root.path().join("free-rewards-v1.sqlite3");fs::copy(from,&target).unwrap();let original=rows(&target);
    let(service,execution,_http)=authority.arena315_into_service().await;let mut peer=peer.unwrap();let mut world=World::new("generic",7,NOW);
    let caller=async{let result=service.run_admitted_tasks(vec!["sign".into()],7,7,"ns_300".into(),execution).await;service.disconnect().await;result};
    let(batch,(),trace)=tokio::join!(caller,actor.unwrap().run(),peer_loop(&mut peer,&mut world,Fault::None,native_started));if blocked{assert!(matches!(&batch,Err(reason) if reason=="该任务有未确认的奖励操作，未重复发送"));assert!(trace.writes.is_empty());assert_eq!(rows(&target),original);}else{assert_eq!(batch.as_ref().unwrap().results[0].done,1);assert_eq!(trace.writes.len(),1);let retained=rows(&target);assert_eq!(retained[0],original[0]);}drop(root);
})}

pub(crate) fn reverse_late<'a>(from:&'a Path,baseline:&'a Path,composite:bool,blocked:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=()>+'a>>{Box::pin(async move{
    let input=Connection::open_with_flags(from,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let sql:String=input.query_row("SELECT sql FROM sqlite_master WHERE name='blackshop_attempts_v1'",[],|row|row.get(0)).unwrap();
    let mut statement=input.prepare("SELECT id,identity,role_key,record_json FROM blackshop_attempts_v1 ORDER BY rowid").unwrap();let entries=statement.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert!(!entries.is_empty());drop(statement);drop(input);
    let fixture=fixture_as(params(if composite{"generic"}else{"none"},false),7,NOW,None,"free-alias").await;let target=fixture.source.join("diamond_spending.sqlite3");fs::copy(baseline,&target).unwrap();let free=fixture.root.path().join("free-rewards-v1.sqlite3");
    let reached=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));let point=reached.clone();let(done,wait)=std::sync::mpsc::channel();
    let _observer_reset=crate::receipts::blackshop_r3_sql_observer::Reset;
    let canonical=std::sync::Arc::new(std::sync::Mutex::new(None::<(String,Vec<rusqlite::types::Value>)>));let before_sql=canonical.clone();
    let observed=std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));let after_sql=observed.clone();let economic_target=target.clone();let expected_donor=entries.clone();
    crate::receipts::blackshop_r3_sql_observer::set(if composite{"composite"}else{"ordinary"},Box::new(move|observation|{
        assert_eq!(after_sql.fetch_add(1,std::sync::atomic::Ordering::SeqCst),0);
        let held=canonical.lock().unwrap();let(id,row)=held.as_ref().expect("actual receiver canonical row must be captured before the real SQL wait");
        assert_eq!(&observation.owner_id,id);assert_eq!(&observation.canonical,row);assert_eq!(observation.kind,if composite{"composite"}else{"ordinary"});
        assert!(!observation.identity.is_empty()&&!observation.action.is_empty()&&!observation.cycle.is_empty());assert!(observation.day>0);assert!(serde_json::from_str::<Value>(&observation.before).unwrap().is_object());
        if blocked{assert_eq!(observation.rejection.as_deref(),Some("原黑市交易待核实，未发送同角色其它生产者"));}else{assert!(observation.rejection.is_none());}
        let economic=Connection::open_with_flags(&economic_target,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        for expected in &expected_donor{let actual:(String,String,String,String)=economic.query_row("SELECT id,identity,role_key,record_json FROM blackshop_attempts_v1 WHERE id=?",[&expected.0],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap();assert_eq!(&actual,expected,"the same original foreign donor raw/id must cause the observed result");}
    }));
    let inject=move|path:&Path|{
        let db=Connection::open(path).unwrap();assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM free_reward_receipts WHERE state='attempted'",[],|row|row.get(0)).unwrap(),1);
        let id:String=db.query_row("SELECT id FROM free_reward_receipts WHERE state='attempted'",[],|r|r.get(0)).unwrap();let row=crate::receipts::blackshop_r3_sql_observer::row(&db,&id);assert!(before_sql.lock().unwrap().replace((id,row)).is_none());
        db.execute_batch("BEGIN EXCLUSIVE").unwrap();point.store(true,std::sync::atomic::Ordering::SeqCst);
        std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));let economy=Connection::open(&target).unwrap();let actual:String=economy.query_row("SELECT sql FROM sqlite_master WHERE name='blackshop_attempts_v1'",[],|row|row.get(0)).unwrap();assert_eq!(actual,sql);
            for row in entries{economy.execute("INSERT INTO blackshop_attempts_v1 VALUES (?,?,?,?)",rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}drop(economy);db.execute_batch("COMMIT").unwrap();done.send(()).unwrap();});
    };
    if composite{test_hooks::set("before-sql",Box::new(move|_|inject(&free)));}else{crate::receipts::ordinary::set_test_hook("ordinary-before-sql",Box::new(inject));}
    let Fixture {root,authority,actor,peer,native_started,..}=fixture;let(service,execution,_http)=authority.arena315_into_service().await;let mut peer=peer.unwrap();let mut world=World::new("generic",7,NOW);
    let key=if composite{"festivalclaim"}else{"sign"};let _entry=crate::tasks::recruit_entry180_fixture::FestivalclaimEntry::enter();let _reset=Reset;
    let caller=async{let result=service.run_admitted_tasks(vec![key.into()],7,7,"ns_300".into(),execution).await;service.disconnect().await;result};
    let(batch,(),trace)=tokio::join!(caller,actor.unwrap().run(),peer_loop(&mut peer,&mut world,Fault::None,native_started));wait.recv_timeout(Duration::from_secs(5)).expect("the actual ordinary/composite final SQL target was not reached");assert!(reached.load(std::sync::atomic::Ordering::SeqCst));assert_eq!(observed.load(std::sync::atomic::Ordering::SeqCst),1,"original post-BEGIN canonical/foreign observation was not reached");assert_eq!(batch.as_ref().unwrap().results[0].done,usize::from(!blocked));assert_eq!(trace.writes.len(),usize::from(!blocked));drop(root);
})}
