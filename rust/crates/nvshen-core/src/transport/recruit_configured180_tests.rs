//! Real queued TCP/Store/SQLite configured-invocation fixtures, authored UNRUN.
use super::*;
#[path="recruit_caretaker190_tests.rs"]
mod caretaker190;
use super::super::configured180::{InvocationEnd180,InvocationReport180};
#[path="recruit_lifetime230_tests.rs"]
pub(crate) mod lifetime230;
#[path="recruit_skip201_tests.rs"]
pub(crate) mod skip201;
#[path="recruit_repairs193_tests.rs"]
pub(crate) mod repairs193;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Fault180 {None,MissingSecondAck,SourceAfterFirst,OptionsAfterFirst,CancelAfterFirst,
    ForeignRoleAfterFirst,DayAfterFirst,RollbackAfterFirst,InputAfterFirst,DeadlineAfterFirst}

thread_local! {
    static DEADLINE253:std::cell::Cell<bool>=const {std::cell::Cell::new(false)};
    static DEADLINE_SEEN253:std::cell::RefCell<Option<(Instant,Instant)>>=const {std::cell::RefCell::new(None)};
}
struct DeadlineReset253(bool);
impl Drop for DeadlineReset253 {fn drop(&mut self){DEADLINE253.with(|flag|flag.set(self.0));}}
pub(super) fn deadline_peer_wait253()->bool {DEADLINE253.with(std::cell::Cell::get)}
pub(crate) async fn wait_original_deadline253(admission:&ReadAdmission,confirmed:usize) {
    if confirmed!=1 || !deadline_peer_wait253() {return;}
    let original=admission.deadline().unwrap();
    tokio::time::sleep_until(original+Duration::from_millis(2)).await;
    assert_eq!(admission.deadline().unwrap(),original,"the original invocation deadline cannot renew");
    let after=Instant::now();assert!(after>=original);
    DEADLINE_SEEN253.with(|slot|assert!(slot.borrow_mut().replace((original,after)).is_none()));
}

