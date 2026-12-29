//! Original Store / AccountGuard / public service / actual TCP / SQLite tests.
use super::*;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]enum StarFault{None,MissingAck,WrongState,NoLoot,GoldDip,ForeignRole,Day,Partial,Conflict,Reject,ChangedUnit}
struct StarWorld{rid:u32,now:u32,level:u32,unget:u32,stones:u32,tickets:u32,gold:u32,left:u32,pity:u32,progress:u32,used:bool,unit:bool}
impl StarWorld{fn new()->Self{Self{rid:7,now:NOW,level:0,unget:10,stones:30,tickets:20,gold:10000,left:10,pity:70,progress:0,used:false,unit:false}}
    fn wallet(&self)->Value{native(10302,json!({"lev":80,"gold":self.gold,"red_gold":100,"coin":20000,"energy":100,"energy_max":50000}))}
    fn bag(&self)->Value{let mut rows=vec![];if self.stones>0{rows.push(item(10500,1,206100100,self.stones));}if self.tickets>0{rows.push(item(10500,2,600501,self.tickets));}json!({"volume":1000,"open_times":0,"item_list":rows})}
    fn partner(&self)->Value{let fields=&Codec::bundled().unwrap().schema.recv["11000"].iter().find(|f|f.name=="partners").unwrap().fields;let mut row=defaults(fields);row["partner_id"]=json!(1001);row["bid"]=json!(10101);row["power"]=json!(self.level+100);row["atk"]=json!(self.level+10);row}
    fn changed(&self,id:u32,bid:u32,count:u32)->Vec<u8>{if count==0{frame(10511,json!({"item_list":[{"storage":1,"id":id,"pos":id}]}))}else{let mut row=item(10500,id,bid,count);row["storage"]=json!(1);frame(10512,native(10512,json!({"item_list":[row]})))}}
}
#[derive(Default)]struct StarTrace{writes:Vec<(u16,Value)>,commands:Vec<u16>,partial:Vec<u16>}
async fn star_peer(peer:&mut TcpStream,w:&mut StarWorld,fault:StarFault,started:Instant)->StarTrace{let mut trace=StarTrace::default();loop{let mut header=[0;4];if tokio::time::timeout(Duration::from_secs(40),peer.read_exact(&mut header)).await.expect("star original TCP watchdog").is_err(){break;}let length=u32::from_be_bytes(header)as usize;assert!((2..16*1024*1024).contains(&length));let mut bytes=vec![0;length];let mut count=0;while count<length{match peer.read(&mut bytes[count..]).await{Ok(0)|Err(_)=>break,Ok(n)=>count+=n}}if count<2{break;}let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197{assert_eq!(count,length);continue;}trace.commands.push(command);if count<length{trace.partial.push(command);break;}let values=decoded(&Request111{command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)});
    if matches!(command,30901|30902|29702){trace.writes.push((command,values.clone()));if fault==StarFault::MissingAck{continue;}if fault==StarFault::Reject{let code=if command==29702{"code"}else{"result"};let mut reply=json!({"msg":"rejected"});reply[code]=json!(0);if peer.write_all(&frame(command,reply)).await.is_err(){break;}continue;}w.used=true;let mut reply=vec![];
        if fault==StarFault::GoldDip{reply.extend(frame(10305,json!({"assets":[{"label":3,"val":w.gold-1}]})));reply.extend(frame(10305,json!({"assets":[{"label":3,"val":w.gold}]})));}
        match command{30901=>{let count=w.unget;w.unget=0;if fault!=StarFault::NoLoot{w.stones+=count;}reply.extend(frame(command,json!({"result":1,"msg":"","item_id":206100100,"num":count})));reply.extend(w.changed(1,206100100,w.stones));},30902=>{if fault!=StarFault::WrongState{w.level+=1;}w.stones-=10;reply.extend(frame(command,json!({"result":1,"msg":"","star_god_level":w.level})));reply.extend(w.changed(1,206100100,w.stones));},29702=>{let count=if values["type2"]==2{10}else{1};if values["type1"]==1{w.tickets-=count;}else{w.left-=count;w.gold-=150*count;reply.extend(frame(10305,json!({"assets":[{"label":3,"val":w.gold}]})));}if fault!=StarFault::WrongState{w.progress+=count;w.pity=(w.pity+70-count-1)%70+1;}if fault!=StarFault::NoLoot{w.gold+=10*count;}reply.extend(frame(command,json!({"code":1,"msg":""})));if values["type1"]==1{reply.extend(w.changed(2,600501,w.tickets));}reply.extend(frame(10302,w.wallet()));},_=>unreachable!()}
        if peer.write_all(&reply).await.is_err(){break;}continue;}
    let reply=match command{1199=>frame(command,json!({"time":w.now+started.elapsed().as_secs()as u32+if fault==StarFault::Day&&w.used{86400}else{0}})),10300=>{let mut reply=frame(10301,json!({"rid":if fault==StarFault::ForeignRole&&w.used{99}else{w.rid},"srv_id":"ns_300","name":"Fixture","lev":80}));reply.extend(frame(10302,w.wallet()));reply},10500=>frame(command,w.bag()),10501..=10503=>frame(command,json!({"volume":1000,"open_times":0,"item_list":[]})),11000=>frame(command,json!({"num":1000,"sort_type":0,"buy_num":0,"partners":if w.unit{vec![w.partner()]}else{vec![]}})),11061=>{assert_eq!(values,json!({"r_rid":w.rid,"r_srvid":"ns_300","partner_id":1001}));frame(command,w.partner())},30900=>frame(command,json!({"star_god_level":w.level,"star_zf_level":0,"unget_item_cnt":w.unget})),30904=>frame(command,json!({"partner_list":[]})),16601=>{let mut events=vec![event(993063,1,1,7)];if fault==StarFault::Conflict{events.push(event(993064,1,1,7));}frame(command,json!({"holiday_list":events}))},29701=>frame(command,json!({"end_time":3600-started.elapsed().as_secs()as u32,"left_times":w.left,"left_must_times":w.pity,"progress":w.progress,"progress_rewards":[]})),_=>panic!("unexpected star command {command}")};if peer.write_all(&reply).await.is_err(){break;}
}trace}
struct StarRun{result:Result<crate::free_rewards::ResultSummary,String>,trace:StarTrace,path:PathBuf,source:PathBuf,free:PathBuf,_root:tempfile::TempDir,_seed:Option<tempfile::TempDir>}
async fn star_run(mut world:StarWorld,task:&str,options:Value,fault:StarFault,shared:Option<(PathBuf,PathBuf)>)->StarRun{let seed=if shared.is_none(){Some(tempfile::tempdir().unwrap())}else{None};let alias=if shared.is_some(){"star-same-role-alias"}else{"recruit71"};let(source_path,free)=shared.unwrap_or_else(||{let seed=seed.as_ref().unwrap();(seed.path().join("legacy"),seed.path().join("free-rewards-v1.sqlite3"))});if !source_path.exists(){fs::create_dir(&source_path).unwrap();let mut params=json!({"arena":options235(0)});params[task]=options;fs::write(source_path.join("task_params.json"),serde_json::to_vec(&params).unwrap()).unwrap();fs::write(source_path.join("unattended.lock"),b"").unwrap();}let f=fixture_as(json!({}),world.rid,world.now,Some((source_path,free.clone())),alias).await;let original=fs::read(f.source.join("task_params.json")).unwrap();let Fixture{root,source,accounts:_,settings:_,authority,actor,peer,native_started}=f;let(service,execution,http)=authority.arena315_into_service().await;let mut peer=peer.unwrap();let path=source.join("diamond_spending.sqlite3");let _reset=crate::transport::stargod_draw_native::HookReset;if fault==StarFault::Partial{crate::transport::stargod_draw_native::partial_next(if task=="wish"{29702}else{30901});}if fault==StarFault::ChangedUnit{world.unit=true;}let rid=world.rid;
    let queued=async{let result=service.run_admitted_tasks(vec![task.into()],7,rid,"ns_300".into(),execution).await.map(|mut b|{assert_eq!(b.results.len(),1);b.results.remove(0)});service.disconnect().await;result};let(result,(),trace)=tokio::join!(queued,actor.unwrap().run(),star_peer(&mut peer,&mut world,fault,native_started));assert_eq!(http.completed().0,0);assert_eq!(fs::read(source.join("task_params.json")).unwrap(),original);assert!(!trace.commands.iter().any(|c|[29703,30903,11075,11076,23201].contains(c)));StarRun{result,trace,path,source,free,_root:root,_seed:seed}}
