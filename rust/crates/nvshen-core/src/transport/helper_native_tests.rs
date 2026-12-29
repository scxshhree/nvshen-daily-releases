//! Authored real Store/Account/Context/Actor/TCP/temporary-SQL tests. UNCOMPILED and UNRUN.
use super::*;
use crate::free_rewards::{Kind,ResultSummary};
#[path="helper_review_native_tests.rs"]
mod review;
#[path="helper_r3_native_tests.rs"]
mod r3;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum HelperFault {None,Idle,MissingAck,DuplicateAck,UnknownCode,MissingCategory,ExtraCategory,FailedPoint,UnselectedOutput,
    MissingReward,ExtraDebit,DebitRefund,LateWallet,LateBag,SourceAfterAck,ForeignRole,DayChange,PartialInput,UnrelatedNotice,EggStart,
    DonationMissing16,DonationShort16,DonationMissing10,DonationAllMissing,DonationWrongCurrency,DonationGuildRefund,
    NaturalMature,NaturalClaim,NaturalRestart,EarlyMature,ResearchWrongItem,ResearchWrongSlot,ResearchPurchase,ResearchSpeedup,SameBidStacks,
    NewRoundMature,ClaimRestartMature,NewRoundEarly,NewRoundWrongEnd,NewRoundWrongItem,NewRoundWrongSlot,NewRoundPurchase,NewRoundSpeedup,
    DonationActualMissing16,DonationActualShort16,DonationActualMissing10,DonationActualAllMissing,DonationActualMissing16ExtraDebit,DonationActualMissing16PointMissing}