struct World180 {
    original:NativeWorld,
    roster:Vec<u32>,
    free:[u32;3],
    cooldown:[u32;3],
    server_now:u32,
    high_unlocked:bool,
    draws:u32,
    daily_before:u32,
    clock_since_draw:u32,
    clock_epoch315:Option<u32>,
    clock_samples315:Option<Vec<(Instant,u32)>>,
    capacity:u32,
    preview:Option<u32>,
}
impl World180 {
    fn new(free_high:u32,high_tickets:u32,daily_before:u32)->Self {
        let mut original=NativeWorld::new(Route::HighTicket,Fault::None);
        original.items.retain(|row|row["base_id"]!=10403);
        if high_tickets>0 {original.items.push(ordinary(101,10403,high_tickets));}
        original.items.iter_mut().find(|row|row["id"]==100).unwrap()["quantity"]=json!(10);
        original.wallet["friend_point"]=json!(1000);
        if let Some(pay)=mixed_payment::scenario() {
            original.wallet["gold"]=json!(pay.gold);original.wallet["red_gold"]=json!(pay.red);
            original.mixed=Some(pay);
        }
        Self {original,roster:vec![1,2],free:[0,0,free_high],cooldown:[0;3],server_now:NOW,high_unlocked:true,draws:0,daily_before,clock_since_draw:0,clock_epoch315:None,clock_samples315:None,
            capacity:40,preview:None}
    }
    fn server_clock315(mut self,epoch:u32)->Self {
        self.clock_epoch315=Some(epoch);self.clock_samples315=Some(Vec::new());self
    }
    fn pools(&self)->Value {
        json!({"recruit_list":([100,200,300].iter().enumerate().map(|(index,id)|json!({"group_id":id,
            "draw_list":[{"times":1,"kv_list":[{"key":4,"val":self.free[index],"str_val":""},
                {"key":5,"val":self.cooldown[index],"str_val":""}]}]})).collect::<Vec<_>>())})
    }
    fn response(&mut self,request:&Request111,started:Instant)->Vec<u8> {
        let values=decoded(request);
        match request.command {
            // A real complete sign page with an invalid state makes V8's
            // original sign producer report ReadFailed and retain its retry.
            14100 if self.clock_epoch315.is_some()=>frame(14100,json!({"day":1,"status":3})),
            1199=>{self.clock_since_draw+=1;self.server_now=self.clock_epoch315.unwrap_or(NOW)+started.elapsed().as_secs() as u32;
                if let Some(samples)=&mut self.clock_samples315 {samples.push((Instant::now(),self.server_now));}
                frame(1199,json!({"time":self.server_now}))},
            13000=>frame(13000,json!({"max_dun_id":if self.high_unlocked {10020}else{10001}})),
            23200=>frame(23200,self.pools()),
            11025=>frame(11025,json!({"sort_type":0,"num":self.capacity,"partners":self.roster.iter()
                .map(|id|owned(11025,*id)).collect::<Vec<_>>()})),
            11026=>{
                let rows=values["partner_ids"].as_array().unwrap().iter().map(|row| {
                    let id=u32::try_from(row["partner_id"].as_u64().unwrap()).unwrap();
                    assert!(self.roster.contains(&id));owned(11026,id)
                }).collect::<Vec<_>>();frame(11026,json!({"partners":rows}))
            },
            10400=>{
                let value=(self.daily_before+self.draws).min(3);let finish=u8::from(value==3);
                frame(10400,json!({"quest_list":[{"id":90003,"finish":finish,"accept_time":NOW,
                    "progress":[{"id":1,"finish":finish,"target":0,"target_val":3,"value":value,"ext_data":[]}]}]}))
            },
            _=>self.original.response(request,started),
        }
    }
    fn mutate(&mut self,request:&Request111)->Vec<u8> {
        let values=decoded(request);assert_eq!(values["times"],1);
        let pool=values["group_id"].as_u64().unwrap() as u16;
        let kind=values["recruit_type"].as_u64().unwrap() as u8;
        assert!([100,200,300].contains(&pool));assert!([1,3,4].contains(&kind));
        let mut bytes=Vec::new();
        if kind==1 {
            let index=usize::from(pool/100-1);assert!(pool!=200&&self.free[index]>0);self.free[index]-=1;
            if self.free[index]==0 {self.cooldown[index]=self.server_now.checked_add(3600).unwrap();}
            bytes.extend(frame(23202,json!({"group_id":pool,"free_times":self.free[index],"free_cd_end":self.cooldown[index]})));
        } else if kind==3 {
            assert_eq!(pool,300);
            if let Some(pay)=self.original.mixed {
                for (id,key,debit) in [(3,"gold",pay.gold_debit),(4,"red_gold",pay.red_debit)] {
                    if debit==0 {continue;}
                    let before=self.original.wallet[key].as_u64().unwrap();
                    let after=before.checked_sub(u64::from(debit)).unwrap();
                    self.original.wallet[key]=json!(after);
                    bytes.extend(frame(10305,json!({"assets":[{"label":id,"val":after}]})));
                }
            } else {
                let before=self.original.wallet["gold"].as_u64().unwrap();assert!(before>=220);
                self.original.wallet["gold"]=json!(before-220);
                bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":before-220}]})));
            }
        } else if pool==200 {
            let before=self.original.wallet["friend_point"].as_u64().unwrap();assert!(before>=100);
            self.original.wallet["friend_point"]=json!(before-100);
            bytes.extend(frame(10305,json!({"assets":[{"label":14,"val":before-100}]})));
        } else {
            let base=if pool==100 {10401}else{10403};
            let index=self.original.items.iter().position(|row|row["base_id"]==base).unwrap();
            let quantity=self.original.items[index]["quantity"].as_u64().unwrap();assert!(quantity>0);
            if quantity==1 {
                let old=self.original.items.remove(index);
                bytes.extend(frame(10511,json!({"item_list":[{"storage":1,"id":old["id"],"pos":old["pos"]}]})));
            } else {
                self.original.items[index]["quantity"]=json!(quantity-1);
                bytes.extend(frame(10512,json!({"item_list":[ordinary_update(self.original.items[index].clone())]})));
            }
        }
        let (gain,score)=match pool {100=>(1000,1),200=>(2000,2),300=>(5000,20),_=>unreachable!()};
        let experience=self.original.wallet["hero_exp"].as_u64().unwrap()+gain;
        let recruit_score=self.original.wallet["recruit_hero"].as_u64().unwrap()+score;
        self.original.wallet["hero_exp"]=json!(experience);self.original.wallet["recruit_hero"]=json!(recruit_score);
        bytes.extend(frame(10305,json!({"assets":[{"label":22,"val":experience},{"label":23,"val":recruit_score}]})));
        if let Some(row)=self.original.items.iter_mut().find(|row|row["base_id"]==20101) {
            row["quantity"]=json!(row["quantity"].as_u64().unwrap()+3);
            bytes.extend(frame(10512,json!({"item_list":[ordinary_update(row.clone())]})));
        } else {
            let reward=ordinary(201,20101,3);self.original.items.push(reward.clone());
            bytes.extend(frame(10510,json!({"item_list":[ordinary_update(reward)]})));
        }
        let id=9001+self.draws;self.roster.push(id);
        bytes.extend(frame(11001,json!({"partners":[owned(11001,id)]})));
        bytes.extend(frame(23201,json!({"group_id":pool,"times":1,"flag":0,
            "rewards":[{"base_id":20101,"num":3},{"base_id":24000,"num":1}],
            "partner_bids":[{"partner_bid":10101,"init_star":1}],"partner_chips":[],"must_five_num":0})));
        self.draws+=1;self.clock_since_draw=0;self.original.after=true;bytes
    }
}

#[inline(never)]
fn fixture180(options: Value, purpose: Purpose) -> std::pin::Pin<Box<dyn std::future::Future<Output = Fixture>>> {
    Box::pin(fixture180_inner(options, purpose))
}

