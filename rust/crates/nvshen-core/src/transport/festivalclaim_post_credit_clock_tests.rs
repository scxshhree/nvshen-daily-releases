//! Phase-aware native coverage; all authority and SQL facts come from the
//! original public fixture, sole Actor, TCP peer and real receipt journal.
use super::*;
use crate::login::service::festivalclaim_scope::StageScope;
use std::{cell::RefCell,rc::Rc};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum ClockFault{None,Missing,Malformed,Duplicate,Zero,Rollback,Stalled,CrossDay,Expiry,Role,Source,Nonce,Epoch,DebitRefund,ExtraIncome}
#[derive(Clone,Debug,PartialEq,Eq)]
struct Receipt{id:String,identity:String,task:String,action:String,cycle:String,day:i64,state:String,before:String,after:Option<String>,created:i64,updated:i64}
fn receipt_rows(path:&Path)->Vec<Receipt>{
    if !path.exists(){return vec![];}
    let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='free_reward_receipts')",[],|r|r.get(0)).unwrap();if !exists{return vec![];}
    let mut query=db.prepare("SELECT id,identity,task,action,cycle,day,state,before_json,after_json,created,updated FROM free_reward_receipts ORDER BY rowid").unwrap();
    let rows=query.query_map([],|r|Ok(Receipt{id:r.get(0)?,identity:r.get(1)?,task:r.get(2)?,action:r.get(3)?,cycle:r.get(4)?,day:r.get(5)?,state:r.get(6)?,before:r.get(7)?,after:r.get(8)?,created:r.get(9)?,updated:r.get(10)?})).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();rows
}
struct Boundary{scope:Option<StageScope>,before:Value,ack:Packet,rows:Vec<Receipt>,sample:tokio::time::Instant,age:Duration}
struct Delivery{boundary:usize,history:Vec<Packet>,windows:Value,after:Value}
struct State{fault:ClockFault,target:usize,delay:bool,path:PathBuf,source:PathBuf,boundaries:Vec<Boundary>,deliveries:Vec<Delivery>,armed:Option<usize>,clock_requests:Vec<usize>,clock_positions:Vec<usize>,clock_frames:Vec<(usize,Vec<u8>)>,last_time:u32,nonce_reached:bool}
thread_local!{static ACTIVE:RefCell<Option<Rc<RefCell<State>>>>=const{RefCell::new(None)};}
fn active()->Option<Rc<RefCell<State>>>{ACTIVE.with(|slot|slot.borrow().clone())}
struct Cleanup;impl Drop for Cleanup{fn drop(&mut self){ACTIVE.with(|slot|*slot.borrow_mut()=None);test_hooks::credit_reset();}}

fn install(state:Rc<RefCell<State>>){
    ACTIVE.with(|slot|{assert!(slot.borrow().is_none());*slot.borrow_mut()=Some(state.clone());});
    let boundary_state=state.clone();let delivery_state=state;
    test_hooks::credit_install(Box::new(move|scope,before,ack|{
        let mut state=boundary_state.borrow_mut();let index=state.boundaries.len()+1;
        assert!(state.armed.is_none(),"a prior post-credit request must be consumed");
        let pending=receipt_rows(&state.path);let row=pending.last().expect("actual durable row before post-credit clock");
        assert_eq!(row.state,"attempted");assert!(row.after.is_none());assert!(!row.id.is_empty());
        assert_eq!(pending.iter().filter(|r|r.state=="attempted").count(),1);
        let sample=scope.post_credit_sampled_at_for_test().unwrap();
        if index==state.target&&(state.delay||state.fault==ClockFault::Stalled){
            let required=Duration::from_millis(9250);let elapsed=sample.elapsed();
            if elapsed<required{std::thread::sleep(required-elapsed);}
            assert!(sample.elapsed()>Duration::from_secs(9));
        }
        let age=sample.elapsed();let boundary=Boundary{scope:Some(scope.clone()),before:serde_json::to_value(before).unwrap(),ack:ack.clone(),rows:pending,sample,age};
        state.boundaries.push(boundary);state.armed=Some(index);
        if index==state.target&&state.fault==ClockFault::Source{equal_replace(&state.source.join("task_params.json"));}
        if index==state.target&&state.fault==ClockFault::Nonce{test_hooks::credit_change_nonce_on_actual_read();}
    }),Box::new(move|scope,before,after,ack,history,windows|{
        let mut state=delivery_state.borrow_mut();let index=state.boundaries.len();let boundary=&state.boundaries[index-1];
        assert!(scope.same(boundary.scope.as_ref().unwrap()));assert_eq!(scope.nonce(),boundary.scope.as_ref().unwrap().nonce());
        assert_eq!(serde_json::to_value(before).unwrap(),boundary.before);assert_eq!(ack.sequence,boundary.ack.sequence);assert_eq!(ack.body,boundary.ack.body);
        assert!(scope.post_credit_sampled_at_for_test().unwrap()>boundary.sample,"actual newer sample retained through original check_actor_clock");
        let mut sequence=before.cursor();for packet in history{assert_eq!(packet.sequence,sequence+1);sequence=packet.sequence;}
        assert_eq!(sequence,after.cursor());assert_eq!(history.iter().filter(|p|p.command==ack.command).count(),1);
        let clocks=history.iter().filter(|p|p.command==1199&&p.sequence>ack.sequence).collect::<Vec<_>>();assert!(!clocks.is_empty());
        assert!(windows.len()>=6);let tail=&windows[windows.len()-5..];
        assert_eq!(tail.iter().map(|w|w.command()).collect::<Vec<_>>(),vec![10500,10501,10502,10503,10300]);
        assert!(clocks.last().unwrap().sequence<=tail[0].floor());
        for window in windows{window.require_scope(scope).unwrap();window.require(history).unwrap();}
        let evidence=serde_json::to_value(windows.iter().map(|w|w.evidence()).collect::<Vec<_>>()).unwrap();
        state.deliveries.push(Delivery{boundary:index,history:history.to_vec(),windows:evidence,after:serde_json::to_value(after).unwrap()});
    }));
}

