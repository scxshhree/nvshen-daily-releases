//! Real saved Store/AccountGuard/LoginService/Actor/TCP/SQLite definitions.
//! No fabricated StageScope, Permit, DailyStep or completed Summary.
use super::*;
use crate::free_rewards::Kind;
use crate::receipts::festivalclaim::test_hooks;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Fault{None,MissingAck,MissingHolidayClaimAck,Reject,DuplicateAck,NoState,NoCredit,GoldDip,ForeignRole,PartialReply,AbsentGeneric,CatalogTimeout,Bag1DropReturn,Bag3DropReturn,Bag4DropReturn,Bag5DropReturn,HolidayDropReturn,VolumeDropReturn,New10512Reward,RepeatedFullBag,EvictedHolidayBaseline,CrossWindow10504,CrossWindow10505,SameWindow10504,SameWindow10505,MissingGiftAck,IdleCrossWindow10504,IdleCrossWindow10505,FinalCollectionGoldTail,FinalCollectionBenignTail}
struct Reset;impl Drop for Reset{fn drop(&mut self){test_hooks::reset();}}
fn native(command:u16,values:Value)->Value{
    fn fill(fields:&[crate::codec::Field],values:&Value)->Value{let mut out=serde_json::Map::new();for field in fields{
        let value=values.get(&field.name);out.insert(field.name.clone(),if field.kind=="array"{Value::Array(value.and_then(Value::as_array).map(|rows|rows.iter().map(|row|fill(&field.fields,row)).collect()).unwrap_or_default())}else{value.cloned().unwrap_or_else(||if field.kind=="string"{json!("")}else{json!(0)})});}Value::Object(out)}
    fill(&Codec::bundled().unwrap().schema.recv[&command.to_string()],&values)
}
fn item(command:u16,id:u32,bid:u32,count:u32)->Value{let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv[&command.to_string()].iter().find(|field|field.name=="item_list").unwrap().fields;
    let mut value=defaults(fields);value["id"]=json!(id);value["base_id"]=json!(bid);value["quantity"]=json!(count);value["bind"]=json!(1);value["pos"]=json!(id);value}
fn event(bid:u32,panel:u32,cli:u32,camp:u32)->Value{let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["16601"].iter().find(|field|field.name=="holiday_list").unwrap().fields;
    let mut row=defaults(fields);row["bid"]=json!(bid);row["camp_id"]=json!(camp);row["panel_type"]=json!(panel);row["cli_type"]=json!(cli);row["remain_sec"]=json!(3600);row}