struct HelperWorld {rid:u32,guild_id:u32,now:u32,action_now:u32,point_step:u32,egg_reads:u32,research_bid:u32,research_start:Option<Instant>,research_post_clock:bool,wallet:Value,items:Vec<Value>,point:Value,tower:Value,quota:Value,donation:Value,guild:Value,friend:Value,egg:Value,dungeons:Value,writes:u32}
fn helper_item(id:u32,bid:u32,quantity:u32)->Value {
    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["10500"].iter().find(|f|f.name=="item_list").unwrap().fields;
    let mut row=defaults(fields);row["id"]=json!(id);row["base_id"]=json!(bid);row["quantity"]=json!(quantity);row["pos"]=json!(id%90+1);row
}
impl HelperWorld {
    fn new(rid:u32)->Self {
        let mut wallet=ArenaWorld235::new(1).wallet;wallet["lev"]=json!(80);wallet["gold"]=json!(10000);wallet["red_gold"]=json!(0);wallet["coin"]=json!(10000000);
        let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["13300"].iter().find(|field|field.name=="friend_list").unwrap().fields;
        let mut friend=defaults(fields);friend["rid"]=json!(100);friend["srv_id"]=json!("ns_300");friend["is_present"]=json!(0);friend["is_draw"]=json!(1);
        Self {rid,guild_id:3,now:NOW,action_now:NOW,point_step:1,egg_reads:0,research_bid:10601,research_start:None,research_post_clock:false,wallet,items:vec![helper_item(801,10004,2),helper_item(802,10601,2)],writes:0,
            point:json!({"ref_time":0,"camp_type":0,"list":[{"id":1,"price":0,"gain":100,"num":0,"max":3},{"id":2,"price":20,"gain":200,"num":0,"max":3},{"id":3,"price":50,"gain":500,"num":0,"max":3}]}),
            tower:json!({"result":1,"msg":"","max_tower":100,"count":0,"buy_count":0,"award_list":[]}),
            quota:json!({"fid":1001,"max_id":1001,"count":0,"buy_count":0,"ref_time":0,"buff_lev":0,"buff_end_time":0,"info":[{"boss_id":10011,"hp":1000}],"combat_info":[]}),
            donation:json!({"donate_list":[],"boxes":[],"donate_exp":0,"day_send_num":0,"day_recv_num":0}),
            guild:json!({"gid":3,"gsrv_id":"ns_300","exp":100,"day_exp":100,"lev":5}),
            friend:json!({"present_count":1,"draw_count":1,"draw_all":20,"friend_list":[friend]}),
            egg:json!({"sprite_hatchs":[{"id":1,"is_open":1,"state":2,"do_id":10601,"all_end_time":NOW-1}],"info":[]}),
            dungeons:json!({"list":[{"type":1,"day_num":2},{"type":4,"day_num":2},{"type":2,"day_num":2},{"type":3,"day_num":2},{"type":5,"day_num":2},{"type":6,"day_num":0}],"pass_list":[]})}
    }
    fn role(&self,fault:HelperFault)->Value {json!({"rid":if self.writes>0&&fault==HelperFault::ForeignRole{self.rid+1}else{self.rid},"srv_id":"ns_300","name":"Fixture","lev":80,"vip_lev":13,"gid":self.guild_id,"gsrv_id":if self.guild_id==0{""}else{"ns_300"}})}
    fn award(&mut self,bid:u32,amount:u32,fault:HelperFault) {
        if fault==HelperFault::MissingReward {return;}
        let key=match bid {1=>Some("coin"),14=>Some("friend_point"),10=>Some("guild"),22=>Some("hero_exp"),_=>None};
        if let Some(key)=key {self.wallet[key]=json!(self.wallet[key].as_u64().unwrap()+u64::from(amount));}
        else if bid==16 {self.guild["exp"]=json!(self.guild["exp"].as_u64().unwrap()+u64::from(amount));}
        else if let Some(row)=self.items.iter_mut().find(|r|r["base_id"]==bid) {row["quantity"]=json!(row["quantity"].as_u64().unwrap()+u64::from(amount));}
        else {self.items.push(helper_item(1000+bid,bid,amount));}
    }
    fn execute(&mut self,values:&Value,fault:HelperFault)->Value {
        self.writes+=1;let args=values["args"].as_array().unwrap();assert_eq!(args.len(),13);
        assert_eq!(args.iter().map(|row|row["key"].as_str().unwrap()).collect::<Vec<_>>(),crate::helper::KEYS);
        if fault==HelperFault::Idle {return json!({"results":vec![json!({"code":1,"item_list":[]});11]});}
        let value=|index:usize|args[index]["val"].as_u64().unwrap() as u32;
        let mut results=vec![json!({"code":1,"item_list":[]});11];let mut gold=0u32;
        let mut award=|world:&mut Self,index:usize,bid:u32,num:u32| {
            if index==4&&(fault==HelperFault::DonationAllMissing||bid==16&&fault==HelperFault::DonationMissing16||bid==10&&fault==HelperFault::DonationMissing10) {return;}
            let num=if index==4&&bid==16&&fault==HelperFault::DonationShort16{49}else{num};
            let bid=if index==4&&bid==16&&fault==HelperFault::DonationWrongCurrency{22}else{bid};
            let missing=index==4&&(matches!(fault,HelperFault::DonationActualAllMissing)
                ||bid==16&&matches!(fault,HelperFault::DonationActualMissing16|HelperFault::DonationActualMissing16ExtraDebit|HelperFault::DonationActualMissing16PointMissing)
                ||bid==10&&fault==HelperFault::DonationActualMissing10)
                ||index==1&&fault==HelperFault::DonationActualMissing16PointMissing;
            if !missing {world.award(bid,if index==4&&bid==16&&fault==HelperFault::DonationActualShort16{49}else{num},fault);}
            results[index]["item_list"].as_array_mut().unwrap().push(json!({"item_bid":bid,"item_num":num}));
        };
        if value(0)>0 {self.friend["present_count"]=json!(0);self.friend["draw_count"]=json!(0);self.friend["friend_list"][0]["is_present"]=json!(1);self.friend["friend_list"][0]["is_draw"]=json!(2);award(self,0,14,2);}
        for index in 1..=3usize {if value(index)>0&&fault!=HelperFault::FailedPoint {
            let row=&mut self.point["list"][index-1];let used=row["num"].as_u64().unwrap()as u32;let count=self.point_step.min(row["max"].as_u64().unwrap()as u32-used);
            row["num"]=json!(used+count);let gain=row["gain"].as_u64().unwrap()as u32;gold+=count*row["price"].as_u64().unwrap()as u32;if count>0{award(self,1,1,count*gain);}
        }}
        if value(4)>0 {self.tower["buy_count"]=json!(1);award(self,2,10004,1);gold+=20;}
        if value(5)>0&&self.guild_id>0 {self.quota["buy_count"]=json!(1);award(self,3,10004,1);gold+=20;}
        if value(6)>0&&self.guild_id>0 {self.donation["donate_list"]=json!([{"type":1,"num":1}]);self.wallet["coin"]=json!(self.wallet["coin"].as_u64().unwrap()-20000);award(self,4,10,100);award(self,4,16,50);}
        if value(7)>0 {
            if matches!(fault,HelperFault::NewRoundMature|HelperFault::ClaimRestartMature|HelperFault::NewRoundEarly|HelperFault::NewRoundWrongEnd|HelperFault::NewRoundWrongItem|HelperFault::NewRoundWrongSlot|HelperFault::NewRoundPurchase|HelperFault::NewRoundSpeedup) {
                if fault==HelperFault::ClaimRestartMature {award(self,5,111001,1);}
                let rules:Value=serde_json::from_str(include_str!("../../../../data/helper-research-rules.json")).unwrap();let duration=rules["eggs"][self.research_bid.to_string()]["durationSeconds"].as_u64().unwrap()as u32;
                self.egg["sprite_hatchs"][0]=json!({"id":1,"is_open":1,"state":1,"do_id":self.research_bid,"all_end_time":self.action_now+duration});
                let egg=self.items.iter_mut().find(|row|row["base_id"]==self.research_bid).unwrap();egg["quantity"]=json!(egg["quantity"].as_u64().unwrap()-1);
                self.research_start=Some(Instant::now());
            }else if matches!(fault,HelperFault::NaturalMature|HelperFault::EarlyMature|HelperFault::ResearchWrongItem|HelperFault::ResearchWrongSlot|HelperFault::ResearchPurchase|HelperFault::ResearchSpeedup) {
                self.egg["sprite_hatchs"][0]["state"]=json!(2);
                if fault==HelperFault::ResearchWrongItem{self.egg["sprite_hatchs"][0]["do_id"]=json!(10602);}
                if fault==HelperFault::ResearchWrongSlot{self.egg["sprite_hatchs"][0]["id"]=json!(4);}
                if fault==HelperFault::ResearchPurchase{self.egg["info"]=json!([{"item_bid":10601,"buy_num":1}]);}
                if fault==HelperFault::ResearchSpeedup{self.egg["sprite_hatchs"][0]["all_end_time"]=json!(self.action_now-1);}
            }else if matches!(fault,HelperFault::EggStart|HelperFault::NaturalRestart) {
                if fault==HelperFault::NaturalRestart{award(self,5,111001,1);}
                self.egg["sprite_hatchs"][0]=json!({"id":1,"is_open":1,"state":1,"do_id":10601,"all_end_time":self.action_now+5});
                let egg=self.items.iter_mut().find(|row|row["base_id"]==10601).unwrap();egg["quantity"]=json!(1);
            }else {self.egg["sprite_hatchs"][0]=json!({"id":1,"is_open":1,"state":0,"do_id":0,"all_end_time":0});award(self,5,111001,1);}
        }
        for index in 0..5usize {if value(index+8)>0 {
            let used=self.dungeons["list"][index]["day_num"].as_u64().unwrap()as u32;let count=value(index+8).min(9-used);self.dungeons["list"][index]["day_num"]=json!(used+count);
            for ordinal in used+1..=used+count {if ordinal>2 {gold+=if index==4{100}else{50};}}
            if count==0{continue;}
            match index {
                0=>{award(self,6,1,100000*count);award(self,6,10001,10*count);},
                1=>award(self,7,22,50000*count),
                2=>{if fault==HelperFault::SameBidStacks{award(self,8,29903,5*count);award(self,8,29903,5*count);}else{award(self,8,29903,10*count);}award(self,8,29904,2*count);},
                3=>award(self,9,72001,4*count),
                4=>award(self,10,10450,60*count),_=>unreachable!(),
            }
        }}
        if self.guild_id==0 {if value(5)>0{results[3]["code"]=json!(2);}if value(6)>0{results[4]["code"]=json!(0);}}
        if fault==HelperFault::FailedPoint {results[1]["code"]=json!(0);}
        if fault==HelperFault::UnknownCode {results[1]["code"]=json!(3);}
        if fault==HelperFault::UnselectedOutput {results[0]["item_list"]=json!([{"item_bid":14,"item_num":2}]);}
        if fault==HelperFault::MissingCategory {results.pop();}
        if fault==HelperFault::ExtraCategory {results.push(json!({"code":1,"item_list":[]}));}
        if matches!(fault,HelperFault::ExtraDebit|HelperFault::DonationActualMissing16ExtraDebit) {gold+=1;}
        self.wallet["gold"]=json!(self.wallet["gold"].as_u64().unwrap()-u64::from(gold));
        if fault==HelperFault::DayChange {self.now+=86400;}
        json!({"results":results})
    }
}
#[derive(Default)]
struct HelperTrace {commands:Vec<u16>,writes:Vec<Value>,partial:Vec<(u16,usize,usize)>,responses:Vec<(u16,Duration)>,research_start:Option<(u32,u32)>}
async fn helper_peer(peer:&mut TcpStream,world:&mut HelperWorld,fault:HelperFault,started:Instant,source:&Path)->HelperTrace {
    let mut trace=HelperTrace::default();
    loop {
        let mut header=[0;4];if tokio::time::timeout(Duration::from_secs(95),peer.read_exact(&mut header)).await.expect("original90s helper watchdog").is_err(){break;}
        let size=u32::from_be_bytes(header)as usize;assert!((2..16*1024*1024).contains(&size));let mut body=vec![0;size];let mut filled=0usize;
        while filled<size {match peer.read(&mut body[filled..]).await {Ok(0)|Err(_)=>{if filled>=2 {trace.partial.push((u16::from_be_bytes(body[..2].try_into().unwrap()),filled,size));}return trace;},Ok(count)=>filled+=count}}
        let command=u16::from_be_bytes(body[..2].try_into().unwrap());if command==1197 {continue;}let received_at=Instant::now();
        let request=Request111 {command,body:body[2..].to_vec(),complete:true,signature:needs_signature(command)};let values=decoded(&request);trace.commands.push(command);
        let mut bytes=match command {
            1199=>{
                if world.writes>0&&world.research_start.is_some()&&!world.research_post_clock {
                    world.research_post_clock=true;
                    if matches!(fault,HelperFault::NewRoundMature|HelperFault::ClaimRestartMature) {
                        let end=world.egg["sprite_hatchs"][0]["all_end_time"].as_u64().unwrap()as u32;let target=end.saturating_sub(4);
                        let due=started+Duration::from_secs(u64::from(target.saturating_sub(world.now)));
                        if due>Instant::now() {tokio::time::sleep_until(due).await;}
                    }
                }frame(1199,json!({"time":world.now+started.elapsed().as_secs()as u32}))
            },
            10300=>{let mut bytes=frame(10301,world.role(fault));bytes.extend(frame(10302,world.wallet.clone()));
                if world.writes>0&&fault==HelperFault::LateWallet {bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":world.wallet["gold"].as_u64().unwrap()-1}]})));}
                if world.writes>0&&fault==HelperFault::LateBag {let mut item=world.items[0].clone();item["quantity"]=json!(99);let protocol=Codec::bundled().unwrap();let fields=&protocol.schema.recv["10512"].iter().find(|f|f.name=="item_list").unwrap().fields;let mut row=defaults(fields);for f in fields {if let Some(v)=item.get(&f.name){row[&f.name]=v.clone();}}row["storage"]=json!(1);bytes.extend(frame(10512,json!({"item_list":[row]})));}bytes},
            23606=>frame(23606,world.point.clone()),11320=>frame(11320,world.tower.clone()),21300=>frame(21300,world.quota.clone()),
            13523=>frame(13523,world.donation.clone()),13518=>frame(13518,world.guild.clone()),13300=>frame(13300,world.friend.clone()),
            26500=>{
                world.egg_reads+=1;
                if world.writes>0&&world.research_start.is_some() {
                    let end=world.egg["sprite_hatchs"][0]["all_end_time"].as_u64().unwrap()as u32;let due=started+Duration::from_secs(u64::from(end.saturating_sub(world.now)));
                    if matches!(fault,HelperFault::NewRoundMature|HelperFault::ClaimRestartMature)&&due>Instant::now() {tokio::time::sleep_until(due).await;}
                    world.egg["sprite_hatchs"][0]["state"]=json!(2);
                    if fault==HelperFault::NewRoundWrongEnd {world.egg["sprite_hatchs"][0]["all_end_time"]=json!(world.action_now.saturating_sub(1));}
                    if fault==HelperFault::NewRoundWrongItem {world.egg["sprite_hatchs"][0]["do_id"]=json!(10603);}
                    if fault==HelperFault::NewRoundWrongSlot {world.egg["sprite_hatchs"][0]["id"]=json!(4);}
                    if fault==HelperFault::NewRoundPurchase {world.egg["info"]=json!([{"item_bid":world.research_bid,"buy_num":1}]);}
                    if fault==HelperFault::NewRoundSpeedup {world.egg["sprite_hatchs"][0]["all_end_time"]=json!(world.action_now+1);}
                }
                if world.writes==0&&world.egg_reads==1&&matches!(fault,HelperFault::NaturalMature|HelperFault::NaturalClaim|HelperFault::NaturalRestart|HelperFault::EarlyMature|HelperFault::ResearchWrongItem|HelperFault::ResearchWrongSlot|HelperFault::ResearchPurchase|HelperFault::ResearchSpeedup) {
                    let now=world.now+started.elapsed().as_secs()as u32;
                    world.egg["sprite_hatchs"][0]=json!({"id":1,"is_open":1,"state":1,"do_id":10601,"all_end_time":now+if fault==HelperFault::EarlyMature{30}else{3}});
                }frame(26500,world.egg.clone())
            },13030=>frame(13030,world.dungeons.clone()),
            10500=>frame(10500,json!({"volume":100,"open_times":0,"item_list":world.items})),
            10980=>{trace.writes.push(values.clone());
                if matches!(fault,HelperFault::NaturalMature|HelperFault::NaturalClaim|HelperFault::NaturalRestart|HelperFault::ResearchWrongItem|HelperFault::ResearchWrongSlot|HelperFault::ResearchPurchase|HelperFault::ResearchSpeedup) {
                    let end=world.egg["sprite_hatchs"][0]["all_end_time"].as_u64().unwrap()as u32;
                    let now=world.now+started.elapsed().as_secs()as u32;
                    if end>now {tokio::time::sleep(Duration::from_secs(u64::from(end-now))).await;}
                }
                world.action_now=world.now+started.elapsed().as_secs()as u32;
                let reply=world.execute(&values,fault);
                if world.research_start.is_some() {trace.research_start=Some((world.action_now,world.egg["sprite_hatchs"][0]["all_end_time"].as_u64().unwrap()as u32));
                    if matches!(fault,HelperFault::NewRoundMature|HelperFault::ClaimRestartMature) {
                        #[cfg(all(test,windows))]eprintln!("[helper-research-peer] point=before-original-ack-delay bid={} command={} elapsed_us={}",world.research_bid,command,received_at.elapsed().as_micros());
                        tokio::time::sleep(Duration::from_millis(5200)).await;
                        #[cfg(all(test,windows))]eprintln!("[helper-research-peer] point=after-original-ack-delay bid={} command={} elapsed_us={}",world.research_bid,command,received_at.elapsed().as_micros());
                    }
                }
                if fault==HelperFault::SourceAfterAck {equal_replace(&source.join("task_params.json"));}
                if fault==HelperFault::MissingAck {continue;}
                let mut bytes=frame(10980,reply);if fault==HelperFault::DuplicateAck {bytes.extend(bytes.clone());}
                if fault==HelperFault::DebitRefund {bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":world.wallet["gold"].as_u64().unwrap()-1}]})));bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":world.wallet["gold"]}]})));}
                if fault==HelperFault::DonationGuildRefund {
                    bytes.extend(frame(13518,world.guild.clone()));let mut dipped=world.guild.clone();dipped["exp"]=json!(world.guild["exp"].as_u64().unwrap()-1);bytes.extend(frame(13518,dipped));bytes.extend(frame(13518,world.guild.clone()));
                }
                if fault==HelperFault::UnrelatedNotice {bytes.extend(frame(12741,json!({"msg":"helper retained unrelated notice"})));}bytes},
            _=>panic!("unowned helper peer command {command}"),
        };
        if fault==HelperFault::PartialInput&&command==23606 {bytes.extend([0,0,0]);}
        if peer.write_all(&bytes).await.is_err(){
            if command==10980&&matches!(fault,HelperFault::NewRoundMature|HelperFault::ClaimRestartMature){#[cfg(all(test,windows))]eprintln!("[helper-research-peer] point=original-response-write-error bid={} command={} elapsed_us={}",world.research_bid,command,received_at.elapsed().as_micros());}
            break;
        }
        if command==10980&&matches!(fault,HelperFault::NewRoundMature|HelperFault::ClaimRestartMature){#[cfg(all(test,windows))]eprintln!("[helper-research-peer] point=original-response-written bid={} command={} elapsed_us={}",world.research_bid,command,received_at.elapsed().as_micros());}
        trace.responses.push((command,received_at.elapsed()));
    }trace
}
struct HelperRun {result:Result<ResultSummary,String>,trace:HelperTrace,root:tempfile::TempDir,source:PathBuf,settings:Store}
#[inline(never)]
fn run_helper_fixture(fixture:Fixture,world:HelperWorld,fault:HelperFault)->std::pin::Pin<Box<dyn std::future::Future<Output=HelperRun>>> {Box::pin(run_helper_fixture_inner(fixture,world,fault))}
async fn run_helper_fixture_inner(fixture:Fixture,mut world:HelperWorld,fault:HelperFault)->HelperRun {
    let Fixture{root,source,settings,accounts:_,authority,actor,peer,native_started}=fixture;let(service,execution,_http)=authority.arena315_into_service().await;let mut peer=peer.unwrap();
    let rid=world.rid;
    let work=async {
        assert!(service.run_tasks(vec!["helper".into()],7,rid,"ns_300".into(),execution.reward_admission().clone()).await.is_err());
        let result=service.run_admitted_tasks(vec!["helper".into()],7,rid,"ns_300".into(),execution).await.map(|mut batch|{assert_eq!(batch.results.len(),1);assert_eq!(batch.results[0].task,"helper");batch.results.remove(0)});service.disconnect().await;result
    };
    let(result,(),trace)=tokio::join!(Box::pin(work),actor.unwrap().run(),Box::pin(helper_peer(&mut peer,&mut world,fault,native_started,&source)));
    HelperRun {result,trace,root,source,settings}
}
fn helper_rows(path:&Path)->Vec<Value> {
    if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='helper_attempts_v1')",[],|row|row.get(0)).unwrap();if !present{return vec![];}
    let mut statement=db.prepare("SELECT record_json FROM helper_attempts_v1 ORDER BY rowid").unwrap();statement.query_map([],|r|r.get::<_,String>(0)).unwrap().map(|r|serde_json::from_str(&r.unwrap()).unwrap()).collect()
}