// Called after the original peer has read and decoded the actual request. With
// ACTIVE absent, old scenarios run the original byte-producing branch unchanged.
pub(super) async fn peer_step(peer:&mut TcpStream,world:&mut World,command:u16,_values:&Value,started:Instant,wire_index:usize)->bool{
    let Some(state)=active()else{return false;};
    if command!=1199{return false;}
    let (index,fault,previous)={let mut s=state.borrow_mut();let previous=s.last_time;s.last_time=world.now+started.elapsed().as_secs()as u32;
        let Some(index)=s.armed.take()else{return false;};
        assert!(!s.boundaries.is_empty());assert!(world.writes>=index);s.clock_requests.push(index);s.clock_positions.push(wire_index-1);
        (index,if index==s.target{s.fault}else{ClockFault::None},previous)};
    let now=world.now+started.elapsed().as_secs()as u32;
    if fault==ClockFault::Missing{return true;}
    let mut bytes=if fault==ClockFault::Malformed{let mut bytes=3u32.to_be_bytes().to_vec();bytes.extend(1199u16.to_be_bytes());bytes.push(0);bytes}else{
        let time=match fault{ClockFault::Zero=>0,ClockFault::Rollback=>world.now-1,ClockFault::Stalled=>previous,ClockFault::CrossDay=>now+86400,ClockFault::Expiry=>now+3601,_=>now};
        frame(1199,json!({"time":time}))};
    if fault==ClockFault::Duplicate{bytes.extend(bytes.clone());}
    if fault==ClockFault::Role{let mut role=world.role.clone();role["rid"]=json!(99);bytes.extend(frame(10301,role));}
    if fault==ClockFault::Epoch{bytes.extend(frame(16607,json!({"type":0})));}
    if fault==ClockFault::DebitRefund{
        bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":9999}]})));
        bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":world.wallet["gold"]}]})));
    }
    if fault==ClockFault::ExtraIncome{
        let val=world.wallet["gold"].as_u64().unwrap()+1;
        bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":val}]})));
        bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":world.wallet["gold"]}]})));
    }
    state.borrow_mut().clock_frames.push((index,bytes.clone()));
    peer.write_all(&bytes).await.unwrap();true
}