struct World{expected_empty_partial:Option<u16>,tag:&'static str,events:Vec<Value>,pages:std::collections::BTreeMap<u16,Value>,wallet:Value,role:Value,bags:std::collections::BTreeMap<u16,Vec<Value>>,awards:std::collections::BTreeMap<u32,u64>,used:bool,now:u32,writes:usize,reward_storage:u16,window_cut:bool,late_supplement:Option<(u16,Vec<Value>)>}
impl World{
    fn new(tag:&'static str,rid:u32,now:u32)->Self{
        let mut out=Self{expected_empty_partial:None,tag,events:vec![],pages:Default::default(),wallet:native(10302,json!({"lev":80,"gold":10000,"red_gold":100,"coin":20000,"energy":100,"energy_max":50000})),role:native(10301,json!({"rid":rid,"srv_id":"ns_300","name":"Fixture","lev":80})),bags:std::collections::BTreeMap::from([(10500,vec![]),(10501,vec![]),(10502,vec![]),(10503,vec![])]),awards:std::collections::BTreeMap::from([(3,5)]),used:false,now,writes:0,reward_storage:10500,window_cut:false,late_supplement:None};
        let star=json!({"star":5,"free_itemid":3,"free_num":5,"free_state":1,"buy_state":1,"chagerid":400,"own_award_list":[]});
        let first=json!({"gift_id":1,"end_time":now+3600,"reward_list":[{"reward_id":1,"state":1,"item_list":[{"item_bid":3,"item_num":5}]}]});
        let rules:Value=serde_json::from_str(include_str!("../../../../data/festivalclaim-native-rules.json")).unwrap();
        let(bid,panel,cli,camp,query,page)=match tag{
            "generic"=>(991027,16,1,7,16603,json!({"bid":991027,"cli_type":1,"finish":1,"aim_list":[{"aim":0,"status":1,"item_list":[{"bid":3,"num":5}]}]})),
            "starup"=>(990155,155,1,7,29200,json!({"end_time":now+3600,"choose_partner_bid":7,"choose_partner_star":5,"islock":1,"award_list":[star]})),
            "fixed"=>(990159,159,1,7,29211,json!({"end_time":now+3600,"partner_bid":7,"award_list":[star]})),
            "monday"=>(993107,1,621,7,30116,json!({"end_time":3600,"reward_list":[{"state":1,"item_list":[{"item_id":3,"item_num":5}]},{"state":0,"item_list":[]},{"state":2,"item_list":[]}]})),
            "myth"=>(993103,1,546,7,29391,json!({"gift_list":[first]})),
            "honor"=>(993109,1,551,7,29398,first),"victory"=>(993108,1,550,7,29396,first),
            "diy"=>(990168,168,1,7,29366,json!({"end_time":now+3600,"state":1,"selected_id":1,"gift_list":[{"gift_id":1,"item_bid":3,"item_num":5}]})),
            "selfselect"=>{out.awards=std::collections::BTreeMap::from([(3,200)]);(990161,161,1,7,29301,json!({"end_time":now+3600,"gift_list":[{"charge_id":0,"limit_buy":1,"buy_times":0,"slot_list":[]}]}))},
            "theme"|"theme-gift"=>{out.pages.insert(30400,native(30400,json!({"end_time":now+3600})));out.pages.insert(30416,native(30416,json!({"gift_list":[{"id":0,"price":0,"cnt":0,"limit":1,"name":"free","rewards":[{"item_id":3,"num":5}]}]})));(997013,1,630,7,30401,json!({"partner_star":5,"award_list":[star]}))},
            "festival"=>{let config=rules["festival"]["quests"].as_object().unwrap().values().find(|row|row["award"]==json!([[3,100]])).unwrap();let camp=config["camp_id"].as_u64().unwrap()as u32;let id=config["id"].as_u64().unwrap()as u32;out.awards=std::collections::BTreeMap::from([(3,100)]);(93018,102,55,camp,24810,json!({"camp_id":camp,"quest_list":[{"id":id,"finish":1,"end_time":now+3600,"finish_time":0,"progress":[]}]}))},
            "idle"=>{out.events=vec![];out.pages.insert(13017,native(13017,json!({"hook_time":600,"list":[{"bid":3,"num":5}]})));return out;},
            "readonly30300"=>(93208,149,40,7,30300,json!({"camp_id":7,"start_time":now-100,"end_time":now+3600})),"readonly29363"=>(997031,167,55,7,29363,json!({"bid":997031,"end_time":3600,"exchange_list":[]})),
            "pyramid"=>{out.awards=crate::pyramid::Rules::bundled().unwrap().rewards(260137,6).unwrap();(993105,207,55,260137,30111,json!({"end_time":3600,"cnt":0,"list":[]}))},
            "battlepass"=>{let(group,config)=rules["passes"]["diamondUnlocks"]["holiday"].as_object().unwrap().iter().next().unwrap();let mut rewards=config["rewards"].as_object().unwrap().iter().collect::<Vec<_>>();rewards.sort_by_key(|(key,_)|key.parse::<u32>().unwrap());
                let(target,selected)=rewards[0];out.awards.clear();for pair in selected["items"].as_array().unwrap(){let total=out.awards.entry(pair[0].as_u64().unwrap()as u32).or_default();*total+=pair[1].as_u64().unwrap();}
                (993059,1,544,group.parse().unwrap(),29331,json!({"end_time":3600,"group_id":group.parse::<u32>().unwrap(),"activity":selected["need"],"junior_status":1,"senior_status":0,
                    "reward_list":rewards.iter().map(|(id,_)|json!({"reward_id":id.parse::<u32>().unwrap(),"status1":u8::from(id.as_str()!=target.as_str()),"status2":0})).collect::<Vec<_>>()}))},
            _=>panic!("unknown native fixture route {tag}"),
        };
        let mut advertised=event(bid,panel,cli,camp);
        if tag=="festival"{advertised["title"]=json!("Fixture Festival");}
        out.events.push(advertised);out.pages.insert(query,native(query,page));out
    }
    fn award(&mut self){let labels=crate::pyramid::Rules::bundled().unwrap().asset_labels;for(bid,count)in self.awards.clone(){if let Some(label)=labels.get(&bid){self.wallet[label]=json!(self.wallet[label].as_u64().unwrap()+count);}else{
        let bag=self.bags.get_mut(&self.reward_storage).unwrap();if let Some(row)=bag.iter_mut().find(|row|row["base_id"]==bid){row["quantity"]=json!(row["quantity"].as_u64().unwrap()+count);}else{bag.push(item(self.reward_storage,100+bag.len()as u32,bid,count as u32));}}}}
    fn apply(&mut self,command:u16,values:&Value,fault:Fault){self.writes+=1;if fault!=Fault::NoState{
        let query=match command{16604=>16603,29204=>29200,29212=>29211,30117=>30116,29392=>29391,29399=>29398,29397=>29396,29368=>29366,29302|29303=>29301,30402=>30401,30417=>30416,24812=>24810,13018=>13017,30112=>30111,29333=>29331,_=>panic!("unexpected activity write")};
        let page=self.pages.get_mut(&query).unwrap();match command{
            16604=>page["aim_list"][0]["status"]=json!(2),29204|29212|30402=>page["award_list"][0]["free_state"]=json!(2),30117=>page["reward_list"][0]["state"]=json!(2),
            29392=>page["gift_list"][0]["reward_list"][0]["state"]=json!(2),29399|29397=>page["reward_list"][0]["state"]=json!(2),29368=>page["state"]=json!(2),
            29302=>{let gift=(values["gift_id"].as_u64().unwrap()-1)as usize;let slots=page["gift_list"][gift]["slot_list"].as_array_mut().unwrap();let value=json!({"slot_id":values["slot_id"],"item_id":values["item_id"],"num":values["num"]});
                if let Some(row)=slots.iter_mut().find(|row|row["slot_id"]==values["slot_id"]){*row=value;}else{slots.push(value);}slots.sort_by_key(|row|row["slot_id"].as_u64());},
            29303=>page["gift_list"][0]["buy_times"]=json!(1),30417=>page["gift_list"][0]["cnt"]=json!(1),24812=>page["quest_list"][0]["finish"]=json!(2),
            13018=>{page["hook_time"]=json!(0);page["list"]=json!([]);},30112=>{page["cnt"]=json!(1);page["list"]=json!([{"id":6}]);},
            29333=>page["reward_list"].as_array_mut().unwrap().iter_mut().find(|row|row["reward_id"]==values["reward_id"]).unwrap()["status1"]=json!(1),_=>{},
        }}
        if command!=29302&&fault!=Fault::NoCredit{self.award();}self.used=true;
    }
}
#[derive(Default)]struct Trace{commands:Vec<u16>,writes:Vec<(u16,Value)>,partial:Vec<u16>,final_collection_tails:Vec<Vec<u16>>}
#[path = "lobby_middle_native_tests.rs"]
pub(in crate::transport) mod lobby_middle;

async fn peer_loop(peer:&mut TcpStream,world:&mut World,fault:Fault,started:Instant)->Trace{
    let mut trace=Trace::default();loop{
        let mut head=[0;4];if tokio::time::timeout(Duration::from_secs(150),peer.read_exact(&mut head)).await.expect("native composite fixture watchdog").is_err(){break;}
        let length=u32::from_be_bytes(head)as usize;assert!((2..16*1024*1024).contains(&length));let mut bytes=vec![0;length];let mut have=0;
        while have<length{match peer.read(&mut bytes[have..]).await{Ok(0)|Err(_)=>break,Ok(count)=>have+=count,}}
        if have<2{
            if let Some(expected)=world.expected_empty_partial {
                // A no-body 14101 frame is only six bytes. Its real partial
                // write has the full length header and ONE opcode byte, so
                // it cannot be decoded as a complete command. Compare every
                // received TCP byte with the selected attempt's exact prefix;
                // record only the partial attempt, never a complete write.
                let body=Codec::bundled().unwrap().encode(expected,&json!({})).unwrap();
                assert!(body.is_empty());let full=crate::codec::frame(expected,&body).unwrap();
                let mut received=head.to_vec();received.extend_from_slice(&bytes[..have]);
                assert_eq!(received,full[..full.len()-1]);trace.partial.push(expected);
            }
            break;
        }let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if have<length{trace.partial.push(command);break;}if command==1197{continue;}
        let values=decoded(&Request111{command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)});trace.commands.push(command);
        if post_credit_clock::peer_step(peer,world,command,&values,started,trace.commands.len()).await{continue;}
        let mutation=matches!(command,16604|29204|29212|30117|29392|29399|29397|29368|29302|29303|30402|30417|24812|13018|30112|29333);
        if world.used&&matches!(fault,Fault::IdleCrossWindow10504|Fault::IdleCrossWindow10505)&&!world.window_cut&&command==13017{
            let selected=if fault==Fault::IdleCrossWindow10504{10500}else{10501};world.window_cut=true;
            world.late_supplement=Some((if selected==10500{10504}else{10505},world.bags[&selected].clone()));
            let mut bytes=frame(13017,world.pages[&13017].clone());bytes.extend(frame(selected,json!({"volume":1000,"open_times":0,"item_list":[]})));
            bytes.extend(frame(1199,json!({"time":world.now+started.elapsed().as_secs()as u32})));bytes.extend(frame(10924,json!({"act_list":[]})));
            peer.write_all(&bytes).await.unwrap();continue;
        }
        if world.used&&matches!(fault,Fault::CrossWindow10504|Fault::CrossWindow10505)&&!world.window_cut&&command==16603{
            let selected=if fault==Fault::CrossWindow10504{10500}else{10501};
            {world.window_cut=true;world.late_supplement=Some((if selected==10500{10504}else{10505},world.bags[&selected].clone()));
                let mut bytes=frame(command,world.pages[&command].clone());
                bytes.extend(frame(selected,json!({"volume":1000,"open_times":0,"item_list":[]})));
                bytes.extend(frame(1199,json!({"time":world.now+started.elapsed().as_secs()as u32})));bytes.extend(frame(10924,json!({"act_list":[]})));
                peer.write_all(&bytes).await.unwrap();continue;
            }
        }
        // A separate real subsequent request is proof that the prior Actor
        // read already completed its original quiet window.
        let deliver_late=match fault{Fault::IdleCrossWindow10504=>command==10501,Fault::IdleCrossWindow10505=>command==10500,_=>true};
        if deliver_late{if let Some((supplement,items))=world.late_supplement.take(){let bytes=frame(supplement,json!({"item_list":items}));peer.write_all(&bytes).await.unwrap();}}
        if matches!(fault,Fault::SameWindow10504|Fault::SameWindow10505)&&command==if fault==Fault::SameWindow10504{10500}else{10501}{
            let supplement=if command==10500{10504}else{10505};let mut bytes=frame(command,json!({"volume":1000,"open_times":0,"item_list":[]}));bytes.extend(frame(supplement,json!({"item_list":world.bags[&command]})));peer.write_all(&bytes).await.unwrap();continue;
        }
        let mut reply=if mutation{
            trace.writes.push((command,values.clone()));if fault==Fault::MissingAck||fault==Fault::MissingHolidayClaimAck&&command==16604||fault==Fault::MissingGiftAck&&command==30417{world.writes+=1;continue;}
            if fault==Fault::Reject{native(command,json!({"code":0,"flag":0,"gift_id":values["gift_id"],"msg":"rejected"}))}else{world.apply(command,&values,fault);native(command,json!({"code":1,"flag":1,"gift_id":values["gift_id"],"msg":"accepted"}))}
        }else{match command{
            10945=>{trace.writes.push((10945,values.clone()));if fault==Fault::MissingAck{continue;}native(10945,json!({"code":1,"msg":"accepted"}))},
            14100=>native(14100,json!({"day":7+u32::from(world.used),"status":u8::from(world.used)})),
            14101=>{trace.writes.push((14101,values.clone()));if fault==Fault::MissingAck{continue;}world.used=true;native(14101,json!({"code":1,"day":8,"status":1}))},
            1199=>native(1199,json!({"time":world.now+started.elapsed().as_secs()as u32})),
            16601 if fault==Fault::CatalogTimeout=>continue,
            16601=>native(16601,json!({"holiday_list":world.events})),
            16602=>native(16602,json!({"holiday_list":world.events.iter().map(|row|json!({"bid":row["bid"],"can_get_num":1})).collect::<Vec<_>>()})),
            16605=>native(16605,json!({"status":[{"bid":993105,"code":1,"end_time":world.now+3600}]})),
            10300=>{let mut bytes=if world.tag=="battlepass"{Vec::new()}else{frame(10301,world.role.clone())};bytes.extend(frame(10302,world.wallet.clone()));
                if world.used&&fault==Fault::FinalCollectionGoldTail{bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":9999}]})));bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":world.wallet["gold"]}]})));trace.final_collection_tails.push(vec![10301,10302,10305,10305]);}
                if world.used&&fault==Fault::FinalCollectionBenignTail{bytes.extend(frame(10924,json!({"act_list":[]})));trace.final_collection_tails.push(vec![10301,10302,10924]);}
                if peer.write_all(&bytes).await.is_err(){break;}continue;},
            10500 if world.bags[&10500].len()>128=>{
                let mut bytes=frame(10500,native(10500,json!({"volume":1000,"open_times":0,"item_list":[]})));
                for row in &world.bags[&10500]{bytes.extend(frame(10504,native(10504,json!({"item_list":[row]}))));}
                if peer.write_all(&bytes).await.is_err(){break;}continue;
            },
            10500..=10503=>native(command,json!({"volume":1000,"open_times":0,"item_list":world.bags[&command]})),
            10924=>native(10924,json!({"act_list":[{"id":621,"status":1}]})),
            16603 if fault==Fault::AbsentGeneric=>continue,
            query=>world.pages.get(&query).unwrap_or_else(||panic!("unexpected {query} in {}",world.tag)).clone(),
        }};
        if mutation&&fault==Fault::Reject{reply[if command==29333{"flag"}else{"code"}]=json!(0);}
        if mutation&&command==24812{reply["id"]=values["id"].clone();}
        let mut bytes=frame(command,reply);
        if mutation&&fault==Fault::DuplicateAck{bytes.extend(bytes.clone());}
        if mutation{
            let dropped=match fault{Fault::Bag1DropReturn=>Some(10500),Fault::Bag3DropReturn=>Some(10501),Fault::Bag4DropReturn=>Some(10502),Fault::Bag5DropReturn=>Some(10503),_=>None};
            if let Some(command)=dropped{
                bytes.extend(frame(command,json!({"volume":1000,"open_times":0,"item_list":[]})));
                bytes.extend(frame(command,json!({"volume":1000,"open_times":0,"item_list":world.bags[&command]})));
            }
            if fault==Fault::HolidayDropReturn{
                bytes.extend(frame(10350,json!({"holiday_assets":[]})));
                bytes.extend(frame(10350,json!({"holiday_assets":[{"id":700001,"val":100}]})));
            }
            if fault==Fault::VolumeDropReturn{
                bytes.extend(frame(10500,json!({"volume":999,"open_times":0,"item_list":world.bags[&10500]})));
                bytes.extend(frame(10500,json!({"volume":1000,"open_times":0,"item_list":world.bags[&10500]})));
            }
            if fault==Fault::New10512Reward{
                let storage=match world.reward_storage{10500=>1,10501=>3,10502=>4,10503=>5,_=>panic!("unknown reward storage")};
                let pushed=world.bags[&world.reward_storage].iter().map(|item|{let mut row=item.clone();row["storage"]=json!(storage);row}).collect::<Vec<_>>();
                bytes.extend(frame(10512,native(10512,json!({"item_list":pushed}))));
            }
            if fault==Fault::RepeatedFullBag{for _ in 0..2{bytes.extend(frame(10500,json!({"volume":1000,"open_times":0,"item_list":world.bags[&10500]})));}}
        }

        if mutation&&fault==Fault::GoldDip{bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":9999}]})));bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":world.wallet["gold"]}]})));}
        if mutation&&fault==Fault::ForeignRole{let mut role=world.role.clone();role["rid"]=json!(99);bytes.extend(frame(10301,role));}
        if !mutation&&command==16603&&fault==Fault::PartialReply{let _=peer.write_all(&bytes[..bytes.len()-1]).await;continue;}
        if peer.write_all(&bytes).await.is_err(){break;}
    }trace
}
fn params(tag:&str,dry:bool)->Value{json!({"arena":options235(0),"festivalclaim":{"dry_run":dry,"do_festival":tag=="festival","do_holiday":!matches!(tag,"festival"|"idle"|"none"),"do_hook":tag=="idle","unknown":{"false":false,"zero":0,"empty":[]}},
    "festival":{"max_claim":60,"allow_closed":false,"dry_run":!dry},"actclaim":{"free_pyramid":true,"self_select_choices":{"1":{"1":[3,100],"2":[3,100]}},"unknown":[]},"hangji":{"idle_headroom":0},"starup":{"do":false,"opaque":0},"ts":{"opaque":false}})}
