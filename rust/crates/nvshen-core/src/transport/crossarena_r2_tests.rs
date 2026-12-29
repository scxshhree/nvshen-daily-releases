//! R2 real accepted battle clocks and exact original identity-only history.
use super::*;
use crate::economic::{Domain,Error as EconomicError,Journal as EconomicJournal};
use std::cell::RefCell;

pub(super) struct BattleInjection{
    bytes:Vec<u8>,controls:usize,writes:usize,command_index:usize,record:Vec<(String,String)>,
    time:u32,season_end:u32,valid:bool,
}
fn battle_fault(fault:CrossFault)->bool{matches!(fault,CrossFault::BattleDay|CrossFault::BattleExpiry|CrossFault::BattleValid|CrossFault::PrefixBattleDay|CrossFault::PrefixBattleExpiry)}
pub(super) fn ready_reply(world:&mut CrossWorld,fault:CrossFault,started:Instant,source:&Path,trace:&mut CrossTrace,command:u16)->Option<Vec<u8>>{
    if !battle_fault(fault)||world.teams!=0||world.ready!=1||!trace.r2.is_empty(){return None;}
    let prefix=matches!(fault,CrossFault::PrefixBattleDay|CrossFault::PrefixBattleExpiry);
    if prefix&&world.had!=1{return None;}
    let end=world.now.checked_add(world.season_seconds).unwrap();
    let time=match fault{
        CrossFault::BattleDay|CrossFault::PrefixBattleDay=>world.now.checked_add(86400).unwrap(),
        CrossFault::BattleExpiry|CrossFault::PrefixBattleExpiry=>end,
        CrossFault::BattleValid=>world.now.checked_add(u32::try_from(started.elapsed().as_secs()).unwrap()).unwrap()+2,
        _=>unreachable!(),
    };
    let valid=fault==CrossFault::BattleValid;
    if valid{world.clock_offset=2;}
    assert!(if valid{time<end}else{time>=end||crate::spending::server_day(i64::from(time)).unwrap()!=crate::spending::server_day(i64::from(world.now)).unwrap()});
    if matches!(fault,CrossFault::BattleExpiry|CrossFault::PrefixBattleExpiry){assert_eq!(crate::spending::server_day(i64::from(time)).unwrap(),crate::spending::server_day(i64::from(world.now)).unwrap());}
    let record=cross_rows(&source.join("diamond_spending.sqlite3"));
    assert_eq!(states(&record).last().map(String::as_str),Some("ack"));
    assert_eq!(record.len(),if prefix{3}else{1});
    if prefix{assert_eq!(&states(&record)[..2],&["complete","complete"]);}
    let mut bytes=frame(command,json!({"code":1,"msg":"ready"}));
    bytes.extend(frame(1199,json!({"time":time})));
    bytes.extend(frame(20002,json!({"combat_type":28,"action_count":world.round})));
    trace.r2.push(BattleInjection{bytes:bytes.clone(),controls:trace.controls.len(),writes:trace.writes.len(),command_index:trace.commands.len(),record,time,season_end:end,valid});
    Some(bytes)
}
fn actual_clock_reached(run:&CrossRun,injection:&BattleInjection){
    let clocks=run.battle_clocks.iter().filter(|(_,command,value)|*command==1199&&value["time"]==injection.time).collect::<Vec<_>>();
    assert_eq!(clocks.len(),1,"the real Actor must observe the injected complete battle1199");
    let clock=clocks[0];let ready=run.battle_clocks.iter().find(|(sequence,command,value)|*sequence+1==clock.0&&matches!(*command,20001|20028)&&value["code"]==1);
    assert!(ready.is_some(),"injected clock must follow the matching ready ACK in the real Actor");
    let mut used=0;let size=u32::from_be_bytes(injection.bytes[..4].try_into().unwrap())as usize;assert_eq!(u16::from_be_bytes(injection.bytes[4..6].try_into().unwrap()),20001);
    let data=crate::codec::decode_fields(&Codec::bundled().unwrap().schema.recv["20001"],&injection.bytes[6..4+size],&mut used,0).unwrap();assert_eq!(data["code"],1);assert_eq!(used,size-2);
    let codec=Codec::bundled().unwrap();let mut offset=0;let mut frames=vec![];
    while offset<injection.bytes.len(){let length=u32::from_be_bytes(injection.bytes[offset..offset+4].try_into().unwrap())as usize;
        let command=u16::from_be_bytes(injection.bytes[offset+4..offset+6].try_into().unwrap());let mut used=0;
        let value=crate::codec::decode_fields(&codec.schema.recv[&command.to_string()],&injection.bytes[offset+6..offset+4+length],&mut used,0).unwrap();assert_eq!(used,length-2);
        frames.push((command,value));offset+=length+4;
    }
    assert_eq!(offset,injection.bytes.len());assert_eq!(frames.iter().map(|(command,_)|*command).collect::<Vec<_>>(),vec![20001,1199,20002]);
    assert_eq!(frames[1].1,json!({"time":injection.time}));assert_eq!(frames[2].1,native(20002,json!({"combat_type":28,"action_count":1})));
}
#[tokio::test]
async fn crossarena_r2_battle_actual_next_day_and_same_day_expired_native_clock_stop_before_any_following_control(){
    for fault in[CrossFault::BattleDay,CrossFault::BattleExpiry,CrossFault::PrefixBattleDay,CrossFault::PrefixBattleExpiry]{
        let prefix=matches!(fault,CrossFault::PrefixBattleDay|CrossFault::PrefixBattleExpiry);
        let mut world=CrossWorld::new(if prefix{0}else{4});world.season_seconds=3600;
        if !prefix{world.claimed=vec![1,3];}
        let run=cross_run(world,fault,None,false).await;assert_eq!(run.trace.r2.len(),1);let injection=&run.trace.r2[0];
        assert!(!injection.valid);actual_clock_reached(&run,injection);
        assert_eq!(run.trace.controls.len(),injection.controls,"no control after the actually observed native boundary");
        assert_eq!(run.trace.writes.len(),injection.writes,"no new challenge or chest after the original attempt");
        assert!(run.trace.commands[injection.command_index..].is_empty());
        assert_eq!(cross_rows(&run.path),injection.record,"original ack row and complete prefix remain exact raw");
        assert_eq!(run.result.as_ref().unwrap().kind,Kind::Pending);assert_eq!(run.result.as_ref().unwrap().done,if prefix{2}else{0});
        for now in[NOW,NOW+86400]{let mut reopened=CrossWorld::new(if prefix{1}else{4});reopened.now=now;
            let again=cross_run(reopened,CrossFault::None,Some((run.source.clone(),run.root.path().join("free-rewards-v1.sqlite3"))),false).await;
            assert!(again.trace.writes.is_empty());assert!(again.trace.controls.is_empty());assert_eq!(cross_rows(&run.path),injection.record);
        }
    }
}
#[tokio::test]
async fn crossarena_r2_battle_forward_same_day_native_sample_keeps_real_three_team_completion(){
    let mut world=CrossWorld::new(4);world.claimed=vec![1,3];world.season_seconds=3600;
    let run=cross_run(world,CrossFault::BattleValid,None,false).await;assert_eq!(run.trace.r2.len(),1);let injection=&run.trace.r2[0];
    assert!(injection.valid);assert!(injection.time<injection.season_end);actual_clock_reached(&run,injection);
    assert!(run.trace.controls.len()>injection.controls);assert_eq!(run.result.as_ref().unwrap().kind,Kind::Completed,"{}",run.result.as_ref().unwrap().detail);
    assert_eq!(run.result.as_ref().unwrap().done,2);assert_eq!(states(&cross_rows(&run.path)),vec!["complete","complete"]);
}