async fn execute(tag:&'static str,world:World,fault:ClockFault,target:usize,delay:bool,ordinary_fault:Fault)->(Run,Rc<RefCell<State>>){
    let fixture=fixture(params(tag,false),7,NOW,None).await;
    let state=Rc::new(RefCell::new(State{fault,target,delay,path:fixture.root.path().join("free-rewards-v1.sqlite3"),source:fixture.source.clone(),boundaries:vec![],deliveries:vec![],armed:None,clock_requests:vec![],clock_positions:vec![],clock_frames:vec![],last_time:NOW,nonce_reached:false}));
    let _cleanup=Cleanup;install(state.clone());let run=public(fixture,world,ordinary_fault).await;
    {let mut state=state.borrow_mut();state.nonce_reached=test_hooks::credit_nonce_reached();
        // Retain data evidence only after disconnect. A cloned StageScope must
        // not keep any original per-role custody alive during the reopen test.
        for boundary in &mut state.boundaries{boundary.scope=None;}
    }(run,state)
}
fn unchanged_attempt(run:&Run,state:&State,index:usize){
    let expected=&state.boundaries[index-1].rows;let actual=receipt_rows(&run.free);
    assert_eq!(&actual,expected,"exact original attempted raw and confirmed prefix; fault={:?}, target={}",state.fault,state.target);
    assert_eq!(actual.iter().filter(|r|r.state=="attempted").count(),1);
    let boundary=&state.boundaries[index-1];assert_eq!(actual.last().unwrap().before,expected.last().unwrap().before);
    assert_eq!(run.trace.writes.len(),index);assert_eq!(boundary.ack.command,run.trace.writes[index-1].0);
    let result=&run.batch.as_ref().unwrap().results[0];assert_eq!(result.done,index-1);assert_eq!(result.kind,Kind::Pending);
}
async fn reopen_no_replay(run:&Run,tag:&'static str){
    let original=receipt_rows(&run.free);
    for now in [NOW,NOW+86400]{
        let fixture=fixture_as(params(tag,false),7,now,Some((run.source.clone(),run.free.clone())),"same-role-clock-alias").await;
        let again=public(fixture,World::new(tag,7,now),Fault::None).await;
        assert!(again.trace.writes.is_empty());assert_eq!(receipt_rows(&run.free),original);
    }
}
fn confirmed_same_original(run:&Run,state:&State,expected:usize){
    let actual=receipt_rows(&run.free);assert_eq!(actual.len(),expected);assert_eq!(state.boundaries.len(),expected);assert_eq!(state.deliveries.len(),expected);
    assert_eq!(run.trace.writes.len(),expected);assert!(run.trace.partial.is_empty());
    assert_eq!(run.batch.as_ref().unwrap().results[0].done,expected);
    for (index,row)in actual.iter().enumerate(){let original=&state.boundaries[index].rows[index];
        assert_eq!(row.id,original.id);assert_eq!(row.identity,original.identity);assert_eq!(row.action,original.action);assert_eq!(row.task,original.task);assert_eq!(row.cycle,original.cycle);assert_eq!(row.day,original.day);assert_eq!(row.before,original.before);assert_eq!(row.created,original.created);assert_eq!(row.state,"confirmed");
        let after:Value=serde_json::from_str(row.after.as_ref().unwrap()).unwrap();let delivery=after.get("delivery").or_else(||after.get("compositeDelivery")).unwrap();
        assert_eq!(delivery["before"],state.boundaries[index].before);assert_eq!(delivery["after"],state.deliveries[index].after);
        assert_eq!(delivery["ackSequence"],state.boundaries[index].ack.sequence);assert_eq!(delivery["allLootVerified"],true);
        assert_eq!(delivery["completedReadWindows"],state.deliveries[index].windows);
        assert_eq!(state.deliveries[index].boundary,index+1);
    }
}

#[tokio::test]
async fn post_credit_clock_original_expired_sample_continues_same_lineage_and_closes_one_festival_or_generic_receipt(){
    for tag in ["festival","generic"]{
        let(run,state)=execute(tag,World::new(tag,7,NOW),ClockFault::None,1,true,Fault::None).await;
        let state=state.borrow();assert!(state.boundaries[0].age>Duration::from_secs(9));assert_eq!(state.clock_requests,vec![1]);confirmed_same_original(&run,&state,1);
        let ack=run.trace.commands.iter().position(|c|*c==run.trace.writes[0].0).unwrap();let clock=state.clock_positions[0];
        let page=if tag=="festival"{24810}else{16603};assert!(run.trace.commands[ack+1..clock].contains(&page));
        // Both original post-credit sampling and resource-collection sampling
        // must finish before the five independent resource requests.
        assert_eq!(&run.trace.commands[clock..clock+7],&[1199,1199,10500,10501,10502,10503,10300]);
    }
    // None of these reaches the newly added boundary or sends its request.
    for tag in ["festival","generic"]{for fault in [Fault::MissingAck,Fault::Reject,Fault::NoState]{
        let(run,state)=execute(tag,World::new(tag,7,NOW),ClockFault::None,1,false,fault).await;let state=state.borrow();
        assert!(state.boundaries.is_empty());assert!(state.clock_requests.is_empty());assert_eq!(run.trace.writes.len(),1);
        let rows=receipt_rows(&run.free);assert_eq!(rows.len(),1);assert_eq!(rows[0].state,if fault==Fault::Reject{"rejected"}else{"attempted"});
    }}
}