async fn fixture(params:Value,rid:u32,now:u32,shared:Option<(PathBuf,PathBuf)>)->Fixture{
    fixture_as(params,rid,now,shared,"recruit71").await
}
async fn fixture_as(params:Value,rid:u32,now:u32,shared:Option<(PathBuf,PathBuf)>,account:&str)->Fixture{fixture_as_named(params,rid,now,shared,account,"legacy").await}
async fn fixture_as_named(params:Value,rid:u32,now:u32,shared:Option<(PathBuf,PathBuf)>,account:&str,source_name:&str)->Fixture{
    let root=if source_name=="legacy"{tempfile::tempdir().unwrap()}else{tempfile::Builder::new().prefix("公会 秘境 % ").tempdir().unwrap()};let(source,free)=shared.unwrap_or_else(||(root.path().join(source_name),root.path().join("free-rewards-v1.sqlite3")));
    if !source.exists(){fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&params).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();}
    let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();
    let folder=root.path().join("accounts");fs::create_dir(&folder).unwrap();let accounts=folder.join("accounts.protected");let store=AccountStore::new(accounts.clone());
    let mut original=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);original.binding=Some(Binding{rid,server_id:"ns_300".into(),name:"Fixture".into()});let mut saved=store.add(None,original).unwrap();
    if account!="recruit71"{let mut row=NewAccount::temporary(account.into(),"synthetic-alias-password".into(),Channel::Gjx);row.binding=Some(Binding{rid,server_id:"ns_300".into(),name:"Fixture".into()});saved=store.add(saved.revision.as_deref(),row).unwrap();}let id=saved.accounts.last().unwrap().id.clone();
    let guard=store.select_batch(saved.revision.as_deref(),std::slice::from_ref(&id)).unwrap().guard_for(&id).unwrap().unwrap();let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&free).unwrap();
    let(session,mut actor,mut peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,now).await;actor.heartbeat_interval=Duration::from_secs(600);
    // Match the actual login's complete asset frame through this same TCP peer.
    let login_assets=World::new("generic",rid,now).wallet;
    let mut login=frame(10302,login_assets);
    login.extend(frame(10350,json!({"holiday_assets":[{"id":700001,"val":100}]})));
    peer.write_all(&login).await.unwrap();
    let input=actor.stonedun_reads.input_counter();
    for expected in [10302,10350]{
        let packet=stonedun_native_read::read_observed_packet(&mut actor.stream,&mut actor.buffer,&actor.codec,&mut actor.sequence,&input).await.unwrap();
        assert_eq!(packet.command,expected);actor.remember(packet).unwrap();
    }
    let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role=crate::login::gateway::Role{rid,server_id:"ns_300".into(),name:"Fixture".into(),level:80};let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    let authority=if account=="recruit71"{authority}else{authority.festivalclaim_fixture_account(&root.path().join("leases"),account).await};
    Fixture{root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}