fn helper_local_workspace(root:&Path, options:Option<Value>, limit:u32)->(Store,AccountStore) {
    let settings=Store::new(root.join("settings.protected"));
    let mut saved=settings.create_local_workspace(None).unwrap();
    if let Some(options)=options {
        let reset=crate::helper::KEYS.into_iter().map(|key| {
            let value=if key.contains("sweep") {json!(0)}else{json!(false)};
            (key.to_owned(),value)
        }).collect();
        saved=settings.save_task(saved.revision.as_deref(),"helper",Value::Object(reset)).unwrap();
        saved=settings.save_task(saved.revision.as_deref(),"helper",options).unwrap();
    }
    let mut care=saved.care;
    care["spending"]["reserve"]=json!(0);
    care["spending"]["day_limit"]=json!(limit);
    care["spending"]["categories"]["other"]=json!(limit);
    settings.save_care(saved.revision.as_deref(),None,care).unwrap();
    let accounts=AccountStore::new(root.join("accounts.protected"));
    for name in ["helper-local-original","helper-local-alias"] {
        let mut new=NewAccount::temporary(name.into(),"synthetic-password".into(),Channel::Gjx);
        new.binding=Some(Binding {rid:7,server_id:"ns_300".into(),name:"Fixture".into()});
        accounts.add(accounts.snapshot().unwrap().revision.as_deref(),new).unwrap();
    }
    (settings,accounts)
}