#[tokio::test]
async fn post_credit_clock_bad_or_missing_native_reply_keeps_same_attempt_and_refuses_reopen_replay(){
    for tag in ["festival","generic"]{for fault in [ClockFault::Missing,ClockFault::Malformed,ClockFault::Duplicate,ClockFault::Zero,ClockFault::Rollback,ClockFault::Stalled,ClockFault::CrossDay,ClockFault::Expiry,ClockFault::Role,ClockFault::Source,ClockFault::Nonce,ClockFault::Epoch]{
        let(run,state)=execute(tag,World::new(tag,7,NOW),fault,1,false,Fault::None).await;
        {let state=state.borrow();assert_eq!(state.boundaries.len(),1,"{tag} {fault:?}");unchanged_attempt(&run,&state,1);
            assert!(state.deliveries.is_empty());
            assert_eq!(state.clock_requests.len(),usize::from(!matches!(fault,ClockFault::Source|ClockFault::Nonce)));assert_eq!(state.nonce_reached,fault==ClockFault::Nonce);
            if fault==ClockFault::Stalled{assert!(state.boundaries[0].age>Duration::from_secs(9));}
            let mutation=run.trace.commands.iter().position(|c|*c==run.trace.writes[0].0).unwrap();
            assert!(!run.trace.commands[mutation+1..].iter().any(|c|matches!(*c,10500..=10503|10300)),"bad post-credit clock cannot begin resource reads");
            if let Some(clock)=state.clock_positions.first(){assert!(!run.trace.commands[clock+1..].contains(&1199),"an invalid original clock cannot be replaced by a later healthy sample; {tag} {fault:?}");}
        }reopen_no_replay(&run,tag).await;
    }}
}

#[tokio::test]
async fn post_credit_clock_quiet_window_debit_refund_and_extra_credit_remain_in_original_gross_history(){
    for fault in [ClockFault::DebitRefund,ClockFault::ExtraIncome]{
        // First real ThemeStar confirms; only the second real ThemeGift clock
        // receives the gross-history fault. No receipt is inserted by the test.
        let(run,state)=execute("theme",World::new("theme",7,NOW),fault,2,false,Fault::None).await;
        {let state=state.borrow();assert_eq!(state.boundaries.len(),2);assert_eq!(state.clock_requests,vec![1,2]);unchanged_attempt(&run,&state,2);
            let first=&state.boundaries[1].rows[0];assert_eq!(first.state,"confirmed");assert_eq!(first.task,"ts");
            let observed=state.deliveries.iter().find(|d|d.boundary==2).expect("same complete five windows reach original gross proof");
            let ack=state.boundaries[1].ack.sequence;let clock=observed.history.iter().find(|p|p.sequence>ack&&p.command==1199).unwrap();
            let pushes=observed.history.iter().filter(|p|p.command==10305&&p.sequence>clock.sequence).collect::<Vec<_>>();assert_eq!(pushes.len(),2);
            let values=pushes.iter().map(|p|p.data.as_ref().unwrap()["assets"][0]["val"].as_u64().unwrap()).collect::<Vec<_>>();
            assert_eq!(values[1],10010);assert_eq!(values[0],if fault==ClockFault::DebitRefund{9999}else{10011});
            let row=&run.batch.as_ref().unwrap().results[0];
            let original_cause=row.evidence.iter().filter_map(|item|item.get("summary")).filter_map(|item|item.get("detail")).filter_map(Value::as_str).collect::<Vec<_>>().join(";");
            assert!(original_cause.contains("货币减少")||original_cause.contains("额外收入"),"{}; stage={original_cause}",row.detail);
        }reopen_no_replay(&run,"theme").await;
    }
}

#[tokio::test]
async fn post_credit_clock_shared_theme_star_and_group_gift_follow_same_scope_and_failure_custody(){
    for route in ["star","group"]{for fault in [ClockFault::None,ClockFault::Missing]{
        let mut world=World::new("theme",7,NOW);
        if route=="star"{world.pages.get_mut(&30416).unwrap()["gift_list"][0]["cnt"]=json!(1);}else{world.pages.get_mut(&30401).unwrap()["award_list"][0]["free_state"]=json!(2);}
        let(run,state)=execute("theme",world,fault,1,false,Fault::None).await;
        {let state=state.borrow();assert_eq!(state.boundaries.len(),1);assert_eq!(state.clock_requests,vec![1]);assert_eq!(run.trace.writes.len(),1);
            assert_eq!(run.trace.writes[0].0,if route=="star"{30402}else{30417});let rows=receipt_rows(&run.free);assert_eq!(rows[0].task,"ts");
            let action:crate::receipts::FreeAction=serde_json::from_str(&rows[0].action).unwrap();
            let group=run.trace.writes[0].1["group_id"].as_u64().unwrap()as u32;
            assert_eq!(action,if route=="star"{crate::receipts::FreeAction::ThemeStar(group,5)}else{crate::receipts::FreeAction::ThemeGift(group)});
            if fault==ClockFault::None{confirmed_same_original(&run,&state,1);}else{unchanged_attempt(&run,&state,1);assert!(state.deliveries.is_empty());}
        }if fault!=ClockFault::None{reopen_no_replay(&run,"theme").await;}
    }}
}