const LOCAL_PLAY_ACCOUNTS: [&str; 2] = ["play-local-primary", "play-local-alias"];

fn save_local_play(settings: &Store, accounts: &AccountStore, task: &str, options: Value) {
    let initial = settings.create_local_workspace(None).unwrap();
    settings.save_task(initial.revision.as_deref(), task, options).unwrap();
    let mut revision = None;
    for name in LOCAL_PLAY_ACCOUNTS {
        let mut row = NewAccount::temporary(name.into(), "synthetic-password".into(), Channel::Gjx);
        row.binding = Some(Binding { rid: 7, server_id: "ns_300".into(), name: "Fixture".into() });
        revision = accounts.add(revision.as_deref(), row).unwrap().revision;
    }
}

fn local_play_workspace(task: &str, options: Value) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let settings = Store::new(root.path().join("settings.protected"));
    let accounts = AccountStore::new(root.path().join("accounts.protected"));
    save_local_play(&settings, &accounts, task, options);
    root
}

async fn local_play_context(root: &Path, account: &str, now: u32)
    -> (Authority, Actor, TcpStream, Instant)
{
    local_play_context_for(root, account, now, true).await
}

async fn local_play_context_for(root: &Path, account: &str, now: u32, dungeon_lobby: bool)
    -> (Authority, Actor, TcpStream, Instant)
{
    local_play_context_from(root, account, now, dungeon_lobby, "settings.protected", "accounts.protected").await
}

async fn local_play_context_from(
    root: &Path, account: &str, now: u32, dungeon_lobby: bool, settings_leaf: &str, accounts_leaf: &str,
) -> (Authority, Actor, TcpStream, Instant) {
    let settings = Store::new(root.join(settings_leaf));
    let revision = settings.snapshot().unwrap().revision;
    let accounts = AccountStore::new(root.join(accounts_leaf));
    let library = accounts.snapshot().unwrap();
    let id = library.accounts.iter().find(|row| row.account == account).unwrap().id.clone();
    let selected = accounts.select_batch(library.revision.as_deref(), std::slice::from_ref(&id)).unwrap();
    let guard = selected.guard_for(&id).unwrap().unwrap();
    let execution = ExecutionAdmission::load(&settings, revision.as_deref(), &root.join("free-rewards-v1.sqlite3")).unwrap();
    let execution = if dungeon_lobby { execution.for_daily_dungeon_lobby() } else { execution };
    let (session, mut actor, mut peer, scope, _) =
        crate::transport::close_diagnostic_tests::seeded_actor274(7, now).await;
    actor.heartbeat_interval = Duration::from_secs(600);
    peer.write_all(&frame(10350, json!({"holiday_assets":[{"id":700001,"val":100}]})))
        .await.unwrap();
    let input = actor.stonedun_reads.input_counter();
    let holiday = stonedun_native_read::read_observed_packet(
        &mut actor.stream, &mut actor.buffer, &actor.codec, &mut actor.sequence, &input,
    ).await.unwrap();
    assert_eq!(holiday.command, 10350);
    actor.remember(holiday).unwrap();
    let started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
    let clock = actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role = crate::login::gateway::Role { rid: 7, server_id: "ns_300".into(), name: "Fixture".into(), level: 80 };
    let authority = Authority::selected_account274(&root.join("leases"), session, scope, clock,
        Constraints::role_day(), execution, guard, Purpose::Manual, role, account).await;
    (authority, actor, peer, started)
}

struct Run{batch:Result<crate::tasks::Batch,String>,trace:Trace,root:tempfile::TempDir,source:PathBuf,free:PathBuf,settings:Store}
#[inline(never)]
fn public(fixture:Fixture,mut world:World,fault:Fault)->std::pin::Pin<Box<dyn std::future::Future<Output=Run>>>{Box::pin(async move{
    let mut fixture=fixture;
    if fault==Fault::EvictedHolidayBaseline{
        // The original eviction case must exercise real cache eviction even
        // when a fresh cached native clock avoids a new1199 request.
        let actor=fixture.actor.as_mut().unwrap();let peer=fixture.peer.as_mut().unwrap();
        let mut evict=Vec::new();for _ in 0..150{evict.extend(frame(10924,json!({"act_list":[]})));}
        peer.write_all(&evict).await.unwrap();let input=actor.stonedun_reads.input_counter();
        for _ in 0..150{
            let packet=stonedun_native_read::read_observed_packet(&mut actor.stream,&mut actor.buffer,&actor.codec,&mut actor.sequence,&input).await.unwrap();
            assert_eq!(packet.command,10924);actor.remember(packet).unwrap();
        }
        assert!(!actor.cache.iter().any(|packet|packet.command==10350));
        let retained=actor.pass_read.festivalclaim_holiday(actor.session_nonce,actor.sequence).unwrap();
        assert!(retained.iter().any(|packet|packet.command==10350));
    }

    let _entry=crate::tasks::recruit_entry180_fixture::FestivalclaimEntry::enter();let _reset=Reset;
    let Fixture{root,source,accounts:_,settings,authority,actor,peer,native_started}=fixture;let(service,execution,http)=authority.arena315_into_service().await;let free=execution.reward_admission().journal_path.clone();let mut peer=peer.unwrap();let rid=world.role["rid"].as_u64().unwrap()as u32;
    let queued=async{assert!(service.run_tasks(vec!["festivalclaim".into()],7,rid,"ns_300".into(),execution.reward_admission().clone()).await.is_err());let batch=service.run_admitted_tasks(vec!["festivalclaim".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;batch};
    let(batch,(),trace)=tokio::join!(queued,actor.unwrap().run(),peer_loop(&mut peer,&mut world,fault,native_started));
    match &batch{Ok(batch)=>for row in &batch.results{eprintln!("[festivalclaim-native-result] tag={} task={} kind={:?} done={} detail={}",world.tag,row.task,row.kind,row.done,row.detail);},Err(reason)=>eprintln!("[festivalclaim-native-result] tag={} batch_error={}",world.tag,reason)}
    assert_eq!(http.completed().0,0);Run{batch,trace,root,source,free,settings}
})}
fn rows(path:&Path)->Vec<(String,String,String)>{if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let table:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='free_reward_receipts')",[],|row|row.get(0)).unwrap();if !table{return vec![];}
    let mut statement=db.prepare("SELECT task,state,before_json FROM free_reward_receipts ORDER BY rowid").unwrap();let result=statement.query_map([],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();result}
#[inline(never)]
fn run_festival_lobby_batch(
    mut world: World,
    fault: Fault,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Run>>> {
    Box::pin(async move {
        let root = local_play_workspace("festival", json!({"max_claim":60,"dry_run":false}));
        let source = root.path().join("legacy");
        let settings = Store::new(root.path().join("settings.protected"));
        let original = fs::read(root.path().join("settings.protected")).unwrap();
        let (authority, actor, mut peer, started) =
            local_play_context(root.path(), LOCAL_PLAY_ACCOUNTS[0], world.now).await;
        let (service, execution, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let free = execution.reward_admission().journal_path.clone();
        let caller = async {
            let batch = service.run_prepared_tasks(
                vec!["festival".into(), "sign".into()], 7, 7, "ns_300".into(), execution,
            ).await;
            service.disconnect().await;
            batch
        };
        let (batch, (), trace) = tokio::join!(
            Box::pin(caller),
            Box::pin(actor.run()),
            Box::pin(peer_loop(&mut peer, &mut world, fault, started)),
        );
        assert_eq!(http.completed().0, 0);
        assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(), original);
        assert!(!source.join("task_params.json").exists());
        Run { batch, trace, root, source, free, settings }
    })
}

#[tokio::test]
async fn festival_lobby_batch_skips_verified_closed_and_completes_following_sign() {
    let run = run_festival_lobby_batch(World::new("generic", 7, NOW), Fault::None).await;
    let batch = run.batch.unwrap();
    assert!(batch.remaining.is_empty());
    assert!(batch.stop_reason.is_none());
    assert_eq!(batch.results.len(), 2);
    let festival = &batch.results[0];
    assert_eq!(festival.task, "festival");
    assert_eq!(festival.kind, Kind::Skipped, "{}", festival.detail);
    assert_eq!(festival.done, 0);
    assert_eq!(festival.evidence[0]["closed"], true);
    assert!(festival.evidence.iter().any(|row| row["command"] == 16601 && row["confirmed"] == true));
    assert_eq!(batch.results[1].task, "sign");
    assert_eq!((batch.results[1].kind.clone(), batch.results[1].done), (Kind::Completed, 1));
    assert!(!run.trace.commands.contains(&24810));
    assert_eq!(run.trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(), [14101]);
    let receipts = rows(&run.free);
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0].0, "sign");
    assert_eq!(receipts[0].1, "confirmed");
}

#[tokio::test]
async fn festival_lobby_batch_stops_on_invalid_or_timed_out_catalog_and_unknown_claim() {
    for (fault, invalid, expected_writes) in [
        (Fault::None, true, &[][..]),
        (Fault::CatalogTimeout, false, &[][..]),
        (Fault::MissingAck, false, &[24812][..]),
    ] {
        let mut world = World::new("festival", 7, NOW);
        if invalid { world.events.push(world.events[0].clone()); }
        let run = run_festival_lobby_batch(world, fault).await;
        let batch = run.batch.unwrap();
        let lost = fault == Fault::MissingAck;
        assert_eq!(batch.results.len(), 1);
        assert_eq!(batch.results[0].task, "festival");
        assert_eq!(batch.results[0].kind, if lost { Kind::Pending } else { Kind::Failed },
            "{fault:?}: {}", batch.results[0].detail);
        assert_eq!(batch.results[0].done, 0);
        assert_ne!(batch.results[0].evidence[0]["closed"], true);
        assert_eq!(batch.remaining, if lost { &["festival", "sign"][..] } else { &["sign"][..] });
        assert!(batch.stop_reason.is_some());
        assert!(!run.trace.commands.contains(&14100));
        assert_eq!(run.trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(), expected_writes);
        assert!(batch.history_error.is_none());
        let history = crate::history::Store::new(&run.root.path().join("run-history-v1.sqlite3"))
            .list(&crate::history::Query { limit: 5, ..Default::default() }).unwrap();
        let [record] = history.rows.as_slice() else { panic!("expected one festival run") };
        assert_eq!(Some(&record.id), batch.history_id.as_ref());
        assert_eq!(record.remaining, batch.remaining);
        assert_eq!(record.verification.len(), usize::from(lost));
        let receipts = rows(&run.free);
        if lost {
            assert_eq!(record.verification[0].task, "festival");
            assert!(record.verification[0].write_result_unknown);
            assert_eq!(receipts.len(), 1);
            assert_eq!(receipts[0].0, "festival");
            assert_eq!(receipts[0].1, "attempted");
        } else {
            assert!(receipts.is_empty());
        }
    }
}

#[inline(never)]
fn run_local_festivalclaim<'a>(
    root: &'a Path, account: &'a str, world: World, fault: Fault,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (crate::tasks::Batch, Trace)> + 'a>> {
    run_local_festivalclaim_from(root, account, world, fault, "settings.protected", "accounts.protected")
}