pub(crate) fn canonical(path:&Path,table:&str)->Vec<Vec<rusqlite::types::Value>>{
    assert!(matches!(table,"crossarena_attempts_v1"|"guildsecret_attempts_v1"));
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name=?)",[table],|r|r.get(0)).unwrap();if !exists{return vec![];}
    let mut query=db.prepare(&format!("SELECT rowid,id,identity,role_key,record_json FROM {table} ORDER BY rowid")).unwrap();
    let rows=query.query_map([],|row|(0..5).map(|column|row.get(column)).collect::<rusqlite::Result<Vec<_>>>()).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();rows
}
fn identity()->String{crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap()}
fn assert_compat(path:&Path,same:Result<bool,EconomicError>,other:Result<bool,EconomicError>,main:Result<(),EconomicError>,equipment:Result<(),EconomicError>){
    let original=fs::read(path).unwrap();let mine=EconomicJournal::new(path,&identity()).unwrap();
    let different=EconomicJournal::new(path,&crate::spending::identity("unrelated-original","gjx",9,"ns_300").unwrap()).unwrap();
    assert_eq!(mine.crossarena_pending(),same);assert_eq!(different.crossarena_pending(),other);
    assert_eq!(mine.check_admission(Domain::Donation),main);
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(crate::economic::crossarena::legacy_equipment_fixture(&db,&mine),equipment);drop(db);
    assert_eq!(fs::read(path).unwrap(),original);
}
#[tokio::test]
async fn crossarena_r2_identity_only_original_journal_preserves_absent_complete_unknown_other_identity_and_corrupt_semantics(){
    let root=tempfile::tempdir().unwrap();let path=root.path().join("diamond_spending.sqlite3");
    // Real empty economic storage first: an unrelated table alone is not an
    // original economic journal and the old schema validator correctly rejects it.
    crate::spending::Gate::new(&path,"recruit71","gjx",7,"ns_300",crate::spending::Policy::default()).unwrap().summary(i64::from(NOW)).unwrap();
    Connection::open(&path).unwrap().execute_batch("CREATE TABLE untouched(value TEXT)").unwrap();
    assert_compat(&path,Ok(false),Ok(false),Ok(()),Ok(()));
    let mut world=CrossWorld::new(4);world.claimed=vec![1,3];let complete=cross_run(world,CrossFault::None,None,false).await;
    assert_eq!(complete.result.as_ref().unwrap().kind,Kind::Completed);assert_compat(&complete.path,Ok(false),Ok(false),Ok(()),Ok(()));
    let mut world=CrossWorld::new(4);world.claimed=vec![1,3];let unknown=cross_run(world,CrossFault::MissingAck,None,false).await;
    let raw=cross_rows(&unknown.path);assert_eq!(states(&raw),vec!["wire_entered"]);
    assert_compat(&unknown.path,Ok(true),Ok(false),Err(EconomicError::Pending),Err(EconomicError::Pending));assert_eq!(cross_rows(&unknown.path),raw);
    let bad=root.path().join("bad");fs::create_dir(&bad).unwrap();let bad=bad.join("diamond_spending.sqlite3");fs::copy(&unknown.path,&bad).unwrap();
    let db=Connection::open(&bad).unwrap();db.execute("UPDATE crossarena_attempts_v1 SET record_json='{}'",[]).unwrap();drop(db);
    assert_compat(&bad,Err(EconomicError::Storage),Err(EconomicError::Storage),Err(EconomicError::Storage),Err(EconomicError::Storage));
    let schema=root.path().join("schema");fs::create_dir(&schema).unwrap();let schema=schema.join("diamond_spending.sqlite3");
    Connection::open(&schema).unwrap().execute_batch("CREATE TABLE crossarena_attempts_v1(id TEXT)").unwrap();
    assert_compat(&schema,Err(EconomicError::Storage),Err(EconomicError::Storage),Err(EconomicError::Storage),Err(EconomicError::Storage));
}