fn star_rows(path:&Path)->Vec<(String,String)>{if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='stargod_draw_attempts_v1')",[],|r|r.get(0)).unwrap();if !exists{return vec![];}let mut q=db.prepare("SELECT id,record_json FROM stargod_draw_attempts_v1 ORDER BY rowid").unwrap();q.query_map([],|r|Ok((r.get(0)?,r.get(1)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()}
fn star_states(rows:&[(String,String)])->Vec<String>{rows.iter().map(|(_,raw)|serde_json::from_str::<Value>(raw).unwrap()["state"].as_str().unwrap().into()).collect()}
fn temple_options()->Value{json!({"claim":true,"upgrade":true,"rounds":2,"dry_run":false,"unknown":{"false":false,"zero":0}})}
fn wish_options(payment:u32)->Value{json!({"times":10,"rounds":1,"use_type":payment,"allow_items":payment==1,"allow_diamonds":payment==2,"max_diamonds":1500,"dry_run":false})}

#[inline(never)]
fn star_local_run<'a>(
    root: &'a Path,
    task: &'static str,
    account: &'a str,
    mut world: StarWorld,
    fault: StarFault,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (crate::free_rewards::ResultSummary, StarTrace)> + 'a>> {
    Box::pin(async move {
        let saved = [root.join("settings.protected"), root.join("accounts.protected")];
        let before = saved.each_ref().map(|path| fs::read(path).unwrap());
        let (authority, actor, mut peer, started) =
            Box::pin(local_play_context(root, account, world.now)).await;
        let (service, execution, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let caller = async {
            let result = service
                .run_prepared_tasks(vec![task.into()], 7, 7, "ns_300".into(), execution)
                .await;
            service.disconnect().await;
            let mut batch = result.unwrap();
            assert_eq!(batch.results.len(), 1);
            batch.results.remove(0)
        };
        let (result, (), trace) = tokio::join!(
            Box::pin(caller),
            Box::pin(actor.run()),
            Box::pin(star_peer(&mut peer, &mut world, fault, started))
        );
        assert_eq!(http.completed().0, 0);
        assert_eq!(saved.each_ref().map(|path| fs::read(path).unwrap()), before);
        assert!(!root.join("legacy/task_params.json").exists());
        assert!(!root.join("legacy/unattended_settings.json").exists());
        (result, trace)
    })
}