fn run_local_festivalclaim_from<'a>(
    root: &'a Path, account: &'a str, mut world: World, fault: Fault,
    settings_leaf: &'a str, accounts_leaf: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (crate::tasks::Batch, Trace)> + 'a>> {
    Box::pin(async move {
        let settings = Store::new(root.join(settings_leaf));
        let source = settings.legacy_source().unwrap().unwrap();
        let saved = [
            root.join(settings_leaf),
            root.join(accounts_leaf),
            source.join("unattended.lock"),
        ];
        let before = saved.each_ref().map(|path| fs::read(path).unwrap());
        let (authority, mut actor, mut peer, started) =
            Box::pin(local_play_context_from(root, account, world.now, false, settings_leaf, accounts_leaf)).await;
        peer.write_all(&frame(10302, world.wallet.clone())).await.unwrap();
        let input = actor.stonedun_reads.input_counter();
        let assets = stonedun_native_read::read_observed_packet(
            &mut actor.stream, &mut actor.buffer, &actor.codec, &mut actor.sequence, &input,
        ).await.unwrap();
        assert_eq!(assets.command, 10302);
        actor.remember(assets).unwrap();
        let (service, execution, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let caller = async {
            let result = service.run_prepared_tasks_after_preparation(
                vec!["festivalclaim".into()], 7, 7, "ns_300".into(), execution,
                Some(service.operation_revision()),
            ).await;
            service.disconnect().await;
            result.unwrap()
        };
        let (batch, (), trace) = tokio::join!(
            Box::pin(caller),
            Box::pin(actor.run()),
            Box::pin(peer_loop(&mut peer, &mut world, fault, started)),
        );
        assert_eq!(http.completed().0, 0);
        assert_eq!(saved.each_ref().map(|path| fs::read(path).unwrap()), before);
        assert!(!source.join("task_params.json").exists());
        assert_eq!(batch.results.len(), 1);
        assert_eq!(batch.results[0].task, "festivalclaim");
        (batch, trace)
    })
}

fn festivalclaim_world_with_tail(now: u32) -> World {
    let mut world = World::new("festival", 7, now);
    let generic = World::new("generic", 7, now);
    world.events.extend(generic.events);
    world.pages.extend(generic.pages);
    let page = world.pages.get_mut(&16603).unwrap();
    page["aim_list"][0]["item_list"][0]["num"] = json!(100);
    world.pages.insert(13017, native(13017, json!({
        "hook_time":600,"list":[{"bid":3,"num":100}],
    })));
    world
}

#[tokio::test]
async fn festivalclaim_local_workspace_runs_festival_holiday_and_idle_in_saved_order() {
    let root = local_play_workspace("festivalclaim", json!({
        "do_festival":true,"do_holiday":true,"do_hook":true,"dry_run":false,
    }));
    let (batch, trace) = run_local_festivalclaim(
        root.path(), LOCAL_PLAY_ACCOUNTS[0], festivalclaim_world_with_tail(NOW), Fault::None,
    ).await;
    let row = &batch.results[0];
    assert_eq!(row.kind, Kind::Completed, "{}", row.detail);
    assert_eq!(row.done, 3);
    assert!(batch.remaining.is_empty());
    assert!(batch.stop_reason.is_none());
    assert_eq!(trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(), [24812, 16604, 13018]);
    let receipts = rows(&root.path().join("free-rewards-v1.sqlite3"));
    assert_eq!(
        receipts.iter().map(|(task, state, _)| (task.as_str(), state.as_str())).collect::<Vec<_>>(),
        [("festival", "confirmed"), ("festivalclaim", "confirmed"), ("hangji", "confirmed")],
    );
}

#[tokio::test]
async fn festivalclaim_local_workspace_top_preview_reads_each_phase_without_receipts() {
    let root = local_play_workspace("festivalclaim", json!({
        "do_festival":true,"do_holiday":true,"do_hook":true,"dry_run":true,
    }));
    let (batch, trace) = run_local_festivalclaim(
        root.path(), LOCAL_PLAY_ACCOUNTS[0], festivalclaim_world_with_tail(NOW), Fault::None,
    ).await;
    let row = &batch.results[0];
    assert_eq!(row.kind, Kind::Skipped, "{}", row.detail);
    assert_eq!(row.done, 0);
    assert!(batch.stop_reason.is_none());
    assert!([24810, 16603, 13017].into_iter().all(|read| trace.commands.contains(&read)));
    assert!(trace.writes.is_empty());
    assert!(!root.path().join("free-rewards-v1.sqlite3").exists());
    assert!(!root.path().join("legacy").join("diamond_spending.sqlite3").exists());
}

#[tokio::test]
async fn festivalclaim_local_workspace_transfer_preserves_confirmed_prefix_and_unknown_claim() {
    const SETTINGS: &str = "settings-v1.protected";
    const ACCOUNTS: &str = "accounts-v1.json";
    const PASSWORD: &str = "synthetic-festivalclaim-transfer";
    const JOURNAL: &str = "free-rewards-v1.sqlite3";
    let root = tempfile::tempdir().unwrap();
    let settings = Store::new(root.path().join(SETTINGS));
    let accounts = AccountStore::new(root.path().join(ACCOUNTS));
    save_local_play(&settings, &accounts, "festivalclaim", json!({
        "do_festival":true,"do_holiday":true,"do_hook":true,"dry_run":false,
    }));
    let (before, trace) = run_local_festivalclaim_from(
        root.path(), LOCAL_PLAY_ACCOUNTS[0], festivalclaim_world_with_tail(NOW),
        Fault::MissingHolidayClaimAck, SETTINGS, ACCOUNTS,
    ).await;
    assert_eq!(before.results[0].kind, Kind::Pending, "{}", before.results[0].detail);
    assert_eq!(before.results[0].done, 1);
    assert_eq!(trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(), [24812, 16604]);
    assert!(!trace.commands.contains(&13017));
    let original_journal = root.path().join(JOURNAL);
    let original_rows = rows(&original_journal);
    assert_eq!(
        original_rows.iter().map(|(task, state, _)| (task.as_str(), state.as_str())).collect::<Vec<_>>(),
        [("festival", "confirmed"), ("festivalclaim", "attempted")],
    );
    let receipt_bytes = fs::read(&original_journal).unwrap();
    let original_settings = settings.snapshot().unwrap().params;
    let original_accounts = serde_json::to_value(accounts.snapshot().unwrap().accounts).unwrap();

    let mut sealed = Vec::new();
    let export = crate::migration::export(root.path(), PASSWORD, |bytes| {
        sealed.extend_from_slice(bytes);
        Ok(())
    }).unwrap();
    assert_eq!(export.accounts, 2);
    assert!(export.original_device_must_remain_stopped);
    let device = tempfile::tempdir().unwrap();
    assert!(crate::migration::import(device.path(), &sealed, PASSWORD).unwrap().generation_changed);
    let active = crate::migration::generation::folder(device.path()).unwrap();
    let received = active.join(JOURNAL);
    assert_eq!(Store::new(active.join(SETTINGS)).snapshot().unwrap().params, original_settings);
    assert_eq!(
        serde_json::to_value(AccountStore::new(active.join(ACCOUNTS)).snapshot().unwrap().accounts).unwrap(),
        original_accounts,
    );
    assert_eq!(fs::read(&received).unwrap(), receipt_bytes);

    let mut next_day = festivalclaim_world_with_tail(NOW + 86400);
    next_day.pages.get_mut(&24810).unwrap()["quest_list"][0]["finish"] = json!(2);
    let (after, trace) = run_local_festivalclaim_from(
        &active, LOCAL_PLAY_ACCOUNTS[1], next_day, Fault::None, SETTINGS, ACCOUNTS,
    ).await;
    assert_eq!(after.results[0].kind, Kind::Pending, "{}", after.results[0].detail);
    assert_eq!(after.results[0].done, 0);
    assert_eq!(after.remaining, ["festivalclaim"]);
    assert!(trace.writes.is_empty());
    assert!(!trace.commands.contains(&13017));
    assert_eq!(rows(&received), original_rows);
    assert_eq!(fs::read(&received).unwrap(), receipt_bytes);
    assert_eq!(fs::read(&original_journal).unwrap(), receipt_bytes);
}

#[tokio::test]
async fn festivalclaim_local_workspace_reopens_unknown_for_same_role_alias_without_resend() {
    let root = local_play_workspace("festivalclaim", json!({
        "do_festival":false,"do_holiday":true,"do_hook":true,"dry_run":false,
    }));
    let free = root.path().join("free-rewards-v1.sqlite3");
    for (account, now, fault) in [
        (LOCAL_PLAY_ACCOUNTS[0], NOW, Fault::MissingAck),
        (LOCAL_PLAY_ACCOUNTS[1], NOW + 86400, Fault::None),
    ] {
        let prior = free.exists().then(|| fs::read(&free).unwrap());
        let mut world = World::new("generic", 7, now);
        world.pages.extend(World::new("idle", 7, now).pages);
        let (batch, trace) = run_local_festivalclaim(root.path(), account, world, fault).await;
        let row = &batch.results[0];
        assert_eq!(row.kind, Kind::Pending, "{}", row.detail);
        assert_eq!(row.done, 0);
        assert_eq!(batch.remaining, ["festivalclaim"]);
        assert!(!trace.commands.contains(&13017));
        let receipts = rows(&free);
        assert_eq!(receipts.len(), 1);
        assert_eq!((receipts[0].0.as_str(), receipts[0].1.as_str()), ("festivalclaim", "attempted"));
        if let Some(prior) = prior {
            assert!(trace.writes.is_empty());
            assert_eq!(fs::read(&free).unwrap(), prior);
        } else {
            assert_eq!(trace.writes, [(16604, json!({"bid":991027,"aim":0,"arg":0}))]);
        }
    }
}

#[tokio::test]
async fn festivalclaim_local_workspace_selected_holiday_pass_and_pyramid_reopen_free_receipts() {
    for (tag, command) in [("battlepass", 29333), ("pyramid", 30112)] {
        let root = local_play_workspace("festivalclaim", json!({
            "do_festival":false,"do_holiday":true,"do_hook":false,"dry_run":false,
        }));
        let (batch, trace) = run_local_festivalclaim(
            root.path(), LOCAL_PLAY_ACCOUNTS[0], World::new(tag, 7, NOW), Fault::None,
        ).await;
        let row = &batch.results[0];
        assert_eq!(row.kind, Kind::Completed, "{tag}: {}", row.detail);
        assert_eq!(row.done, 1, "{tag}");
        assert!(batch.stop_reason.is_none());
        assert_eq!(trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(), [command], "{tag}");

        let db = Connection::open_with_flags(
            root.path().join("legacy").join("diamond_spending.sqlite3"), OpenFlags::SQLITE_OPEN_READ_ONLY,
        ).unwrap();
        if tag == "battlepass" {
            crate::economic::battlepass::check_replacement_clear(&db).unwrap();
            let (target, progress): (String, String) = db.query_row(
                "SELECT target_json,progress_json FROM battlepass_runs", [], |row| Ok((row.get(0)?, row.get(1)?)),
            ).unwrap();
            let target: crate::pass_receipt_model::StoredTarget = crate::pass_receipt_model::decode(&target).unwrap();
            let progress: crate::pass_receipt_model::Progress = crate::pass_receipt_model::decode(&progress).unwrap();
            progress.validate(&target).unwrap();
            assert_eq!(progress.state(), "confirmed");
            assert_eq!(progress.confirmed_claims(&target), 1);
            assert!(progress.native_close.is_some());
        } else {
            crate::economic::pyramid::check_replacement_clear(&db).unwrap();
            let raw: String = db.query_row("SELECT record_json FROM pyramid_attempts_v1", [], |row| row.get(0)).unwrap();
            let receipt: Value = serde_json::from_str(&raw).unwrap();
            assert_eq!(receipt["state"], "complete");
            assert_eq!(receipt["known"]["facts"]["slot"], 6);
        }
    }
}

async fn positive(tag:&'static str,expected:usize){let fixture=fixture(params(tag,false),7,NOW,None).await;let original=fs::read(fixture.source.join("task_params.json")).unwrap();let protected=fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let run=public(fixture,World::new(tag,7,NOW),Fault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,expected,"{tag}: {:?}",batch.results[0]);assert!(matches!(batch.results[0].kind,Kind::Completed|Kind::Ready),"{tag}: {:?}",batch.results[0]);assert!(batch.remaining.is_empty());
    assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),original);assert_eq!(fs::read(run.root.path().join("settings.protected")).unwrap(),protected);assert!(rows(&run.free).iter().all(|(_,state,_)|state=="confirmed"));
    assert!(!run.trace.commands.iter().any(|command|[29202,29203,29332,29621,29623,13004,10515].contains(command)));if tag=="selfselect"{assert_eq!(run.trace.writes.iter().filter(|(command,_)|*command==29302).count(),2);assert_eq!(batch.results[0].done,1);}}