struct ForeignDonor{path:PathBuf}
thread_local!{static DONOR:RefCell<Option<ForeignDonor>>=const{RefCell::new(None)};}
pub(super) fn prepare_cross_fixture(f:&Fixture){DONOR.with(|slot|{
    if let Some(donor)=slot.borrow().as_ref(){fs::copy(&donor.path,f.source.join("diamond_spending.sqlite3")).unwrap();}
});}
struct DonorReset;impl Drop for DonorReset{fn drop(&mut self){DONOR.with(|slot|slot.borrow_mut().take());}}
#[tokio::test]
async fn crossarena_r2_real_guildsecret_unknown_and_confirmed_prefix_keep_same_role_block_other_role_complete(){
    for prefix in[false,true]{
        let(_root,path)=Box::pin(super::super::super::guildsecret_native_tests::current_helper::unknown_donor(prefix)).await;
        let original=canonical(&path,"guildsecret_attempts_v1");let source_bytes=fs::read(&path).unwrap();
        for now in[NOW,NOW+86400]{for rid in[7,9]{
            let _reset=DonorReset;DONOR.with(|slot|assert!(slot.borrow_mut().replace(ForeignDonor{path:path.clone()}).is_none()));
            let mut world=CrossWorld::new(4);world.rid=rid;world.now=now;world.claimed=vec![1,3];
            let run=cross_run(world,CrossFault::None,None,false).await;
            assert_eq!(run.trace.writes.len(),if rid==7{0}else{2});
            if rid==9{assert_eq!(run.result.as_ref().unwrap().kind,Kind::Completed,"{}",run.result.as_ref().unwrap().detail);assert_eq!(states(&cross_rows(&run.path)),vec!["complete","complete"]);}
            else{assert!(run.trace.controls.is_empty());assert!(cross_rows(&run.path).is_empty());}
            assert_eq!(canonical(&run.path,"guildsecret_attempts_v1"),original);assert_eq!(fs::read(&path).unwrap(),source_bytes);
        }}
    }
}
#[tokio::test]
async fn crossarena_r2_real_crossarena_unknown_and_prefix_block_original_guildsecret_alias_next_day_other_role_runs(){
    for prefix in[false,true]{
        let mut world=CrossWorld::new(if prefix{0}else{4});if !prefix{world.claimed=vec![1,3];}
        let run=cross_run(world,if prefix{CrossFault::SecondMissingAck}else{CrossFault::MissingAck},None,false).await;
        let original=cross_rows(&run.path);assert_eq!(states(&original),if prefix{vec!["complete","complete","wire_entered"]}else{vec!["wire_entered"]});
        for now in[NOW,NOW+86400]{for rid in[7,9]{Box::pin(super::super::super::guildsecret_native_tests::crossarena_receiver::receive(&run.path,rid,now)).await;assert_eq!(cross_rows(&run.path),original);}}
    }
}
async fn free_receiver(donor:&Path,rid:u32,composite:bool){
    let input=Connection::open_with_flags(donor,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let schema:String=input.query_row("SELECT sql FROM sqlite_master WHERE name='crossarena_attempts_v1'",[],|row|row.get(0)).unwrap();
    let original=cross_rows(donor);let original_canonical=canonical(donor,"crossarena_attempts_v1");drop(input);
    let f=super::super::fixture_as(super::super::params(if composite{"generic"}else{"none"},false),rid,NOW,None,"free-crossarena-r2-alias").await;
    let target=f.source.join("diamond_spending.sqlite3");Connection::open(&target).unwrap().execute_batch(&schema).unwrap();
    let flag=Arc::new(AtomicBool::new(false));let reached=flag.clone();let destination=target.clone();let rows=original_canonical.clone();
    let insert=move||{
        assert!(!reached.swap(true,Ordering::SeqCst));let db=Connection::open(&destination).unwrap();
        for row in rows{db.execute("INSERT INTO crossarena_attempts_v1(id,identity,role_key,record_json) VALUES (?,?,?,?)",rusqlite::params_from_iter(row[1..].iter())).unwrap();}
    };
    // Inject only after this sender has attached its exact original economic
    // database, before BEGIN on the same final Connection. The earlier generic
    // composite hook lets its normal pre-SQL fence refuse before this boundary.
    crate::receipts::helper_boundary::set_test_hook("free-helper-attached-before-sql",Box::new(move|_|insert()));
    let _=crate::economic::crossarena::take_attached_checks();
    let world=super::super::World::new("generic",rid,NOW);
    let run=if composite{super::super::public(f,world,super::super::Fault::None).await}
        else{super::super::revision2::ordinary(f,"sign",world,super::super::Fault::None).await};
    assert!(flag.load(Ordering::SeqCst),"original durable free pre-SQL hook must be reached");
    let observed=crate::economic::crossarena::take_attached_checks();assert!(!observed.is_empty(),"same final attached economic Connection must scan original crossarena rows");
    assert!(observed.iter().any(|(_,pending)|*pending==(rid==7)));
    assert_eq!(run.trace.writes.len(),usize::from(rid==9));assert_eq!(run.batch.as_ref().unwrap().results[0].done,usize::from(rid==9));
    assert_eq!(cross_rows(&target),original);assert_eq!(canonical(&target,"crossarena_attempts_v1"),original_canonical);
}
#[tokio::test]
async fn crossarena_r2_late_original_unknown_is_rechecked_in_real_free_attached_socket_for_alias_and_other_role(){
    let mut world=CrossWorld::new(4);world.claimed=vec![1,3];let donor=cross_run(world,CrossFault::MissingAck,None,false).await;
    let original=cross_rows(&donor.path);
    for composite in[false,true]{for rid in[7,9]{Box::pin(free_receiver(&donor.path,rid,composite)).await;assert_eq!(cross_rows(&donor.path),original);}}
}