#[tokio::test]
async fn stargod_draw_local_workspace_defaults_are_read_only() {
    for task in ["stargodup", "wish"] {
        let root = local_play_workspace(task, json!({}));
        let (row, trace) =
            star_local_run(root.path(), task, LOCAL_PLAY_ACCOUNTS[0], StarWorld::new(), StarFault::None).await;
        assert_eq!(row.kind, Kind::Queried, "{task}: {}", row.detail);
        assert!(trace.writes.is_empty());
        assert!(!root.path().join("legacy/diamond_spending.sqlite3").exists());
    }
}

#[tokio::test]
async fn stargod_draw_local_workspace_temple_claims_and_spends_materials() {
    let root = local_play_workspace("stargodup", json!({"claim":true,"upgrade":true,"rounds":1,"dry_run":false}));
    let (row, trace) =
        star_local_run(root.path(), "stargodup", LOCAL_PLAY_ACCOUNTS[0], StarWorld::new(), StarFault::None).await;
    assert_eq!((row.kind, row.done), (Kind::Completed, 2), "{}", row.detail);
    assert_eq!(trace.writes, [(30901, json!({})), (30902, json!({}))]);
    let path = root.path().join("legacy/diamond_spending.sqlite3");
    assert_eq!(star_states(&star_rows(&path)), ["complete", "complete"]);
}