#[tokio::test]
async fn festivalclaim_actual_generic_confirmed_native_state_and_credit(){positive("generic",1).await;}

#[tokio::test]
async fn festivalclaim_actual_starup_confirmed_native_state_and_credit(){positive("starup",1).await;}

#[tokio::test]
async fn festivalclaim_actual_fixed_confirmed_native_state_and_credit(){positive("fixed",1).await;}

#[tokio::test]
async fn festivalclaim_actual_monday_confirmed_native_state_and_credit(){positive("monday",1).await;}

#[tokio::test]
async fn festivalclaim_actual_myth_confirmed_native_state_and_credit(){positive("myth",1).await;}

#[tokio::test]
async fn festivalclaim_actual_honor_confirmed_native_state_and_credit(){positive("honor",1).await;}

#[tokio::test]
async fn festivalclaim_actual_victory_confirmed_native_state_and_credit(){positive("victory",1).await;}

#[tokio::test]
async fn festivalclaim_actual_diy_confirmed_native_state_and_credit(){positive("diy",1).await;}

#[tokio::test]
async fn festivalclaim_actual_selfselect_confirmed_native_state_and_credit(){positive("selfselect",1).await;}

#[tokio::test]
async fn festivalclaim_actual_theme_confirmed_native_state_and_credit(){positive("theme",2).await;}