#[inline(never)]
fn run_helper_local<'a>(
    root:&'a Path,accounts:&'a AccountStore,execution:ExecutionAdmission,
    account:&'a str,epoch:u32,fault:HelperFault,
)->std::pin::Pin<Box<dyn std::future::Future<Output=(Result<crate::tasks::Batch,String>,HelperTrace)>+'a>> {
    Box::pin(async move {
        let saved=accounts.snapshot().unwrap();
        let id=&saved.accounts.iter().find(|row|row.account==account).unwrap().id;
        let guard=accounts.select_batch(saved.revision.as_deref(),std::slice::from_ref(id))
            .unwrap().guard_for(id).unwrap().unwrap();
        let (session,mut actor,mut peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(7,epoch).await;
        actor.heartbeat_interval=Duration::from_secs(600);
        let native=actor.native_clock.as_ref().unwrap();
        let started=native.sampled_at_for_test();
        let clock=native.observation(session.scope_nonce()).unwrap();
        let role=crate::login::gateway::Role {rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
        let authority=Authority::selected_account274(&root.join("leases"),session,scope,clock,
            Constraints::role_day(),execution,guard,Purpose::Manual,role,account).await;
        let (service,execution,http)=authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(2);
        let source=root.join("legacy");
        let mut world=HelperWorld::new(7);world.now=epoch;world.action_now=epoch;
        let actor=tokio::spawn(actor.run());
        let peer=tokio::spawn(async move{helper_peer(&mut peer,&mut world,fault,started,&source).await});
        let result=service.run_prepared_tasks(vec!["helper".into()],7,7,"ns_300".into(),execution).await;
        service.disconnect().await;
        actor.await.unwrap();
        (result,peer.await.unwrap())
    })
}

fn helper_local_execution(root:&Path,settings:&Store)->ExecutionAdmission {
    let saved=settings.snapshot().unwrap();
    ExecutionAdmission::load(settings,saved.revision.as_deref(),&root.join("free-rewards-v1.sqlite3")).unwrap()
}

#[tokio::test]
async fn helper_native_workspace_saved_point_spending_and_unknown_across_alias_reopen() {
    for fault in [HelperFault::None,HelperFault::MissingAck] {
        let root=tempfile::tempdir().unwrap();
        let options=json!({"dj_1":true,"dj_2":true,"dj_3":false,"tower_sweep":0,"dry_run":false});
        let (settings,accounts)=helper_local_workspace(root.path(),Some(options.clone()),100);
        let protected=root.path().join("settings.protected");
        let account_file=root.path().join("accounts.protected");
        let old_settings=fs::read(&protected).unwrap();
        let old_accounts=fs::read(&account_file).unwrap();
        let (result,trace)=run_helper_local(root.path(),&accounts,helper_local_execution(root.path(),&settings),
            "helper-local-original",NOW,fault).await;
        let batch=result.unwrap();let row=&batch.results[0];
        let unknown=fault==HelperFault::MissingAck;
        assert_eq!(row.kind,if unknown {Kind::Pending}else{Kind::Completed},"{}",row.detail);
        assert_eq!(row.done,usize::from(!unknown));
        assert!(batch.history_error.is_none());
        assert_eq!(trace.writes.len(),1);
        let selected=trace.writes[0]["args"].as_array().unwrap().iter()
            .filter_map(|row|(row["val"]==1).then(||row["key"].as_str().unwrap())).collect::<Vec<_>>();
        assert_eq!(selected,["dj_1","dj_2"]);
        let source=root.path().join("legacy");
        let path=source.join("diamond_spending.sqlite3");
        let receipt=helper_rows(&path).pop().unwrap();
        for (key,value) in options.as_object().unwrap() {assert_eq!(&receipt["before"]["options"][key],value);}
        let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        if unknown {
            assert_ne!(receipt["state"],"complete");
            assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries WHERE state='pending'",[],|row|row.get(0)).unwrap(),1);
            drop(db);
            let original=fs::read(&path).unwrap();
            let (retry,trace)=run_helper_local(root.path(),&accounts,helper_local_execution(root.path(),&settings),
                "helper-local-alias",NOW+86400,HelperFault::None).await;
            assert_eq!(retry.unwrap().results[0].kind,Kind::Pending);
            assert!(trace.commands.is_empty());
            assert_eq!(fs::read(&path).unwrap(),original);
        }else{
            assert_eq!(receipt["state"],"complete");
            assert_eq!(receipt["known"]["facts"]["diamondSpent"],20);
            assert_eq!(db.query_row::<u32,_,_>("SELECT spent FROM entries WHERE state='confirmed'",[],|row|row.get(0)).unwrap(),20);
        }
        assert_eq!(fs::read(&protected).unwrap(),old_settings);
        assert_eq!(fs::read(&account_file).unwrap(),old_accounts);
        assert!(!source.join("task_params.json").exists());
    }
}

#[tokio::test]
async fn helper_native_workspace_without_a_saved_plan_or_budget_sends_no_mutation() {
    for options in [None,Some(json!({"dj_2":true,"dry_run":false}))] {
        let root=tempfile::tempdir().unwrap();
        let preview=options.is_none();
        let (settings,accounts)=helper_local_workspace(root.path(),options,0);
        assert_eq!(settings.snapshot().unwrap().params["helper"]["dry_run"],preview);
        let (result,trace)=run_helper_local(root.path(),&accounts,helper_local_execution(root.path(),&settings),
            "helper-local-original",NOW,HelperFault::None).await;
        let row=result.unwrap().results.remove(0);
        assert_eq!(row.kind,if preview {Kind::Skipped}else{Kind::Failed},"{}",row.detail);
        assert!(trace.writes.is_empty());
        if preview {assert!(trace.commands.is_empty());}
        assert!(helper_rows(&root.path().join("legacy/diamond_spending.sqlite3")).is_empty());
    }
}

#[tokio::test]
async fn helper_native_workspace_refuses_missing_or_replaced_original_lock() {
    for replace in [false,true] {
        let root=tempfile::tempdir().unwrap();
        let (settings,accounts)=helper_local_workspace(root.path(),Some(json!({"dj_1":true,"dry_run":false})),0);
        let execution=helper_local_execution(root.path(),&settings);
        let lock=root.path().join("legacy/unattended.lock");
        let retained=root.path().join("original.lock");
        fs::rename(&lock,&retained).unwrap();
        if replace {fs::write(&lock,b"").unwrap();}
        let (result,trace)=run_helper_local(root.path(),&accounts,execution,
            "helper-local-original",NOW,HelperFault::None).await;
        assert!(result.is_err(),"{result:?}");
        assert!(trace.commands.is_empty());
        assert!(!root.path().join("legacy/diamond_spending.sqlite3").exists());
        assert_eq!(lock.exists(),replace);
        assert_eq!(fs::read(retained).unwrap(),b"");
    }
}

pub(crate) async fn helper_unknown_donor(rid:u32)->(tempfile::TempDir,PathBuf) {
    let run=run_helper_fixture(helper_fixture(json!({"dj_1":1}),rid,None,NOW).await,HelperWorld::new(rid),HelperFault::MissingAck).await;
    assert_eq!(run.result.unwrap().kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);let path=run.source.join("diamond_spending.sqlite3");assert_eq!(helper_rows(&path).len(),1);(run.root,path)
}
pub(crate) fn copy_real_pending_table(from:&Path,to:&Path,table:&str) {
    use rusqlite::OptionalExtension;
    assert!(["helper_attempts_v1","bossrealm_attempts_v1","endless2_attempts_v1"].contains(&table));assert_ne!(from,to);
    let source=Connection::open_with_flags(from,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();assert_eq!(source.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|r|r.get(0)).unwrap(),0);
    let sql:String=source.query_row("SELECT sql FROM sqlite_master WHERE name=?",[table],|r|r.get(0)).unwrap();let entries:String=source.query_row("SELECT sql FROM sqlite_master WHERE name='entries'",[],|r|r.get(0)).unwrap();
    let mut query=source.prepare(&format!("SELECT rowid,id,identity,role_key,record_json FROM {table} ORDER BY rowid")).unwrap();let rows=query.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert!(!rows.is_empty());
    let mut target=Connection::open(to).unwrap();let tx=target.transaction().unwrap();let existing:Option<String>=tx.query_row("SELECT sql FROM sqlite_master WHERE name='entries'",[],|r|r.get(0)).optional().unwrap();if let Some(existing)=existing {assert_eq!(existing,entries);}else{tx.execute_batch(&entries).unwrap();}
    tx.execute_batch(&sql).unwrap();for row in rows {tx.execute(&format!("INSERT INTO {table}(rowid,id,identity,role_key,record_json) VALUES (?,?,?,?,?)"),rusqlite::params![row.0,row.1,row.2,row.3,row.4]).unwrap();}tx.commit().unwrap();
}
#[tokio::test]
async fn helper_all_thirteen_options_and_eleven_families_use_original_saved_service_actor_and_one_wire() {
    for key in crate::helper::KEYS {
        let options=json!({key:1,"future":{"false":false,"zero":0,"empty":[]}});let f=helper_fixture(options.clone(),7,None,NOW).await;
        let protected=fs::read(f.root.path().join("settings.protected")).unwrap();let raw=fs::read(f.source.join("task_params.json")).unwrap();
        let run=run_helper_fixture(f,HelperWorld::new(7),HelperFault::None).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{key}: {result:#?}");assert_eq!(result.done,1);
        assert_eq!(run.trace.writes.len(),1);let rows=helper_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["before"]["options"],options);
        assert_eq!(fs::read(run.root.path().join("settings.protected")).unwrap(),protected);assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),raw);
    }
}
#[tokio::test]
async fn helper_combined_saved_thirteen_options_account_all_native_cost_categories_and_count_productive_groups() {
    let options=Value::Object(crate::helper::KEYS.iter().map(|key|((*key).into(),json!(1))).collect());let run=run_helper_fixture(helper_fixture(options,7,None,NOW).await,HelperWorld::new(7),HelperFault::None).await;
    let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{result:#?}");assert_eq!(result.done,11);assert_eq!(run.trace.writes.len(),1);
    let rows=helper_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["known"]["facts"]["diamondSpent"],410);assert_eq!(rows[0]["known"]["facts"]["coinSpent"],20000);
    let db=Connection::open_with_flags(run.source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries WHERE state='confirmed'",[],|r|r.get(0)).unwrap(),3);
}
#[tokio::test]
async fn helper_preview_and_all_off_keep_original_zero_game_io_no_journal_and_distinct_kinds() {
    for (options,kind) in [(json!({"dry_run":true}),Kind::Skipped),(json!({"dj_1":false}),Kind::Ready)] {
        let run=run_helper_fixture(helper_fixture(options,7,None,NOW).await,HelperWorld::new(7),HelperFault::None).await;
        assert_eq!(run.result.unwrap().kind,kind);assert!(run.trace.commands.is_empty());assert!(!run.source.join("diamond_spending.sqlite3").exists());
    }
}
#[tokio::test]
async fn helper_default_empty_saved_row_keeps_original_ten_groups_and_native_empty_report_is_ready_zero() {
    let run=run_helper_fixture(helper_fixture(json!({}),7,None,NOW).await,HelperWorld::new(7),HelperFault::None).await;
    let result=run.result.unwrap();assert_eq!(result.kind,Kind::Completed,"{result:#?}");assert_eq!(result.done,10);assert_eq!(run.trace.writes.len(),1);
    let args=run.trace.writes[0]["args"].as_array().unwrap();for index in [2,3,5]{assert_eq!(args[index]["val"],0);}
    let idle=run_helper_fixture(helper_fixture(json!({"dj_1":1}),7,None,NOW).await,HelperWorld::new(7),HelperFault::Idle).await;let result=idle.result.unwrap();assert_eq!(result.kind,Kind::Ready);assert_eq!(result.done,0);assert_eq!(idle.trace.writes.len(),1);assert_eq!(helper_rows(&idle.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");
}
#[tokio::test]
async fn helper_no_guild_preserves_native_failed_groups_and_other_delivery_without_querying_unrelated_closed_panels() {
    let mut world=HelperWorld::new(7);world.guild_id=0;
    let run=run_helper_fixture(helper_fixture(json!({"dj_1":1,"guild_dun_sweep":1,"guild_donate":1}),7,None,NOW).await,world,HelperFault::None).await;
    let result=run.result.unwrap();assert_eq!(result.kind,Kind::Failed,"{result:#?}");assert_eq!(result.done,1);assert_eq!(run.trace.writes.len(),1);
    for command in [21300,13518,13523]{assert!(!run.trace.commands.contains(&command));}assert_eq!(helper_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");
}
#[tokio::test]
async fn helper_complete_failed_group_keeps_other_independently_delivered_categories_without_retry() {
    let run=run_helper_fixture(helper_fixture(json!({"fp_switch":1,"dj_1":1}),7,None,NOW).await,HelperWorld::new(7),HelperFault::FailedPoint).await;
    let result=run.result.unwrap();assert_eq!(result.kind,Kind::Failed);assert_eq!(result.done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(helper_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");
}
#[tokio::test]
async fn helper_missing_duplicate_unknown_malformed_ack_or_missing_delivery_preserve_original_unknown_attempt() {
    for fault in [HelperFault::MissingAck,HelperFault::DuplicateAck,HelperFault::UnknownCode,HelperFault::MissingCategory,HelperFault::ExtraCategory,HelperFault::UnselectedOutput,HelperFault::MissingReward,HelperFault::ExtraDebit,HelperFault::DebitRefund,HelperFault::LateWallet,HelperFault::LateBag,HelperFault::SourceAfterAck,HelperFault::ForeignRole,HelperFault::DayChange] {
        let run=run_helper_fixture(helper_fixture(json!({"dj_1":1}),7,None,NOW).await,HelperWorld::new(7),fault).await;
        let result=run.result.unwrap();assert_eq!(result.kind,Kind::Pending,"{fault:?}: {result:#?}");assert_eq!(result.done,0);assert_eq!(run.trace.writes.len(),1);let rows=helper_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");
    }
}
#[tokio::test]
async fn helper_original_unknown_blocks_same_role_alias_next_day_source_switch_and_updater() {
    let run=run_helper_fixture(helper_fixture(json!({"dj_1":1}),7,None,NOW).await,HelperWorld::new(7),HelperFault::MissingAck).await;assert_eq!(run.result.unwrap().kind,Kind::Pending);
    let path=run.source.join("diamond_spending.sqlite3");let before=fs::read(&path).unwrap();let id=crate::spending::identity("other-account","obug",7,"ns_300").unwrap();let journal=crate::economic::Journal::for_role(&path,&id,7,"ns_300").unwrap();assert!(journal.helper_pending().unwrap());
    assert_eq!(journal.check_admission(crate::economic::Domain::Donation),Err(crate::economic::Error::Pending));assert!(run.settings.guildboss_replacement_guard().is_err());
    let next=run.root.path().join("next");fs::create_dir(&next).unwrap();fs::write(next.join("task_params.json"),b"{}").unwrap();assert!(run.settings.import_folder(run.settings.snapshot().unwrap().revision.as_deref(),&next).is_err());
    let f=helper_fixture(json!({"dj_1":1}),7,Some(run.source.clone()),NOW+86400).await;let replay=run_helper_fixture(f,HelperWorld::new(7),HelperFault::None).await;assert_eq!(replay.result.unwrap().kind,Kind::Pending);assert!(replay.trace.commands.is_empty());assert_eq!(fs::read(path).unwrap(),before);
}
#[tokio::test]
async fn helper_original_partial_input_refuses_before_one_mutation_and_retains_unrelated_notice_after_success() {
    let bad=run_helper_fixture(helper_fixture(json!({"dj_1":1}),7,None,NOW).await,HelperWorld::new(7),HelperFault::PartialInput).await;assert_eq!(bad.result.unwrap().kind,Kind::Failed);assert!(bad.trace.writes.is_empty());
    let good=run_helper_fixture(helper_fixture(json!({"dj_1":1}),7,None,NOW).await,HelperWorld::new(7),HelperFault::UnrelatedNotice).await;assert_eq!(good.result.unwrap().kind,Kind::Completed);assert_eq!(good.trace.writes.len(),1);
}
#[tokio::test]
async fn helper_egg_start_consumes_exact_original_one_egg_without_purchase_acceleration_or_productive_count() {
    let mut world=HelperWorld::new(7);world.egg["sprite_hatchs"][0]=json!({"id":1,"is_open":1,"state":0,"do_id":0,"all_end_time":0});
    let run=run_helper_fixture(helper_fixture(json!({"egg_switch":1}),7,None,NOW).await,world,HelperFault::EggStart).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Ready,"{result:#?}");assert_eq!(result.done,0);assert_eq!(run.trace.writes.len(),1);
    assert_eq!(helper_rows(&run.source.join("diamond_spending.sqlite3"))[0]["known"]["facts"]["eggsStarted"]["10601"],1);
}
#[tokio::test]
async fn helper_cancel_before_handed_is_definitely_unsent_but_cancel_after_ack_retains_pending() {
    for point in ["handed-sql","after-ack"] {
        let f=helper_fixture(json!({"dj_1":1}),7,None,NOW).await;
        crate::transport::helper_native::set_test_hook(point,Box::new(|cancel|cancel.cancel()));
        let run=run_helper_fixture(f,HelperWorld::new(7),HelperFault::None).await;let result=run.result.unwrap();let rows=helper_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);
        if point=="handed-sql" {assert_eq!(result.kind,Kind::Failed);assert!(run.trace.writes.is_empty());assert_eq!(rows[0]["state"],"not_sent");}
        else {assert_eq!(result.kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows[0]["state"],"ack");}
        assert_eq!(result.done,0);
    }
}
#[tokio::test]
async fn helper_distinct_roles_run_on_shared_original_journal_without_borrowing_each_others_owner() {
    let first=helper_fixture(json!({"dj_1":1}),7,None,NOW).await;let source=first.source.clone();
    let ledger=crate::spending::Gate::new(&source.join("diamond_spending.sqlite3"),"recruit71",Channel::Gjx.id(),7,"ns_300",crate::spending::Policy::default()).unwrap();
    let empty=ledger.summary(i64::from(NOW)).unwrap();assert_eq!(empty.pending,0);assert_eq!(empty.spent,0);assert_eq!(empty.income,0);
    let db=Connection::open(source.join("diamond_spending.sqlite3")).unwrap();db.execute_batch("CREATE TABLE original_marker(value TEXT);INSERT INTO original_marker VALUES('retained original');").unwrap();drop(db);
    let second=helper_fixture(json!({"dj_1":1}),8,Some(source.clone()),NOW).await;
    let (a,b)=tokio::join!(run_helper_fixture(first,HelperWorld::new(7),HelperFault::None),run_helper_fixture(second,HelperWorld::new(8),HelperFault::None));
    eprintln!("[helper-shared-original-results] first={:?}; second={:?}; first_commands={:?}; second_commands={:?}; first_writes={:?}; second_writes={:?}",a.result,b.result,a.trace.commands,b.trace.commands,a.trace.writes,b.trace.writes);
    assert_eq!(a.result.unwrap().kind,Kind::Completed);assert_eq!(b.result.unwrap().kind,Kind::Completed);assert_eq!(a.trace.writes.len(),1);assert_eq!(b.trace.writes.len(),1);
    let rows=helper_rows(&source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),2);assert!(rows.iter().all(|row|row["state"]=="complete"));assert_ne!(rows[0]["before"]["identity"],rows[1]["before"]["identity"]);
    let db=Connection::open_with_flags(source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row::<String,_,_>("SELECT value FROM original_marker",[],|row|row.get(0)).unwrap(),"retained original");
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM original_marker",[],|row|row.get(0)).unwrap(),1);
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap(),0);
}
#[tokio::test]
async fn helper_invalid_saved_inputs_fail_original_service_before_native_clock_or_mutation() {
    for options in [json!({"dj_1":"true"}),json!({"dj_2":2}),json!({"tower_sweep":true}),json!({"guild_donate":3}),json!({"dungeon_sweep_5":11}),json!({"dry_run":0})] {
        let expected=crate::helper::Options::from_saved(Some(&options)).unwrap_err();
        let run=run_helper_fixture(helper_fixture(options,7,None,NOW).await,HelperWorld::new(7),HelperFault::None).await;
        assert_eq!(run.result.unwrap_err(),expected);assert!(run.trace.commands.is_empty());assert!(!run.source.join("diamond_spending.sqlite3").exists());
    }
}
#[tokio::test]
async fn helper_late_original_source_physical_replacement_at_socket_keeps_wire_unknown_without_sending() {
    let f=helper_fixture(json!({"dj_1":1}),7,None,NOW).await;let source=f.source.clone();let path=source.join("task_params.json");let bytes=fs::read(&path).unwrap();
    crate::transport::helper_native::set_test_hook("socket-before-lock",Box::new(move |_|equal_replace(&path)));
    let run=run_helper_fixture(f,HelperWorld::new(7),HelperFault::None).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Pending);assert_eq!(result.done,0);assert!(run.trace.writes.is_empty());
    assert_eq!(fs::read(source.join("task_params.json")).unwrap(),bytes);let rows=helper_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"wire_entered");assert!(run.settings.guildboss_replacement_guard().is_err());
}
#[tokio::test]
async fn helper_actual_waiting_socket_immediate_connection_rechecks_late_same_role_unknown_after_lock() {
    let donor=run_helper_fixture(helper_fixture(json!({"dj_1":1}),7,None,NOW).await,HelperWorld::new(7),HelperFault::MissingAck).await;assert_eq!(donor.result.unwrap().kind,Kind::Pending);
    let db=Connection::open_with_flags(donor.source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let original:(String,String,String,String)=db.query_row("SELECT id,identity,role_key,record_json FROM helper_attempts_v1",[],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?))).unwrap();drop(db);
    let f=helper_fixture(json!({"dj_1":1}),7,None,NOW).await;let target=f.source.join("diamond_spending.sqlite3");
    crate::transport::helper_native::set_test_hook("socket-before-lock",Box::new(move |_| {
        let db=Connection::open(target).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();
        std::thread::spawn(move || {std::thread::sleep(Duration::from_millis(120));db.execute("INSERT INTO helper_attempts_v1 VALUES (?,?,?,?)",rusqlite::params![original.0,original.1,original.2,original.3]).unwrap();db.execute_batch("COMMIT").unwrap();});
    }));
    let run=run_helper_fixture(f,HelperWorld::new(7),HelperFault::None).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Pending);assert!(run.trace.writes.is_empty());assert_eq!(result.done,0);
    assert_eq!(helper_rows(&run.source.join("diamond_spending.sqlite3")).len(),2);assert!(run.settings.guildboss_replacement_guard().is_err());
}
async fn helper_fixture(options:Value,rid:u32,shared:Option<PathBuf>,epoch:u32)->Fixture {
    helper_fixture_guild(options,rid,shared,epoch,0).await
}
async fn helper_fixture_guild(options:Value,rid:u32,shared:Option<PathBuf>,epoch:u32,guild:u32)->Fixture {
    let root=tempfile::tempdir().unwrap();let source=shared.unwrap_or_else(||root.path().join("legacy"));
    if !source.exists() {fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"helper":options})).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();}
    let settings=Store::new(root.path().join("settings.protected"));let saved=settings.import_folder(None,&source).unwrap();
    let mut care=saved.care;care["spending"]["reserve"]=json!(0);care["spending"]["day_limit"]=json!(10000);for key in ["other","tower","guildboss"] {care["spending"]["categories"][key]=json!(10000);}
    settings.save_care(saved.revision.as_deref(),None,care).unwrap();
    let directory=root.path().join("accounts");fs::create_dir(&directory).unwrap();let accounts=directory.join("accounts.protected");let account_store=AccountStore::new(accounts.clone());
    let mut new=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);new.binding=Some(Binding {rid,server_id:"ns_300".into(),name:"Fixture".into()});let account=account_store.add(None,new).unwrap();
    let id=&account.accounts[0].id;let guard=account_store.select_batch(account.revision.as_deref(),std::slice::from_ref(id)).unwrap().guard_for(id).unwrap().unwrap();
    let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let(session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor_guild23(rid,"ns_300",epoch,guild).await;actor.heartbeat_interval=Duration::from_secs(600);let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();
    let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();let role=crate::login::gateway::Role {rid,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    Fixture {root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}

#[path="helper_current_boundary_tests.rs"]
pub(crate) mod current_boundary;

#[path="helper_blackshop_current_tests.rs"]
pub(crate) mod current_cross;
#[path="helper_guildsecret_dp_tests.rs"]
pub(crate) mod current_guildsecret;