#[tokio::test]
async fn stargod_draw_local_workspace_wish_uses_tickets_and_honors_paid_budget() {
    for (options, count) in [
        (wish_options(1), 10),
        (json!({"times":10,"use_type":2,"allow_diamonds":true,"max_diamonds":1499,"dry_run":false}), 0),
    ] {
        let root = local_play_workspace("wish", options);
        let (row, trace) =
            star_local_run(root.path(), "wish", LOCAL_PLAY_ACCOUNTS[0], StarWorld::new(), StarFault::None).await;
        let path = root.path().join("legacy/diamond_spending.sqlite3");
        assert_eq!(row.done, count, "{}", row.detail);
        if count == 0 {
            assert_eq!(row.kind, Kind::Skipped);
            assert!(trace.writes.is_empty());
            assert!(star_rows(&path).is_empty());
        } else {
            assert_eq!(row.kind, Kind::Completed);
            assert_eq!(trace.writes, [(29702, json!({"type1":1,"type2":2}))]);
            assert_eq!(star_states(&star_rows(&path)), ["complete"]);
        }
    }
}

#[tokio::test]
async fn stargod_draw_local_workspace_paid_wish_keeps_confirmed_and_unknown_across_alias() {
    let root = local_play_workspace("wish", wish_options(2));
    let path = root.path().join("legacy/diamond_spending.sqlite3");
    let (row, trace) =
        star_local_run(root.path(), "wish", LOCAL_PLAY_ACCOUNTS[0], StarWorld::new(), StarFault::None).await;
    assert_eq!((row.kind, row.done), (Kind::Completed, 10), "{}", row.detail);
    assert_eq!(trace.writes, [(29702, json!({"type1":2,"type2":2}))]);
    assert_eq!(star_states(&star_rows(&path)), ["complete"]);

    let mut next = StarWorld::new();
    next.now = NOW + 86400;
    let (row, trace) =
        star_local_run(root.path(), "wish", LOCAL_PLAY_ACCOUNTS[0], next, StarFault::MissingAck).await;
    assert_eq!(row.kind, Kind::Pending, "{}", row.detail);
    assert_eq!(trace.writes, [(29702, json!({"type1":2,"type2":2}))]);
    let pending = star_rows(&path);
    assert_eq!(star_states(&pending), ["complete", "wire_entered"]);

    let mut later = StarWorld::new();
    later.now = NOW + 172800;
    let (row, trace) =
        star_local_run(root.path(), "wish", LOCAL_PLAY_ACCOUNTS[1], later, StarFault::None).await;
    assert_eq!(row.kind, Kind::Pending, "{}", row.detail);
    assert!(trace.writes.is_empty());
    assert_eq!(star_rows(&path), pending);
    let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut entries = db.prepare("SELECT reserved,spent,state FROM entries ORDER BY rowid").unwrap();
    let costs = entries.query_map([], |row| {
        Ok((row.get::<_, u64>(0)?, row.get::<_, Option<u64>>(1)?, row.get::<_, String>(2)?))
    }).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert_eq!(costs, [(1500, Some(1500), "confirmed".into()), (1500, None, "pending".into())]);
}