#[tokio::test]
async fn festivalclaim_actual_festival_confirmed_native_state_and_credit(){positive("festival",1).await;}

#[tokio::test]
async fn festivalclaim_actual_idle_confirmed_native_state_and_credit(){positive("idle",1).await;}

#[tokio::test]
async fn festivalclaim_actual_pyramid_confirmed_native_state_and_credit(){positive("pyramid",1).await;}

#[tokio::test]
async fn festivalclaim_actual_battlepass_confirmed_native_state_and_credit(){positive("battlepass",1).await;}

#[tokio::test]
async fn festivalclaim_actual_readonly30300_confirmed_native_state_and_credit(){positive("readonly30300",0).await;}

#[tokio::test]
async fn festivalclaim_actual_readonly29363_confirmed_native_state_and_credit(){positive("readonly29363",0).await;}

#[tokio::test]
async fn festivalclaim_all_switches_false_is_zero_wire_and_keeps_unknown_rows(){
    let fixture=fixture(params("none",false),7,NOW,None).await;let original=fs::read(fixture.source.join("task_params.json")).unwrap();
    let run=public(fixture,World::new("generic",7,NOW),Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.commands.is_empty());assert!(!run.free.exists());assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),original);
}
#[tokio::test]
async fn festivalclaim_top_preview_overwrites_child_false_and_never_creates_journal(){
    for tag in ["generic","starup","monday","selfselect","theme","festival","idle","pyramid","battlepass"]{
        let run=public(fixture(params(tag,true),7,NOW,None).await,World::new(tag,7,NOW),Fault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,0,"{tag}");assert!(run.trace.writes.is_empty(),"{tag}");assert!(!run.free.exists(),"{tag}");
    }
}
#[tokio::test]
async fn festivalclaim_native_specials_finish_before_generic_plan_is_sent(){
    let mut world=World::new("generic",7,NOW);world.events.push(event(993103,1,546,7));world.pages.insert(29391,native(29391,json!({"gift_list":[]})));
    let run=public(fixture(params("generic",false),7,NOW,None).await,world,Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,1);
    let scan=run.trace.commands.iter().position(|command|*command==16603).unwrap();let special=run.trace.commands.iter().position(|command|*command==29391).unwrap();let write=run.trace.commands.iter().position(|command|*command==16604).unwrap();assert!(scan<special&&special<write);
}
#[tokio::test]
async fn festivalclaim_complete_generic_absence_repeats_only_read_once_and_fails_without_claim(){
    let run=public(fixture(params("generic",false),7,NOW,None).await,World::new("generic",7,NOW),Fault::AbsentGeneric).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,0);assert_eq!(batch.results[0].kind,Kind::Failed);assert!(run.trace.writes.is_empty());assert_eq!(run.trace.commands.iter().filter(|command|**command==16603).count(),2);assert!(rows(&run.free).is_empty());
}
#[tokio::test]
async fn festivalclaim_ack_without_state_or_credit_and_gross_dips_keep_actual_pending(){
    for fault in [Fault::MissingAck,Fault::DuplicateAck,Fault::NoState,Fault::NoCredit,Fault::GoldDip,Fault::ForeignRole]{
        let run=public(fixture(params("generic",false),7,NOW,None).await,World::new("generic",7,NOW),fault).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,0,"{fault:?}");assert_eq!(batch.results[0].kind,Kind::Pending,"{fault:?}");assert_eq!(run.trace.writes.len(),1);assert_eq!(rows(&run.free)[0].1,"attempted");
    }
}
#[tokio::test]
async fn festivalclaim_explicit_rejection_requires_same_after_and_commits_rejected(){
    let run=public(fixture(params("generic",false),7,NOW,None).await,World::new("generic",7,NOW),Fault::Reject).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,0);assert_eq!(batch.results[0].kind,Kind::Failed);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows(&run.free)[0].1,"rejected");
}
#[tokio::test]
async fn festivalclaim_partial_native_page_cannot_become_complete_absence(){
    let run=public(fixture(params("generic",false),7,NOW,None).await,World::new("generic",7,NOW),Fault::PartialReply).await;assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(rows(&run.free).is_empty());
}
#[tokio::test]
async fn festivalclaim_partial_outbound_keeps_attempted_and_never_saves_not_sent(){
    test_hooks::partial_next();let run=public(fixture(params("generic",false),7,NOW,None).await,World::new("generic",7,NOW),Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,0);assert_eq!(run.trace.partial,vec![16604]);assert_eq!(rows(&run.free)[0].1,"attempted");
}
#[tokio::test]
async fn festivalclaim_same_role_alias_and_next_day_keep_original_unknown_while_other_role_runs(){
    let unknown=public(fixture(params("generic",false),7,NOW,None).await,World::new("generic",7,NOW),Fault::MissingAck).await;let original=rows(&unknown.free);
    for now in [NOW,NOW+86400]{let alias=fixture_as(params("generic",false),7,now,Some((unknown.source.clone(),unknown.free.clone())),"same-role-alias").await;
        let run=public(alias,World::new("generic",7,now),Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert_eq!(rows(&unknown.free),original);}
    let other=public(fixture(params("generic",false),9,NOW,Some((unknown.source.clone(),unknown.free.clone()))).await,World::new("generic",9,NOW),Fault::None).await;assert_eq!(other.batch.unwrap().results[0].done,1);assert_eq!(rows(&unknown.free)[0],original[0]);
}
#[tokio::test]
async fn festivalclaim_final_sql_wait_cancellation_is_actual_zero_bytes_not_sent(){
    let fixture=fixture(params("generic",false),7,NOW,None).await;let path=fixture.root.path().join("free-rewards-v1.sqlite3");let(done,wait)=std::sync::mpsc::channel();
    test_hooks::set("before-sql",Box::new(move|scope|{let db=Connection::open(&path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();let scope=scope.clone();std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));scope.cancel_for_test();db.execute_batch("ROLLBACK").unwrap();done.send(()).unwrap();});}));
    let run=public(fixture,World::new("generic",7,NOW),Fault::None).await;wait.recv_timeout(Duration::from_secs(5)).unwrap();assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert_eq!(rows(&run.free)[0].1,"not_sent");
}
#[tokio::test]
async fn festivalclaim_final_sql_wait_positive_keeps_original_deadline_and_one_claim(){
    let fixture=fixture(params("generic",false),7,NOW,None).await;let path=fixture.root.path().join("free-rewards-v1.sqlite3");let(done,wait)=std::sync::mpsc::channel();
    test_hooks::set("before-sql",Box::new(move|_|{let db=Connection::open(&path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));db.execute_batch("ROLLBACK").unwrap();done.send(()).unwrap();});}));
    let run=public(fixture,World::new("generic",7,NOW),Fault::None).await;wait.recv_timeout(Duration::from_secs(5)).unwrap();assert_eq!(run.batch.unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows(&run.free)[0].1,"confirmed");
}
#[tokio::test]
async fn festivalclaim_source_same_bytes_replacement_at_socket_is_zero_write_not_sent(){
    let fixture=fixture(params("generic",false),7,NOW,None).await;let path=fixture.source.join("task_params.json");test_hooks::set("before-socket",Box::new(move|_|equal_replace(&path)));
    let run=public(fixture,World::new("generic",7,NOW),Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert_eq!(rows(&run.free)[0].1,"not_sent");
}
#[tokio::test]
async fn festivalclaim_confirmed_commit_retains_prefix_after_source_replacement(){
    let fixture=fixture(params("generic",false),7,NOW,None).await;let path=fixture.source.join("task_params.json");test_hooks::set("confirmed-commit",Box::new(move|_|equal_replace(&path)));
    let run=public(fixture,World::new("generic",7,NOW),Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows(&run.free)[0].1,"confirmed");
}
#[tokio::test]
async fn festivalclaim_original_old_actclaim_blocked_does_not_replay_or_clear_record(){
    let fixture=fixture(params("generic",false),7,NOW,None).await;let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();let path=fixture.source.join("unattended.json");let raw=serde_json::to_vec(&json!({"schema":1,"enabled":false,"roles":{identity:{"daily_blocked":{"actclaim":"original unknown"}}}})).unwrap();fs::write(&path,&raw).unwrap();
    let run=public(fixture,World::new("generic",7,NOW),Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert_eq!(fs::read(path).unwrap(),raw);
}
#[tokio::test]
async fn festivalclaim_raw_and_unowned_guarded_writers_refuse_before_socket_or_signature(){
    let(session,actor,mut peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(7,NOW).await;
    let codec=Codec::bundled().unwrap();let cancel=CancellationToken::new();let commands=[16604,29204,29212,30117,29392,29399,29397,29368,29302,29303];
    for command in commands{let values=defaults(&codec.schema.send[&command.to_string()]);let error=session.request(codec,RequestSpec{command,expected:command,effect:Effect::Mutation,timeout:Duration::from_secs(6)},&values,&cancel).await.unwrap_err();assert_eq!(error.outcome,Outcome::NotSent);}
    let role=actor.latest_role.as_ref().unwrap();let guard=scope.check(codec,session.scope_nonce(),Some(role),actor.native_clock.as_ref(),actor.activity_epoch.load(Ordering::SeqCst),&Constraints::role_day()).unwrap();
    for command in commands{let values=defaults(&codec.schema.send[&command.to_string()]);let error=session.request_guarded(codec,RequestSpec{command,expected:command,effect:Effect::Mutation,timeout:Duration::from_secs(6)},&values,&guard,&cancel).await.unwrap_err();assert_eq!(error.outcome,Outcome::NotSent);}
    let mut byte=[0];assert!(tokio::time::timeout(Duration::from_millis(25),peer.read(&mut byte)).await.is_err());drop(actor);drop(session);
}
#[tokio::test]
async fn festivalclaim_actual_full_bag_supplements_exceed_display_cache_without_losing_credit_history(){
    let mut world=World::new("generic",7,NOW);world.bags.insert(10500,(0..140).map(|index|item(10500,index+1,10000+index,1)).collect());
    let run=public(fixture(params("generic",false),7,NOW,None).await,world,Fault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,1);assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows(&run.free)[0].1,"confirmed");
}

#[path="festivalclaim_review_native_tests.rs"]mod independent_review;

#[path="festivalclaim_r2_native_tests.rs"]mod revision2;
#[path="festivalclaim_r3_native_tests.rs"]mod revision3;
#[path="festivalclaim_r4_native_tests.rs"]mod revision4;

#[path="festivalclaim_cx_native_tests.rs"]mod current_cx;

#[path="helper_free_current_tests.rs"]
pub(crate) mod helper_boundary;

#[path="blackshop_free_bridge_fixture.rs"]
pub(crate) mod blackshop_bridge;

#[path="festivalclaim_pass_origin_native_tests.rs"]
mod pass_origin_v1;
#[path="guildsecret_receipt_peers.rs"]pub(crate) mod guildsecret_cross_peers;
#[path="festivalclaim_post_credit_clock_tests.rs"]
mod post_credit_clock;

#[path="crossarena_native_tests.rs"]pub(crate) mod crossarena_current;
#[path="crossladder_native_tests.rs"]pub(crate) mod crossladder_current;

#[path="trial_training_native_tests.rs"]pub(crate) mod trial_training_current;

#[path="stargod_draw_native_tests.rs"]pub(crate) mod stargod_draw_current;
#[path="shop_purchase_native_tests.rs"]pub(crate) mod shop_purchase_current;

#[path="arena_team_native_tests.rs"]pub(crate) mod arena_team_current;
#[path="practise_primus_native_tests.rs"]pub(crate) mod practise_primus_current;

#[path="gemrealm_native_tests.rs"]pub(crate) mod gemrealm_current;
#[path="elitematch_native_tests.rs"]pub(crate) mod elitematch_current;

#[path="home_progression_native_tests.rs"]pub(crate) mod home_progression_current;
#[path="cycle_groups_native_tests.rs"]pub(crate) mod cycle_groups_current;
#[path="activity_entries_native_tests.rs"]pub(crate) mod activity_entries_current;
#[path="additional_play_native_tests.rs"]pub(crate) mod additional_play_current;

#[path="guild_modes_native_tests.rs"]pub(crate) mod guild_modes_current;
#[path="actchain_native_tests.rs"]pub(crate) mod actchain_current;
#[path="dispatch_workspace_native_tests.rs"]mod dispatch_workspace_current;

#[tokio::test]
async fn festivalclaim_actual_confirmed_prefix_refreshes_elapsed_original_clock_before_next_catalog(){
    let _reset=Reset;
    test_hooks::set("confirmed-commit",Box::new(|_|std::thread::sleep(Duration::from_millis(9100))));
    let run=public(fixture(params("generic",false),7,NOW,None).await,World::new("generic",7,NOW),Fault::None).await;
    let batch=run.batch.unwrap();let row=&batch.results[0];assert_eq!(row.kind,Kind::Completed,"{}",row.detail);assert_eq!(row.done,1);
    assert_eq!(run.trace.writes.iter().map(|v|v.0).collect::<Vec<_>>(),[16604]);
    let mutation=run.trace.commands.iter().position(|command|*command==16604).unwrap();
    let tail=&run.trace.commands[mutation+1..];assert!(tail.windows(2).any(|pair|pair==[1199,16601]));
    assert_eq!(rows(&run.free).len(),1);assert_eq!(rows(&run.free)[0].1,"confirmed");
}

#[tokio::test]
async fn festivalclaim_actual_pyramid_refreshes_same_snapshot_after_real_elapsed_resource_boundary(){
    let _reset=Reset;
    test_hooks::set("pyramid-before-resource-clock",Box::new(|_|std::thread::sleep(Duration::from_millis(9100))));
    let run=public(fixture(params("pyramid",false),7,NOW,None).await,World::new("pyramid",7,NOW),Fault::None).await;
    let batch=run.batch.unwrap();let row=&batch.results[0];assert_eq!(row.kind,Kind::Completed,"{}",row.detail);assert_eq!(row.done,1);
    assert_eq!(run.trace.writes.iter().map(|v|v.0).collect::<Vec<_>>(),[30112]);
    let write=run.trace.commands.iter().position(|command|*command==30112).unwrap();let before=&run.trace.commands[..write];
    assert!(before.windows(3).any(|commands|commands==[30111,1199,10500]));assert!(before.windows(3).any(|commands|commands==[10300,1199,16601]));
    let db=Connection::open_with_flags(run.source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let records=db.prepare("SELECT record_json FROM pyramid_attempts_v1").unwrap().query_map([],|row|row.get::<_,String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert_eq!(records.len(),1);let stored=serde_json::from_str::<Value>(&records[0]).unwrap();assert_eq!(stored["state"],"complete");assert_eq!(stored["before"]["composite"]["source"]["completeTaskRows"]["actclaim"],params("pyramid",false)["actclaim"]);assert_eq!(stored["before"]["options"]["pyramid_only"],true);assert_eq!(stored["before"]["original_options"],params("pyramid",false)["actclaim"]);
}
#[path="care_four_native_tests.rs"]mod care_four_native_tests;
#[path="care_gold_native_tests.rs"]mod care_gold_native_tests;

#[path="formation_native_tests.rs"]
mod formation_current;

#[path="public_profile_native_tests.rs"]
mod public_profile_current;

#[path="shop_catalog_native_tests.rs"]
mod shop_catalog_current;