async fn fixture180_inner(options:Value,purpose:Purpose)->Fixture {
    let route=if options["allow_gold"]==true {Route::Paid}else{Route::HighTicket};
    let first=Fixture::new(route,purpose).await;
    let Fixture {root,source,accounts,settings,authority,actor,peer,..}=first;
    drop((authority,actor,peer));
    let snapshot=settings.snapshot().unwrap();settings.save_task(snapshot.revision.as_deref(),"recruit",options).unwrap();
    Fixture::bind(root,source,accounts,settings,purpose).await
}
struct Run180 {report:InvocationReport180,trace:Vec<Request111>,rows:Vec<DrawRow>,entries:Vec<Ledger>}
async fn serve180(peer:&mut TcpStream,world:&mut World180,fault:Fault180,cancel:&CancellationToken,
    started:Instant,source:&Path,_settings:&Store,journal:&Path)->Vec<Request111> {
    let mut trace=Vec::new();let mut injected=false;
    while let Some(request)=next(peer).await {
        assert!(request.complete);let command=request.command;trace.push(request.clone());
        assert!(!matches!(command,11015|11008|23212),"configured test cannot buy capacity");
        if command==11075 {
            assert_eq!(world.roster.len(),world.capacity as usize);
            let selected=decoded(&request);let list=selected["list"].as_array().unwrap();assert_eq!(list.len(),1);
            let id=u32::try_from(list[0]["partner_id"].as_u64().unwrap()).unwrap();
            assert_ne!(id,1);assert!(world.roster.contains(&id));assert!(world.preview.replace(id).is_none());
            peer.write_all(&frame(11075,json!({"code":1,"msg":"preview","list":[{"id":20101,"num":5}]}))).await.unwrap();
            continue;
        }
        if command==11076 {
            let id=world.preview.take().expect("real preview must precede deletion");
            assert_eq!(decoded(&request),json!({"list":[{"partner_id":id}]}));
            let db=Connection::open_with_flags(journal,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            let entered:u32=db.query_row("SELECT COUNT(*) FROM recruit_cleanup_attempts_v1 WHERE state='wire_entered' AND terminal_json IS NULL",[],|row|row.get(0)).unwrap();
            assert_eq!(entered,1);drop(db);
            world.roster.retain(|owned|*owned!=id);
            let mut bytes=if let Some(row)=world.original.items.iter_mut().find(|row|row["base_id"]==20101) {
                row["quantity"]=json!(row["quantity"].as_u64().unwrap()+5);
                frame(10512,json!({"item_list":[ordinary_update(row.clone())]}))
            } else {
                let reward=ordinary(201,20101,5);world.original.items.push(reward.clone());
                frame(10510,json!({"item_list":[ordinary_update(reward)]}))
            };
            bytes.extend(frame(11076,json!({"code":1,"msg":"removed","list":[{"partner_id":id}]})));
            peer.write_all(&bytes).await.unwrap();continue;
        }
        if command==23201 {
            let rows=draw_rows(journal);
            let current=rows.iter().filter(|row|row.state=="wire_entered").collect::<Vec<_>>();assert_eq!(current.len(),1);
            assert!(current[0].wire.is_some()&&current[0].handoff.is_some()&&current[0].ack.is_none());
            let bytes=world.mutate(&request);
            if lifetime230::after_actual_draw230(journal) {continue;}
            if fault==Fault180::MissingSecondAck&&world.draws==2 {continue;}
            peer.write_all(&bytes).await.unwrap();continue;
        }
        // Two clocks belong to the settled after-read. The next one starts the
        // next genuinely fresh Before, still under the original invocation.
        let next_before=world.draws==1&&command==1199&&world.clock_since_draw==2;
        if next_before&&!injected {
            injected=true;
            match fault {
                Fault180::SourceAfterFirst=>equal_replace(&source.join("task_params.json")),
                Fault180::OptionsAfterFirst=>{
                    // The active invocation owns the protected GUI settings,
                    // so a normal editor save correctly refuses publication.
                    // Publish the external saved-source option change actually
                    // being tested, keeping every unrelated/unknown raw value.
                    let path=source.join("task_params.json");
                    let mut saved:Value=serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                    let row=saved["recruit"].as_object_mut().unwrap();
                    for key in ["high_times","normal_times","friend_times"]{row.insert(key.into(),json!(0));}
                    fs::write(&path,serde_json::to_vec(&saved).unwrap()).unwrap();
                },
                Fault180::CancelAfterFirst=>cancel.cancel(),
                Fault180::DeadlineAfterFirst=>{},
                _=>{},
            }
        }
        let mut bytes=world.response(&request,started);
        if next_before {
            if fault==Fault180::DayAfterFirst {bytes=frame(1199,json!({"time":NOW+86400}));}
            if fault==Fault180::RollbackAfterFirst {bytes=frame(1199,json!({"time":NOW-1}));}
            if fault==Fault180::InputAfterFirst {bytes.extend(frame(11095,json!({})));}
        }
        if injected&&world.draws==1&&command==10300&&fault==Fault180::ForeignRoleAfterFirst {
            bytes=frame(10301,json!({"rid":8,"srv_id":"ns_300","name":"Fixture","lev":80}));
            bytes.extend(frame(10302,world.original.wallet.clone()));
        }
        match peer.write_all(&bytes).await {Ok(())=>{},Err(error) if matches!(error.kind(),
            std::io::ErrorKind::BrokenPipe|std::io::ErrorKind::ConnectionReset|std::io::ErrorKind::ConnectionAborted)=>break,
            Err(error)=>panic!("configured native fixture write: {error}")}
    }
    trace
}
async fn run180_result(fixture:&mut Fixture,mut world:World180,fault:Fault180)
    ->(Result<InvocationReport180,Error>,Vec<Request111>) {
    let _deadline253=DeadlineReset253(DEADLINE253.with(|flag|flag.replace(fault==Fault180::DeadlineAfterFirst)));
    if fault==Fault180::DeadlineAfterFirst {DEADLINE_SEEN253.with(|slot|*slot.borrow_mut()=None);}
    let actor=fixture.actor.take().unwrap();let mut peer=fixture.peer.take().unwrap();let cancel=CancellationToken::new();
    let journal=fixture.journal();
    let queued=async {
        let result=fixture.authority.recruit180_configured(None,&cancel).await;
        fixture.authority.close().await;result
    };
    let server=serve180(&mut peer,&mut world,fault,&cancel,fixture.native_started,&fixture.source,&fixture.settings,&journal);
    let (result,(),trace)=tokio::join!(queued,actor.run(),server);
    (result,trace)
}
async fn run180(fixture:&mut Fixture,world:World180,fault:Fault180)->Run180 {
    let (result,trace)=run180_result(fixture,world,fault).await;
    let journal=fixture.journal();
    Run180 {report:result.unwrap(),trace,rows:draw_rows(&journal),entries:ledger(&journal)}
}
fn assert_lineage180(run:&Run180,expected:&[(u16,u8)]) {
    let draws=run.trace.iter().filter(|request|request.command==23201).collect::<Vec<_>>();
    assert_eq!(draws.len(),expected.len());assert_eq!(run.rows.len(),expected.len());
    for (request,(pool,kind)) in draws.iter().zip(expected) {
        assert_eq!(decoded(request),json!({"group_id":pool,"times":1,"recruit_type":kind}));
    }
    let before=run.rows.iter().map(|row|serde_json::from_str::<Value>(&row.before).unwrap()).collect::<Vec<_>>();
    assert!(before.iter().all(|row|row["run"]==before[0]["run"]));
    let mut cursors=before.iter().map(|row|row["proposal"]["configuredCursor"].as_u64().unwrap()).collect::<Vec<_>>();
    cursors.sort_unstable();assert_eq!(cursors,(0..expected.len() as u64).collect::<Vec<_>>());
    assert_eq!(run.report.confirmed_count(),expected.len());assert_eq!(run.report.spent(),
        expected.iter().filter(|(_,kind)|*kind==3).count() as u64*220);
    assert!(run.rows.iter().all(|row|row.state=="complete"&&row.terminal.is_some()));
    assert!(run.report.completed());assert!(!run.report.must_stop());
    let commands=run.trace.iter().map(|request|request.command).collect::<Vec<_>>();
    let positions=commands.iter().enumerate().filter_map(|(index,command)|(*command==23201).then_some(index)).collect::<Vec<_>>();
    for pair in positions.windows(2) {
        let segment=&commands[pair[0]+1..pair[1]];
        for command in [10905,13000,11213,26425,10353] {assert!(segment.contains(&command),"missing fresh Before {command}");}
    }
}

#[tokio::test]
async fn recruit180_actual_configured_order_free_ticket_normal_friend_uses_one_planner_and_run() {
    let mut fixture=fixture180(json!({"high_times":2,"normal_times":1,"friend_times":1}),Purpose::Manual).await;
    let run=run180(&mut fixture,World180::new(1,2,0),Fault180::None).await;
    assert_lineage180(&run,&[(300,1),(300,4),(100,4),(200,4)]);assert!(run.entries.is_empty());
}
#[tokio::test]
async fn recruit180_actual_positive_ticket_precedes_explicit_paid_fallback_without_special_or_capacity_purchase() {
    let mut fixture=fixture180(json!({"high_times":3,"normal_times":0,"friend_times":0,"allow_gold":true}),Purpose::Manual).await;
    let run=run180(&mut fixture,World180::new(0,1,0),Fault180::None).await;
    assert_lineage180(&run,&[(300,4),(300,3),(300,3)]);
    assert_eq!(run.entries.len(),2);assert!(run.entries.iter().all(|row|row.spent==Some(220)&&row.state=="confirmed"));
}
#[tokio::test]
async fn recruit180_actual_daily_deficit_three_is_not_a_new_manual_budget_per_draw() {
    let mut fixture=fixture180(json!({"high_times":1,"normal_times":2,"friend_times":0}),Purpose::Daily).await;
    let run=run180(&mut fixture,World180::new(1,2,0),Fault180::None).await;
    assert_lineage180(&run,&[(300,1),(100,4),(100,4)]);
    let evidence=run.report.evidence();assert_eq!(evidence["dailyAfter"]["after"],3);
    assert_eq!(evidence["dailyBefore"]["counter"],json!([0,3]));
}
#[tokio::test]
async fn recruit180_actual_daily_already_complete_zero_and_manual_same_options_still_draws() {
    let options=json!({"high_times":1,"normal_times":0,"friend_times":0});
    let mut daily=fixture180(options.clone(),Purpose::Daily).await;
    let run=run180(&mut daily,World180::new(1,2,3),Fault180::None).await;
    assert_eq!(run.report.planned_count(),0);assert!(run.rows.is_empty());assert!(run.report.completed());
    assert!(!run.trace.iter().any(|request|matches!(request.command,23201|11025|11026|10500)));
    let mut manual=fixture180(options,Purpose::Manual).await;
    let run=run180(&mut manual,World180::new(1,2,3),Fault180::None).await;assert_lineage180(&run,&[(300,1)]);
}
#[tokio::test]
async fn recruit180_actual_unknown_second_wire_preserves_first_complete_and_stops_remaining_after_restart() {
    let mut fixture=fixture180(json!({"high_times":3,"normal_times":0}),Purpose::Manual).await;
    let run=run180(&mut fixture,World180::new(1,2,0),Fault180::MissingSecondAck).await;
    assert_eq!(run.report.confirmed_count(),1);assert!(run.report.pending()&&run.report.must_stop());
    assert_eq!(run.rows.iter().filter(|row|row.state=="complete").count(),1);
    assert_eq!(run.rows.iter().filter(|row|row.terminal.is_none()).count(),1);
    assert_eq!(run.trace.iter().filter(|request|request.command==23201).count(),2);
    let before=run.rows;let mut restart=fixture.restart(Purpose::Manual).await;
    let again=run180(&mut restart,World180::new(0,0,0),Fault180::None).await;
    assert_eq!(again.rows,before);assert!(again.report.pending());assert!(again.trace.is_empty());
}
#[tokio::test]
async fn recruit180_actual_changed_source_options_cancel_role_day_time_or_input_stops_confirmed_prefix() {
    for fault in [Fault180::SourceAfterFirst,Fault180::OptionsAfterFirst,Fault180::CancelAfterFirst,
        Fault180::ForeignRoleAfterFirst,Fault180::DayAfterFirst,Fault180::RollbackAfterFirst,Fault180::InputAfterFirst] {
        let mut fixture=fixture180(json!({"high_times":2,"normal_times":0}),Purpose::Manual).await;
        let run=run180(&mut fixture,World180::new(1,2,0),fault).await;
        assert_eq!(run.report.confirmed_count(),1,"{fault:?}: {}",run.report.detail());
        assert!(run.report.must_stop());assert_eq!(run.rows.len(),1);assert_eq!(run.rows[0].state,"complete");
        assert_eq!(run.trace.iter().filter(|request|request.command==23201).count(),1);
    }
}
#[tokio::test]
async fn recruit180_actual_original_sixty_second_deadline_keeps_prefix_without_renewal() {
    let mut fixture=fixture180(json!({"high_times":2,"normal_times":0}),Purpose::Manual).await;
    let started=Instant::now();
    let run=run180(&mut fixture,World180::new(1,2,0),Fault180::DeadlineAfterFirst).await;
    assert!(started.elapsed()>=Duration::from_secs(60));assert!(started.elapsed()<Duration::from_secs(75));
    assert_eq!(run.report.end(),InvocationEnd180::Deadline);assert_eq!(run.report.confirmed_count(),1);
    let (original,after)=DEADLINE_SEEN253.with(|slot|slot.borrow_mut().take()).expect("the original inter-attempt deadline must actually expire");
    assert!(after>=original);assert!(original>=started+Duration::from_secs(60));
    assert_eq!(run.rows.len(),1);assert_eq!(run.rows[0].state,"complete");assert!(run.report.must_stop());
}
#[tokio::test]
async fn recruit180_actual_cleanup_interleave_uses_single_credit_without_draw_or_daily_credit() {
    let mut fixture=fixture180(json!({"high_times":1,"normal_times":0}),Purpose::Daily).await;
    let mut world=World180::new(1,2,2);world.capacity=21;world.roster=(1..=21).collect();
    let run=run180(&mut fixture,world,Fault180::None).await;
    assert_lineage180(&run,&[(300,1)]);
    let evidence=run.report.evidence();assert_eq!(evidence["cleanupRemoved"],1);
    assert_eq!(evidence["dailyAfter"]["before"],2);assert_eq!(evidence["dailyAfter"]["after"],3);
    assert_eq!(run.trace.iter().filter(|request|request.command==11075).count(),1);
    assert_eq!(run.trace.iter().filter(|request|request.command==11076).count(),1);
    let db=Connection::open_with_flags(fixture.journal(),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let cleanup:(String,String)=db.query_row("SELECT state,before_json FROM recruit_cleanup_attempts_v1",[],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();
    assert_eq!(cleanup.0,"complete");let before:Value=serde_json::from_str(&cleanup.1).unwrap();
    let draw:Value=serde_json::from_str(&run.rows[0].before).unwrap();assert_eq!(before["run"],draw["run"]);
    assert!(draw["proposal"]["slotAdmission"].get("ReleasedCleanupSlot").is_some());
}
#[tokio::test]
async fn recruit180_actual_prewire_unlock_unavailable_advances_only_configured_cursor() {
    let mut fixture=fixture180(json!({"high_times":1,"normal_times":1}),Purpose::Manual).await;
    let mut world=World180::new(0,2,0);world.high_unlocked=false;
    let run=run180(&mut fixture,world,Fault180::None).await;
    assert_eq!(run.report.confirmed_count(),1);assert_eq!(run.rows.len(),1);
    let before:Value=serde_json::from_str(&run.rows[0].before).unwrap();
    assert_eq!(before["proposal"]["configuredCursor"],1);assert_eq!(before["proposal"]["settledBefore"],0);
    assert_eq!(before["request"],json!({"group_id":100,"times":1,"recruit_type":4}));
    let evidence=run.report.evidence();assert_eq!(evidence["configuredCursor"],2);assert_eq!(evidence["settledDraws"],1);
    assert_eq!(evidence["skippedUnavailable"],1);assert!(run.report.must_stop());assert!(!run.report.completed());
}
#[tokio::test]
async fn recruit180_actual_existing_manual_task_entry_keeps_opaque_native_facts_out_of_display_json() {
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    let fixture=fixture180(json!({"high_times":1,"normal_times":1}),Purpose::Manual).await;
    let journal=fixture.journal();
    let Fixture {root: _root,source,settings,authority,actor,peer,native_started,..}=fixture;
    let mut peer=peer.unwrap();let mut world=World180::new(1,2,0);let cancel=CancellationToken::new();
    let server=serve180(&mut peer,&mut world,Fault180::None,&cancel,native_started,&source,&settings,&journal);
    let (result,(),trace)=tokio::join!(authority.recruit180_public(false),actor.unwrap().run(),server);
    let batch=result.unwrap();assert!(batch.remaining.is_empty());assert!(batch.stop_reason.is_none());
    assert_eq!(batch.results.len(),1);assert_eq!(batch.results[0].task,"recruit");assert_eq!(batch.results[0].done,2);
    assert_eq!(batch.results[0].kind,crate::free_rewards::Kind::Completed);
    assert_eq!(batch.recruit180.len(),1);assert!(batch.recruit180[0].completed());assert!(!batch.recruit180[0].daily());
    let shown=serde_json::to_value(&batch).unwrap();assert!(shown.get("recruit180").is_none());
    assert_eq!(trace.iter().filter(|request|request.command==23201).count(),2);
    assert_eq!(draw_rows(&journal).len(),2);
}
#[tokio::test]
async fn recruit180_actual_daily_task_entry_uses_fresh_90003_deficit_and_not_manual_counts() {
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    let fixture=fixture180(json!({"high_times":3,"normal_times":2}),Purpose::Daily).await;
    let journal=fixture.journal();
    let Fixture {root: _root,source,settings,authority,actor,peer,native_started,..}=fixture;
    let mut peer=peer.unwrap();let mut world=World180::new(1,2,2);let cancel=CancellationToken::new();
    let server=serve180(&mut peer,&mut world,Fault180::None,&cancel,native_started,&source,&settings,&journal);
    let (result,(),trace)=tokio::join!(authority.recruit180_public(true),actor.unwrap().run(),server);
    let batch=result.unwrap();assert_eq!(batch.results[0].done,1);assert!(batch.remaining.is_empty());
    assert_eq!(batch.recruit180.len(),1);assert!(batch.recruit180[0].daily()&&batch.recruit180[0].completed());
    assert_eq!(trace.iter().filter(|request|request.command==23201).count(),1);
    assert_eq!(draw_rows(&journal).len(),1);
}

#[tokio::test]
async fn manual_daily_local_workspace_recruit_uses_free_and_tickets_without_paid_fallback() {
    Box::pin(manual_daily_local_recruit(Fault180::None)).await;
}

#[tokio::test]
async fn manual_daily_local_workspace_recruit_keeps_unknown_for_next_day_alias() {
    Box::pin(manual_daily_local_recruit(Fault180::MissingSecondAck)).await;
}

async fn manual_daily_local_recruit(fault: Fault180) {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("legacy");
    let settings_path = root.path().join("settings.protected");
    let settings = Store::new(settings_path.clone());
    let saved = settings.create_local_workspace(None).unwrap();
    let saved = settings.save_task(saved.revision.as_deref(), "recruit",
        json!({"high_times":3,"normal_times":0,"friend_times":0,"allow_gold":true})).unwrap();
    let saved = settings.save_care(saved.revision.as_deref(), None, explicit_care(440)).unwrap();
    settings.inject_external_change_for_test(saved.revision.as_deref(), |document| {
        document["params"]["actchain"] = json!({"retry_keys":["recruit"],"skip_finalization":true});
    }).unwrap();
    let accounts = root.path().join("accounts.protected");
    let account_store = AccountStore::new(accounts.clone());
    for name in ["recruit71", "recruit71-alias"] {
        let mut account = NewAccount::temporary(name.into(), "synthetic-password".into(), Channel::Gjx);
        account.binding=Some(Binding {rid:7,server_id:"ns_300".into(),name:"Fixture".into()});
        account_store.add(account_store.snapshot().unwrap().revision.as_deref(), account).unwrap();
    }
    let settings_bytes = fs::read(&settings_path).unwrap();
    let account_bytes = fs::read(&accounts).unwrap();
    let journal = source.join("diamond_spending.sqlite3");
    let (row, trace) = Box::pin(run_local_manual_recruit(root.path(), &settings, &account_store,
        "recruit71", NOW, fault)).await;
    let draws = trace.iter().filter(|req| req.command == 23201).map(decoded).collect::<Vec<_>>();
    let rows = draw_rows(&journal);
    assert!(ledger(&journal).is_empty(), "manual daily must not issue a diamond debit");
    let expected = [(300,1), (100,4), (100,4)];
    let unknown = fault == Fault180::MissingSecondAck;
    let count = if unknown { 2 } else { 3 };
    assert_eq!(draws, expected[..count].iter().map(|(pool,kind)|
        json!({"group_id":pool,"times":1,"recruit_type":kind})).collect::<Vec<_>>(),
        "{}; commands={:?}", row.detail, trace.iter().map(|request| request.command).collect::<Vec<_>>());
    assert_eq!(rows.len(), count);
    if unknown {
        assert_eq!(row.kind, crate::free_rewards::Kind::Pending);
        assert_eq!(rows.iter().filter(|entry| entry.state == "complete").count(), 1);
        assert_eq!(rows.iter().filter(|entry| entry.state == "wire_entered" && entry.terminal.is_none()).count(), 1);
        let bytes = fs::read(&journal).unwrap();
        let (alias, next_trace) = Box::pin(run_local_manual_recruit(root.path(), &settings, &account_store,
            "recruit71-alias", NOW + 86400, Fault180::None)).await;
        assert_eq!(alias.kind, crate::free_rewards::Kind::Pending);
        assert!(next_trace.iter().all(|request| request.command != 23201));
        assert_eq!(draw_rows(&journal), rows);
        assert_eq!(fs::read(&journal).unwrap(), bytes);
    } else {
        assert_eq!(row.kind, crate::free_rewards::Kind::Completed, "{}", row.detail);
        assert_eq!(row.done, 3);
        assert!(rows.iter().all(|entry| entry.state == "complete" && entry.debit.is_none()));
    }
    assert_eq!(fs::read(settings_path).unwrap(), settings_bytes);
    assert_eq!(fs::read(accounts).unwrap(), account_bytes);
    assert_eq!(fs::read(source.join("unattended.lock")).unwrap(), b"");
    for file in ["task_params.json", "unattended_settings.json", "unattended.json"] {
        assert!(!source.join(file).exists());
    }
}

async fn run_local_manual_recruit(
    root: &Path, settings: &Store, account_store: &AccountStore, account: &str, now: u32, fault: Fault180,
) -> (crate::free_rewards::ResultSummary, Vec<Request111>) {
    let snapshot = account_store.snapshot().unwrap();
    let id = &snapshot.accounts.iter().find(|row| row.account == account).unwrap().id;
    let guard = account_store.select_batch(snapshot.revision.as_deref(), std::slice::from_ref(id))
        .unwrap().guard_for(id).unwrap().unwrap();
    let execution = ExecutionAdmission::load(settings, settings.snapshot().unwrap().revision.as_deref(),
        &root.join("free-rewards-v1.sqlite3")).unwrap();
    let (session, mut actor, mut peer, scope, _) = crate::transport::close_diagnostic_tests::seeded_actor274(7, now).await;
    actor.heartbeat_interval = Duration::from_secs(600);
    let clock = actor.native_clock.as_ref().unwrap();
    let started = clock.sampled_at_for_test();
    let clock = clock.observation(session.scope_nonce()).unwrap();
    let role = crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let authority = Box::pin(Authority::selected_account274(&root.join("leases"), session, scope, clock,
        Constraints::role_day(), execution, guard, Purpose::Daily, role, account)).await;
    let (service, execution, http) = authority.recruit180_into_service();
    http.repeat_first_pending_for_fixture(2);
    let source = root.join("legacy");
    let journal = source.join("diamond_spending.sqlite3");
    let mut world = World180::new(1,0,0).server_clock315(now);
    let cancel = CancellationToken::new();
    let run = async {
        let result = service.run_manual_daily(7,7,"ns_300".into(),execution,false).await;
        service.disconnect().await;
        result
    };
    let (batch, (), trace) = tokio::join!(Box::pin(run), Box::pin(actor.run()),
        Box::pin(serve180(&mut peer,&mut world,fault,&cancel,started,&source,settings,&journal)));
    let batch = batch.unwrap();
    let row = batch.results.into_iter().find(|row| row.task == "recruit")
        .unwrap_or_else(||panic!("Missing original recruit step: {:?}",batch.stop_reason));
    (row, trace)
}

#[tokio::test]
async fn recruit180_actual_existing_service_unknown_second_wire_keeps_prefix_and_halts_task_tail() {
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    let fixture=fixture180(json!({"high_times":3,"normal_times":0}),Purpose::Manual).await;
    let journal=fixture.journal();
    let Fixture {root: _root,source,settings,authority,actor,peer,native_started,..}=fixture;
    let mut peer=peer.unwrap();let mut world=World180::new(1,2,0);let cancel=CancellationToken::new();
    let server=serve180(&mut peer,&mut world,Fault180::MissingSecondAck,&cancel,native_started,&source,&settings,&journal);
    let (result,(),trace)=tokio::join!(authority.recruit180_public_keys(false,vec!["recruit".into(),"sign".into()]),
        actor.unwrap().run(),server);
    let batch=result.unwrap();assert_eq!(batch.results.len(),1);assert_eq!(batch.results[0].task,"recruit");
    assert_eq!(batch.results[0].kind,crate::free_rewards::Kind::Pending);assert_eq!(batch.results[0].done,1);
    assert_eq!(batch.remaining,vec!["recruit".to_owned(),"sign".to_owned()]);
    assert_eq!(batch.recruit180.len(),1);assert!(batch.recruit180[0].pending());assert!(!batch.recruit180[0].completed());
    assert_eq!(trace.iter().filter(|request|request.command==23201).count(),2);
    let rows=draw_rows(&journal);assert_eq!(rows.len(),2);assert_eq!(rows.iter().filter(|row|row.state=="complete").count(),1);
    assert_eq!(rows.iter().filter(|row|row.terminal.is_none()).count(),1);
}
#[tokio::test]
async fn recruit180_actual_existing_batch_controller_uses_selected_guard_and_native_task_driver() {
    let _entry=crate::tasks::recruit_entry180_fixture::PrivateEntry::enter();
    let fixture=fixture180(json!({"high_times":1,"normal_times":1}),Purpose::Manual).await;
    assert!(!fixture.source.join("unattended.lock").exists());
    let journal=fixture.journal();let accounts=AccountStore::new(fixture.accounts.clone());
    let snapshot=accounts.snapshot().unwrap();let id=snapshot.accounts[0].id.clone();
    let selected=accounts.select_batch(snapshot.revision.as_deref(),&[id]).unwrap();
    let Fixture {root: _root,source,settings,authority,actor,peer,native_started,..}=fixture;
    let (service,admission,http)=authority.recruit180_into_service();
    // Prepared batch admission and native task execution each check policy.
    http.repeat_first_pending_for_fixture(1);
    let controller=crate::batch::Controller::connected_recruit180_fixture(service);
    let run_id=controller.start(crate::batch::Request {accounts:selected,mode:crate::batch::Mode::Tasks,
        concurrency:1,keys:vec!["recruit".into()],admission}).unwrap();
    // All role preflights and inactive constructors have now succeeded.
    // start() prepares one shared original source before any worker is polled;
    // no individual worker races another to create the caretaker lock.
    assert!(source.join("unattended.lock").is_file());
    let mut peer=peer.unwrap();let mut world=World180::new(1,2,0);let cancel=CancellationToken::new();
    let server=serve180(&mut peer,&mut world,Fault180::None,&cancel,native_started,&source,&settings,&journal);
    let monitor=async {
        let snapshot=tokio::time::timeout(Duration::from_secs(70),async {
            loop {let snapshot=controller.snapshot().await;if !snapshot.active {break snapshot;}
                tokio::time::sleep(Duration::from_millis(20)).await;}
        }).await.expect("actual batch controller return");
        assert_eq!(snapshot.rows.len(),1);assert_eq!(snapshot.rows[0].status,crate::batch::Status::Completed,"{}",snapshot.rows[0].detail);
        assert!(snapshot.rows[0].remaining.is_empty());controller.disconnect_all(&run_id).await.unwrap();
    };
    let ((),(),trace)=tokio::join!(monitor,actor.unwrap().run(),server);
    assert_eq!(trace.iter().filter(|request|request.command==23201).count(),2);
    assert_eq!(draw_rows(&journal).len(),2);assert!(source.join("unattended.lock").exists());
    let revision=settings.snapshot().unwrap().revision;
    let(completed,pending)=crate::settings::stonedun::source_initialization_paths(&settings,revision.as_deref()).unwrap();assert!(completed.exists());assert!(!pending.exists());
    let (remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),3);
}
#[tokio::test]
async fn recruit180_actual_existing_login_only_controller_never_runs_daily_or_recruit() {
    let fixture=fixture180(json!({"high_times":1,"normal_times":1}),Purpose::Manual).await;
    assert!(!fixture.source.join("unattended.lock").exists());
    let journal=fixture.journal();let accounts=AccountStore::new(fixture.accounts.clone());
    let snapshot=accounts.snapshot().unwrap();let id=snapshot.accounts[0].id.clone();
    let selected=accounts.select_batch(snapshot.revision.as_deref(),&[id]).unwrap();
    let Fixture {root: _root,source,settings,authority,actor,peer,native_started,..}=fixture;
    let (service,admission,http)=authority.recruit180_into_service();
    let controller=crate::batch::Controller::connected_recruit180_fixture(service);
    let run_id=controller.start(crate::batch::Request {accounts:selected,mode:crate::batch::Mode::LoginOnly,
        concurrency:1,keys:vec![],admission}).unwrap();
    let mut peer=peer.unwrap();let mut world=World180::new(1,2,0);let cancel=CancellationToken::new();
    let server=serve180(&mut peer,&mut world,Fault180::None,&cancel,native_started,&source,&settings,&journal);
    let monitor=async {
        let snapshot=tokio::time::timeout(Duration::from_secs(5),async {
            loop {let snapshot=controller.snapshot().await;if !snapshot.active {break snapshot;}
                tokio::time::sleep(Duration::from_millis(20)).await;}
        }).await.unwrap();
        assert_eq!(snapshot.rows[0].status,crate::batch::Status::Connected);assert!(snapshot.rows[0].results.is_empty());
        controller.disconnect_all(&run_id).await.unwrap();
    };
    let ((),(),trace)=tokio::join!(monitor,actor.unwrap().run(),server);
    assert!(trace.is_empty());assert!(draw_rows(&journal).is_empty());
    let (remaining,requests)=http.completed();assert_eq!(remaining,2);assert!(requests.is_empty());
}
#[test]
fn recruit180_public_metadata_and_raw_reward_entry_remain_disabled() {
    assert!(crate::tasks::ENABLED.contains(&"recruit"));
    assert!(crate::plan(&["recruit".into()]).unwrap().runnable);
    assert!(!crate::tasks::recruit_entry180_fixture::admitted(&["recruit".into()]));
    assert!(crate::tasks::RewardOptions::from_saved("recruit",&json!({"dry_run":false})).is_err());
}


#[tokio::test]
async fn recruit_mixed_actual_configured_cleanup_funding_and_released_slot_keep_exact_total220() {
    let _reset=mixed_payment::install(mixed_payment::split());
    let mut fixture=fixture180(Route::Paid.options(),Purpose::Manual).await;
    let mut world=World180::new(0,0,0);world.capacity=21;world.roster=(1..=21).collect();
    let run=run180(&mut fixture,world,Fault180::None).await;
    assert_lineage180(&run,&[(300,3)]);
    assert_eq!(run.report.spent(),220);assert_eq!(run.report.evidence()["perPoolRoute"][0]["cost"],220);
    assert_eq!(run.trace.iter().filter(|r|r.command==11075).count(),1);
    assert_eq!(run.trace.iter().filter(|r|r.command==11076).count(),1);
    assert_eq!(run.entries.len(),1);assert_eq!(run.entries[0].spent,Some(220));
    let db=Connection::open_with_flags(fixture.journal(),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let (state,raw):(String,String)=db.query_row("SELECT state,before_json FROM recruit_cleanup_attempts_v1",[],
        |row|Ok((row.get(0)?,row.get(1)?))).unwrap();assert_eq!(state,"complete");
    let cleanup:Value=serde_json::from_str(&raw).unwrap();
    let draw:Value=serde_json::from_str(&run.rows[0].before).unwrap();assert_eq!(cleanup["run"],draw["run"]);
    assert!(draw["proposal"]["slotAdmission"].get("ReleasedCleanupSlot").is_some());
    assert!(original_journal(&fixture,&run.rows[0]).recruit_pending().unwrap().is_empty());
}