#[tokio::test]async fn star_temple_real_public_claim_and_two_material_upgrades(){let run=star_run(StarWorld::new(),"stargodup",temple_options(),StarFault::None,None).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,3);assert_eq!(run.trace.writes.iter().map(|p|p.0).collect::<Vec<_>>(),vec![30901,30902,30902]);assert_eq!(star_states(&star_rows(&run.path)),vec!["complete","complete","complete"]);}
#[tokio::test]async fn star_wish_real_public_items_and_diamonds_keep_exact_budget_and_ledger(){for payment in[1,2]{let run=star_run(StarWorld::new(),"wish",wish_options(payment),StarFault::None,None).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,10);assert_eq!(run.trace.writes,vec![(29702,json!({"type1":payment,"type2":2}))]);assert_eq!(star_states(&star_rows(&run.path)),vec!["complete"]);if payment==2{let db=Connection::open(&run.path).unwrap();let row:(String,i64)=db.query_row("SELECT state,spent FROM entries WHERE category='other'",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();assert_eq!(row,("confirmed".into(),1500));}}}
#[tokio::test]async fn star_preview_zero_off_insufficient_and_conflicting_pool_send_no_write(){for(task,options,fault)in[("stargodup",json!({"dry_run":true}),StarFault::None),("stargodup",json!({"rounds":0,"dry_run":false}),StarFault::None),("wish",json!({"dry_run":false,"times":10,"allow_items":false}),StarFault::None),("wish",wish_options(1),StarFault::Conflict),("wish",json!({"dry_run":false,"times":10,"use_type":2,"allow_diamonds":true,"max_diamonds":1499}),StarFault::None)]{let run=star_run(StarWorld::new(),task,options,fault,None).await;assert!(run.trace.writes.is_empty());assert!(star_rows(&run.path).is_empty());}}
#[tokio::test]async fn star_unknown_same_role_alias_next_day_blocks_and_other_role_runs(){let run=star_run(StarWorld::new(),"stargodup",temple_options(),StarFault::MissingAck,None).await;let raw=star_rows(&run.path);assert_eq!(run.trace.writes.len(),1);assert_eq!(star_states(&raw),vec!["wire_entered"]);for now in[NOW,NOW+86400]{let mut world=StarWorld::new();world.now=now;let again=star_run(world,"stargodup",temple_options(),StarFault::None,Some((run.source.clone(),run.free.clone()))).await;assert!(again.trace.writes.is_empty());assert_eq!(star_rows(&run.path),raw);}let mut world=StarWorld::new();world.rid=9;let again=star_run(world,"stargodup",temple_options(),StarFault::None,Some((run.source.clone(),run.free.clone()))).await;assert_eq!(again.result.unwrap().kind,Kind::Completed);assert_eq!(star_rows(&run.path)[0],raw[0]);}
#[tokio::test]async fn star_ack_without_progress_loot_and_transient_extra_debit_stays_pending(){for fault in[StarFault::WrongState,StarFault::NoLoot,StarFault::GoldDip,StarFault::ForeignRole,StarFault::Day]{let run=star_run(StarWorld::new(),"wish",wish_options(1),fault,None).await;assert_eq!(run.trace.writes.len(),1,"{fault:?}");assert!(star_states(&star_rows(&run.path)).iter().all(|s|s!="complete"&&s!="not_sent"),"{fault:?}");let raw=star_rows(&run.path);let again=star_run(StarWorld::new(),"wish",wish_options(1),StarFault::None,Some((run.source.clone(),run.free.clone()))).await;assert!(again.trace.writes.is_empty());assert_eq!(star_rows(&run.path),raw);}}
#[tokio::test]async fn star_partial_native_socket_preserves_pending_and_never_replays(){let run=star_run(StarWorld::new(),"wish",wish_options(2),StarFault::Partial,None).await;assert_eq!(run.trace.partial,vec![29702]);let raw=star_rows(&run.path);assert_eq!(star_states(&raw),vec!["wire_entered"]);let again=star_run(StarWorld::new(),"wish",wish_options(2),StarFault::None,Some((run.source.clone(),run.free.clone()))).await;assert!(again.trace.writes.is_empty());assert_eq!(star_rows(&run.path),raw);}
#[tokio::test]async fn star_temple_changed_unit_gets_independent_full_and_detail_confirmation(){let run=star_run(StarWorld::new(),"stargodup",temple_options(),StarFault::ChangedUnit,None).await;assert_eq!(run.result.as_ref().unwrap().kind,Kind::Completed,"{}",run.result.as_ref().unwrap().detail);assert_eq!(run.trace.commands.iter().filter(|c|**c==11061).count(),2);}
#[tokio::test]async fn star_explicit_rejection_requires_independent_unchanged_and_keeps_ledger(){let run=star_run(StarWorld::new(),"wish",wish_options(2),StarFault::Reject,None).await;assert_eq!(run.trace.writes.len(),1);assert_eq!(star_states(&star_rows(&run.path)),vec!["rejected"]);let db=Connection::open(&run.path).unwrap();let(state,spent):(String,Option<i64>)=db.query_row("SELECT state,spent FROM entries WHERE category='other'",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();assert_eq!(state,"cancelled");assert_eq!(spent,None);}
