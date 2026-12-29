//! Independent original factories through real prepared Service/Store/Actor/TCP/SQLite.
use super::*;
use crate::festivalclaim::ManualActivityTier;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]enum EntryFault{None,Unchosen,Unlocked,Expired,NoChoices,WrongLock,Source,Day,SavedMarker,ChangedDialLevel,WrongDialReadback}

fn apply_manual_tier(world:&mut World, command:u16, values:&Value, fault:Fault, extra:EntryFault)->Value {
    world.writes+=1;
    if fault!=Fault::NoState {
        match command {
            25403 => world.pages.get_mut(&25401).unwrap()["award_info"].as_array_mut().unwrap().push(json!({"award_id":3})),
            30804 => {
                let id=if extra==EntryFault::WrongDialReadback {json!(1)} else {values["id"].clone()};
                let row=world.pages.get_mut(&30801).unwrap()["award_list"].as_array_mut().unwrap()
                    .iter_mut().find(|row| row["id"]==id).unwrap();
                row["status"]=json!(2);
            }
            _ => unreachable!(),
        }
    }
    if fault!=Fault::NoCredit {world.award();}
    world.used=true;
    match command {
        25403 => native(command,json!({"code":1,"award_info":world.pages[&25401]["award_info"]})),
        30804 => native(command,json!({"result":1})),
        _ => unreachable!(),
    }
}
async fn entry_peer(peer:&mut TcpStream,world:&mut World,fault:Fault,started:Instant,source:&Path,extra:EntryFault)->Trace{
    let mut trace=Trace::default();loop{
        let mut head=[0;4];if tokio::time::timeout(Duration::from_secs(150),peer.read_exact(&mut head)).await.expect("native composite fixture watchdog").is_err(){break;}
        let length=u32::from_be_bytes(head)as usize;assert!((2..16*1024*1024).contains(&length));let mut bytes=vec![0;length];let mut have=0;
        while have<length{match peer.read(&mut bytes[have..]).await{Ok(0)|Err(_)=>break,Ok(count)=>have+=count,}}
        if have<2{
            if let Some(expected)=world.expected_empty_partial {
                // A no-body request is only six bytes. Its real partial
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
        let manual=matches!(command,25403|30804);
        let mutation=manual||matches!(command,16604|29202|29203|29204|29212|30117|29392|29399|29397|29368|29302|29303|30402|30417|24812|13018|30112|29333);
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
            trace.writes.push((command,values.clone()));if fault==Fault::MissingAck||fault==Fault::MissingGiftAck&&command==30417{world.writes+=1;continue;}
            if manual {apply_manual_tier(world,command,&values,fault,extra)}
            else if fault==Fault::Reject{native(command,json!({"code":0,"flag":0,"gift_id":values["gift_id"],"msg":"rejected"}))}else{if command==29202{world.writes+=1;let row=world.pages.get_mut(&29200).unwrap();row["choose_partner_bid"]=json!(if values["partner_id"]==102{1002}else{1001});row["choose_partner_star"]=json!(5);row["islock"]=json!(0);world.used=true;}else if command==29203{world.writes+=1;let row=world.pages.get_mut(&29200).unwrap();row["islock"]=json!(1);if extra==EntryFault::WrongLock{row["choose_partner_bid"]=json!(9999);}world.used=true;}else{world.apply(command,&values,fault);}if extra==EntryFault::Source{equal_replace(&source.join("task_params.json"));}if extra==EntryFault::Day{world.now+=86400;}native(command,json!({"code":1,"flag":1,"gift_id":values["gift_id"],"msg":"accepted"}))}
        }else{match command{
            10945=>{trace.writes.push((10945,values.clone()));if fault==Fault::MissingAck{continue;}native(10945,json!({"code":1,"msg":"accepted"}))},
            14100=>native(14100,json!({"day":7+u32::from(world.used),"status":u8::from(world.used)})),
            14101=>{trace.writes.push((14101,values.clone()));if fault==Fault::MissingAck{continue;}world.used=true;native(14101,json!({"code":1,"day":8,"status":1}))},
            1199=>native(1199,json!({"time":world.now+started.elapsed().as_secs()as u32})),16601=>native(16601,json!({"holiday_list":world.events})),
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
            query=>{
                let reply=world.pages.get(&query).unwrap_or_else(||panic!("unexpected {query} in {}",world.tag)).clone();
                if query==30801 && extra==EntryFault::ChangedDialLevel {
                    world.pages.get_mut(&query).unwrap()["holiday_lev"]=json!(11);
                }
                reply
            },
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
        if !mutation&&matches!(command,16603|29200)&&fault==Fault::PartialReply{let _=peer.write_all(&bytes[..bytes.len()-1]).await;continue;}
        if peer.write_all(&bytes).await.is_err(){break;}
    }trace
}
#[derive(Clone,Copy,Debug)]
enum ClaimFlow { Confirm, PreviewOnly, MissingAck, NoReward, ChangedOperation, Selected, OutsideSaved, EmptySelection }

#[inline(never)]
fn claim_flow(flow:ClaimFlow)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>>{
 Box::pin(async move {
    let dry=matches!(flow,ClaimFlow::PreviewOnly);
    let mut saved=params("none",false);
    let bids=if matches!(flow,ClaimFlow::Selected){vec![991027,991028]}else{vec![991027]};
    saved["actclaim"]=json!({"dry_run":dry,"bids":bids});
    let seed=tempfile::tempdir().unwrap();
    let source=seed.path().join("legacy");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("task_params.json"),serde_json::to_vec(&saved).unwrap()).unwrap();
    fs::write(source.join("unattended.lock"),b"").unwrap();
    let f=fixture_as(saved,7,NOW,Some((source,seed.path().join("free-rewards-v1.sqlite3"))),"recruit71").await;
    let original=fs::read(f.source.join("task_params.json")).unwrap();
    let protected_path=f.root.path().join("settings.protected");
    let protected=fs::read(&protected_path).unwrap();
    let Fixture{source,authority,actor,peer,native_started,..}=f;
    let mut world=World::new("generic",7,NOW);
    world.events[0]["title"]=json!("<b>Fixture Gift</b>");
    world.events.push(event(991028,16,1,8));
    if matches!(flow,ClaimFlow::NoReward){world.pages.get_mut(&16603).unwrap()["aim_list"][0]["status"]=json!(2);}
    let fault=if matches!(flow,ClaimFlow::MissingAck){Fault::MissingAck}else{Fault::None};
    let (service,execution,http)=authority.arena315_into_service().await;
    http.repeat_first_pending_for_fixture(4);
    let free=execution.reward_admission().journal_path.clone();
    let requested=match flow {
        ClaimFlow::Selected=>Some(vec![991027,991029]),
        ClaimFlow::OutsideSaved=>Some(vec![991028]),
        ClaimFlow::EmptySelection=>Some(vec![]),
        _=>None,
    };
    let mut peer=peer.unwrap();
    let caller=async{
        let preview=Box::pin(service.preview_activity_claims(7,7,"ns_300".into(),execution.clone(),service.operation_revision(),requested,None)).await;
        let preview=serde_json::to_value(preview.unwrap_or_else(|err|panic!("{flow:?}: {err}"))).unwrap();
        assert!(states(&free).is_empty(),"{flow:?} reserved during preview");
        let empty=matches!(flow,ClaimFlow::NoReward|ClaimFlow::OutsideSaved|ClaimFlow::EmptySelection);
        assert_eq!(preview["previewOnly"],dry);
        if empty{assert_eq!(preview["rows"],json!([]));}
        else{assert_eq!(preview["rows"],json!([{"bid":991027,"title":"Fixture Gift","available":1}]));}
        if empty||dry{assert!(preview["token"].is_null());}
        else{
            let token:uuid::Uuid=preview["token"].as_str().unwrap().parse().unwrap();
            if matches!(flow,ClaimFlow::ChangedOperation){service.cancel();}
            let result=Box::pin(service.confirm_activity_claims(token,7,7,"ns_300".into(),execution.clone(),service.operation_revision())).await;
            if matches!(flow,ClaimFlow::ChangedOperation){assert!(result.is_err());}
            else{
                let batch=result.unwrap();
                let row=&batch.results[0];
                if matches!(flow,ClaimFlow::MissingAck){assert_eq!(row.kind,Kind::Pending,"{}",row.detail);}
                else{assert_eq!(row.kind,Kind::Completed,"{}",row.detail);assert_eq!(row.done,1);}
            }
            assert!(Box::pin(service.confirm_activity_claims(token,7,7,"ns_300".into(),execution.clone(),service.operation_revision())).await.is_err());
        }
        service.disconnect().await;
    };
    let ((),(),trace)=tokio::join!(caller,actor.unwrap().run(),entry_peer(&mut peer,&mut world,fault,native_started,&source,EntryFault::None));
    let sent=matches!(flow,ClaimFlow::Confirm|ClaimFlow::MissingAck|ClaimFlow::Selected);
    assert_eq!(trace.writes.len(),usize::from(sent),"{flow:?}");
    if sent {
        assert_eq!(trace.writes[0],(16604,json!({"bid":991027,"aim":0,"arg":0})));
        let rows=states(&free);
        assert_eq!(rows.len(),1);
        assert_eq!(rows[0]=="confirmed",!matches!(flow,ClaimFlow::MissingAck));
    } else { assert!(states(&free).is_empty()); }
    if matches!(flow,ClaimFlow::OutsideSaved|ClaimFlow::EmptySelection){
        assert!(!trace.commands.contains(&16601),"{flow:?} read outside its scope");
    }
    assert_eq!(fs::read(source.join("task_params.json")).unwrap(),original);
    assert_eq!(fs::read(protected_path).unwrap(),protected);
 })
}

#[tokio::test]
async fn activity_claim_preview_confirms_only_retained_bid_and_token_cannot_replay(){
 for flow in [ClaimFlow::Confirm,ClaimFlow::PreviewOnly,ClaimFlow::NoReward]{claim_flow(flow).await;}
}

#[tokio::test]
async fn activity_claim_preview_never_repeats_unknown_or_confirms_after_intervening_operation(){
 for flow in [ClaimFlow::MissingAck,ClaimFlow::ChangedOperation]{claim_flow(flow).await;}
}

#[tokio::test]
async fn activity_claim_preview_selected_bids_intersect_saved_bids(){
 for flow in [ClaimFlow::Selected,ClaimFlow::OutsideSaved,ClaimFlow::EmptySelection]{claim_flow(flow).await;}
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum ManualTierFlow { AiliConfirm, AiliLater, DialConfirm, DialLevelChanged, DialWrongReadback, DialMissingAck, DialReopened }

fn manual_world(aili:bool)->(World,u32,u16,u16) {
    let mut world=World::new("generic",7,NOW);
    let (bid,panel,cli,query,command,page,awards)=if aili {
        (97006,112,15,25401,25403,
            json!({"order":2,"score":2000,"rank":1,"count":1,"hp_per":42000,
                "award_info":[{"award_id":1},{"award_id":2}]}),
            std::collections::BTreeMap::from([(39407,2)]))
    } else {
        (97060,106,54,30801,30804,
            json!({"num":20,"holiday_lev":10,"left_diamond_cnt":3,
                "award_list":[{"id":1,"status":1},{"id":2,"status":1}]}),
            std::collections::BTreeMap::from([(2001098,500),(42,1000),(204100100,1000)]))
    };
    let mut advertised=event(bid,panel,cli,11);
    advertised["title"]=json!("<b>Fixture Tier</b>");
    world.events.push(advertised);
    world.pages.insert(query,native(query,page));
    world.awards=awards;
    (world,bid,query,command)
}

fn manual_tier_flow(flow: ManualTierFlow, seed: &Path) -> std::pin::Pin<Box<dyn std::future::Future<Output=()> + '_>> {
    manual_tier_flow_with_source(flow, seed, false)
}

#[inline(never)]
fn manual_tier_flow_with_source(flow:ManualTierFlow, seed:&Path, local:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=()>+'_>> {
    Box::pin(async move {
        let aili=matches!(flow,ManualTierFlow::AiliConfirm|ManualTierFlow::AiliLater);
        let (mut world,bid,query,command)=manual_world(aili);
        let aim=match flow {ManualTierFlow::AiliConfirm=>3,ManualTierFlow::AiliLater=>4,_=>2};
        let tier=ManualActivityTier{bid,aim};
        let mut saved=params("none",false);
        saved["actclaim"]=json!({"bids":[bid,991027],"dry_run":false});
        let source=seed.join("legacy");
        let free=seed.join("free-rewards-v1.sqlite3");
        let reopened=flow==ManualTierFlow::DialReopened;
        let prior=states(&free);
        assert_eq!(prior,if reopened {vec!["attempted".to_string()]} else {vec![]});
        let original_receipt=reopened.then(|| fs::read(&free).unwrap());
        let (authority, mut actor, mut peer, native_started, _temporary) = if local {
            let account = LOCAL_PLAY_ACCOUNTS[usize::from(reopened)];
            let (authority, actor, peer, native_started) = Box::pin(local_play_context(seed, account, NOW)).await;
            (authority, actor, peer, native_started, None)
        } else {
            let f=Box::pin(fixture_as(saved,7,NOW,Some((source.clone(),free.clone())),
                if reopened {"activity-alias"} else {"recruit71"})).await;
            let Fixture {root,authority,actor,peer,native_started,..}=f;
            (authority,actor.unwrap(),peer.unwrap(),native_started,Some(root))
        };
        let original=if local {None} else {Some(fs::read(source.join("task_params.json")).unwrap())};
        let protected_path=_temporary.as_ref().map_or(seed, |directory| directory.path()).join("settings.protected");
        let protected=fs::read(&protected_path).unwrap();
        let (service,execution,http)=authority.arena315_into_service().await;
        // The fixture supplies one version and one license response. The
        // confirmation consumes two more version responses, not a new license.
        if flow!=ManualTierFlow::AiliLater{http.repeat_first_pending_for_fixture(2);}
        let caller=async {
            let preview=Box::pin(service.preview_activity_claims(7,7,"ns_300".into(),
                execution.clone(),service.operation_revision(),Some(vec![bid]),Some(tier))).await;
            let preview=serde_json::to_value(preview.unwrap_or_else(|err|panic!("{flow:?}: {err}"))).unwrap();
            assert_eq!(states(&free),prior,"{flow:?}: preview wrote receipt");
            assert_eq!(preview["previewOnly"],false);
            if flow==ManualTierFlow::AiliLater {
                assert_eq!(preview["rows"],json!([]));
                assert!(preview["token"].is_null());
            } else {
                assert_eq!(preview["rows"],json!([{"bid":bid,"title":"Fixture Tier","aim":aim,"available":1}]));
                let token=preview["token"].as_str().unwrap().parse().unwrap();
                let result=Box::pin(service.confirm_activity_claims(token,7,7,"ns_300".into(),
                    execution.clone(),service.operation_revision())).await;
                if matches!(flow,ManualTierFlow::AiliConfirm|ManualTierFlow::DialConfirm) {
                    let batch=result.unwrap();
                    let row=&batch.results[0];
                    assert_eq!(row.kind,Kind::Completed,"{flow:?}: {}",row.detail);
                    assert_eq!(row.done,1);
                } else if matches!(flow,ManualTierFlow::DialWrongReadback|ManualTierFlow::DialMissingAck|ManualTierFlow::DialReopened) {
                    let batch=result.unwrap();
                    let row=&batch.results[0];
                    assert_eq!(row.kind,Kind::Pending,"{flow:?}: {}",row.detail);
                    assert_eq!(row.done,0);
                } else {
                    let batch=result.unwrap();
                    let row=&batch.results[0];
                    assert_eq!(row.kind,Kind::Failed,"{flow:?}: {}",row.detail);
                    assert_eq!(row.done,0);
                    assert!(row.detail.contains("活动等级已变化"),"{}",row.detail);
                }
                assert!(Box::pin(service.confirm_activity_claims(token,7,7,"ns_300".into(),
                    execution.clone(),service.operation_revision())).await.is_err(),"{flow:?}: replay token accepted");
            }
            service.disconnect().await;
        };
        let fault=if flow==ManualTierFlow::DialMissingAck {Fault::MissingAck} else {Fault::None};
        let extra=match flow {
            ManualTierFlow::DialLevelChanged=>EntryFault::ChangedDialLevel,
            ManualTierFlow::DialWrongReadback=>EntryFault::WrongDialReadback,
            _=>EntryFault::None,
        };
        let ((),(),trace)=tokio::join!(Box::pin(caller),Box::pin(actor.run()),
            entry_peer(&mut peer,&mut world,fault,native_started,&source,extra));
        let expected_states=match flow {
            ManualTierFlow::AiliConfirm|ManualTierFlow::DialConfirm=>vec!["confirmed"],
            ManualTierFlow::DialWrongReadback|ManualTierFlow::DialMissingAck|ManualTierFlow::DialReopened=>vec!["attempted"],
            _=>vec![],
        };
        assert_eq!(states(&free),expected_states,"{flow:?}");
        if let Some(original)=original_receipt {
            assert_eq!(fs::read(&free).unwrap(),original,"{flow:?}: receipt changed after reconnect");
        }
        assert!(trace.commands.contains(&query),"{flow:?}: dedicated page was not read");
        if flow==ManualTierFlow::DialLevelChanged {
            assert!(trace.commands.iter().filter(|&&command| command==query).count()>=2);
        }
        assert!(!trace.commands.contains(&16603),"{flow:?}: read unrelated generic page");
        assert!(!trace.commands.contains(&16602),"{flow:?}: read unrelated claim overview");
        let sent=matches!(flow,ManualTierFlow::AiliConfirm|ManualTierFlow::DialConfirm
            |ManualTierFlow::DialWrongReadback|ManualTierFlow::DialMissingAck);
        let writes=if sent {vec![(command,if aili {json!({})} else {json!({"id":aim})})]} else {vec![]};
        assert_eq!(trace.writes,writes,"{flow:?}");
        let (unused,requests)=http.completed();
        let versions=if flow==ManualTierFlow::AiliLater{1}else{3};
        assert_eq!(unused,0,"{flow:?}: unused policy responses");
        assert_eq!(requests.len(),versions+1,"{flow:?}: policy requests");
        assert_eq!(requests.iter().filter(|url|url.ends_with("/update-policy.json")).count(),versions,
            "{flow:?}: version checks");
        if let Some(original) = original {
            assert_eq!(fs::read(source.join("task_params.json")).unwrap(),original);
        } else {
            assert!(!source.join("task_params.json").exists());
        }
        assert_eq!(fs::read(protected_path).unwrap(),protected);
    })
}

#[tokio::test]
async fn activity_claim_local_workspace_previews_and_confirms_original_tier() {
    for flow in [ManualTierFlow::AiliConfirm, ManualTierFlow::DialConfirm] {
        let workspace = local_play_workspace("actclaim", json!({"dry_run":false}));
        manual_tier_flow_with_source(flow, workspace.path(), true).await;
    }
}

#[tokio::test]
async fn activity_claim_local_workspace_alias_cannot_repeat_sent_unconfirmed_tier() {
    let workspace = local_play_workspace("actclaim", json!({"dry_run":false}));
    manual_tier_flow_with_source(ManualTierFlow::DialMissingAck, workspace.path(), true).await;
    manual_tier_flow_with_source(ManualTierFlow::DialReopened, workspace.path(), true).await;
}

#[tokio::test]
async fn activity_claim_manual_tier_confirms_only_selected_aili_or_dial_reward() {
    for flow in [ManualTierFlow::AiliConfirm,ManualTierFlow::DialConfirm] {
        manual_tier_flow(flow,tempfile::tempdir().unwrap().path()).await;
    }
}

#[tokio::test]
async fn activity_claim_manual_tier_does_not_send_for_non_next_aili_or_changed_dial_level() {
    for flow in [ManualTierFlow::AiliLater,ManualTierFlow::DialLevelChanged] {
        manual_tier_flow(flow,tempfile::tempdir().unwrap().path()).await;
    }
}

#[tokio::test]
async fn activity_claim_manual_tier_leaves_wrong_readback_and_missing_ack_pending_without_replay() {
    manual_tier_flow(ManualTierFlow::DialWrongReadback,tempfile::tempdir().unwrap().path()).await;
    let seed=tempfile::tempdir().unwrap();
    manual_tier_flow(ManualTierFlow::DialMissingAck,seed.path()).await;
    manual_tier_flow(ManualTierFlow::DialReopened,seed.path()).await;
}

struct EntryRun{result:Result<crate::tasks::Batch,String>,trace:Trace,root:tempfile::TempDir,source:PathBuf,free:PathBuf,_seed:Option<tempfile::TempDir>}
#[inline(never)]fn entry_run(key:&'static str,mut world:World,raw:Value,fault:Fault,extra:EntryFault,shared:Option<(PathBuf,PathBuf)>)->std::pin::Pin<Box<dyn std::future::Future<Output=EntryRun>>>{Box::pin(async move{
 let mut saved=params("none",false);saved[key]=raw;if extra==EntryFault::SavedMarker{saved["starup"]=json!({"do":false,"dry_run":false,"standalone_starup":true,"opaque":0});}let seed=shared.is_none().then(||tempfile::tempdir().unwrap());let shared=shared.or_else(||{let root=seed.as_ref().unwrap().path();let source=root.join("legacy");fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&saved).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();Some((source,root.join("free-rewards-v1.sqlite3")))});let alias=if seed.is_some(){"recruit71"}else{"activity-alias"};let f=fixture_as(saved,7,NOW,shared,alias).await;let original=fs::read(f.source.join("task_params.json")).unwrap();let protected=fs::read(f.root.path().join("settings.protected")).unwrap();let Fixture{root,source,authority,actor,peer,native_started,..}=f;
 if key=="starup"{world.events.clear();let page=world.pages.get_mut(&29200).unwrap();if matches!(extra,EntryFault::Unchosen|EntryFault::NoChoices|EntryFault::Source|EntryFault::Day){page["choose_partner_bid"]=json!(0);page["choose_partner_star"]=json!(0);page["islock"]=json!(0);}if matches!(extra,EntryFault::Unlocked|EntryFault::WrongLock){page["choose_partner_bid"]=json!(1001);page["islock"]=json!(0);}if extra==EntryFault::Expired{page["end_time"]=json!(NOW);page["choose_partner_bid"]=json!(0);page["islock"]=json!(0);}world.pages.insert(29201,native(29201,json!({"code":1,"choose_partnerid":0,"partner_list":if extra==EntryFault::NoChoices{vec![]}else{vec![json!({"partner_id":101,"partner_baseid":1001,"partner_star":5,"partner_lev":80}),json!({"partner_id":102,"partner_baseid":1002,"partner_star":5,"partner_lev":80})]}})));}
 let(service,execution,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(1);let free=execution.reward_admission().journal_path.clone();let mut peer=peer.unwrap();let caller=async{let result=service.run_prepared_tasks(vec![key.into()],7,7,"ns_300".into(),execution).await;service.disconnect().await;result};let(result,(),trace)=tokio::join!(caller,actor.unwrap().run(),entry_peer(&mut peer,&mut world,fault,native_started,&source,extra));assert_eq!(http.completed().0,0);assert_eq!(fs::read(source.join("task_params.json")).unwrap(),original);assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),protected);if !result.as_ref().is_ok_and(|batch|batch.results.iter().all(|row|!matches!(row.kind,Kind::Failed|Kind::Pending))){eprintln!("[activity-entry] key={key} tag={} fault={fault:?} extra={extra:?} result={:?} commands={:?} writes={:?}",world.tag,result.as_ref().map(|b|b.results.iter().map(|r|(&r.kind,r.done,&r.detail)).collect::<Vec<_>>()),trace.commands,trace.writes);}EntryRun{result,trace,root,source,free,_seed:seed}
})}
fn states(path:&Path)->Vec<String>{if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='free_reward_receipts')",[],|r|r.get(0)).unwrap();if !present{return vec![];}let mut q=db.prepare("SELECT state FROM free_reward_receipts ORDER BY rowid").unwrap();let rows=q.query_map([],|r|r.get(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();rows}
fn star_options()->Value{json!({"do":true,"dry_run":false,"partner_id":0,"opaque":{"false":false,"zero":0,"null":null}})}
#[tokio::test]async fn activity_entries_starup_prepared_original_choose_lock_claim_counts_only_reward(){for(extra,commands)in[(EntryFault::Unchosen,vec![29202,29203,29204]),(EntryFault::Unlocked,vec![29203,29204]),(EntryFault::None,vec![29204])]{let run=entry_run("starup",World::new("starup",7,NOW),star_options(),Fault::None,extra,None).await;let row=&run.result.unwrap().results[0];assert_eq!(row.kind,Kind::Completed,"{}",row.detail);assert_eq!(row.done,1);assert_eq!(run.trace.writes.iter().map(|v|v.0).collect::<Vec<_>>(),commands);assert!(states(&run.free).iter().all(|s|s=="confirmed"));assert!(!run.trace.commands.contains(&16601));}}
#[tokio::test]async fn activity_entries_starup_requested_partner_uses_exact_saved_id(){let mut raw=star_options();raw["partner_id"]=json!(102);let run=entry_run("starup",World::new("starup",7,NOW),raw,Fault::None,EntryFault::Unchosen,None).await;assert_eq!(run.result.unwrap().results[0].done,1);assert_eq!(run.trace.writes[0],(29202,json!({"partner_id":102})));}
#[tokio::test]async fn activity_entries_starup_preview_disabled_expired_and_empty_options_never_setup(){for(extra,raw)in[(EntryFault::Unchosen,json!({"do":true,"dry_run":true})),(EntryFault::Unchosen,json!({"do":false,"dry_run":false})),(EntryFault::Expired,star_options()),(EntryFault::NoChoices,star_options())]{let run=entry_run("starup",World::new("starup",7,NOW),raw,Fault::None,extra,None).await;assert!(run.trace.writes.is_empty());assert!(states(&run.free).is_empty());if extra==EntryFault::Expired{assert!(!run.trace.commands.contains(&29201));}}}
#[tokio::test]async fn activity_entries_standalone_actclaim_routes_original_generic_and_all_dedicated_free_handlers(){for(tag,done)in[("generic",1),("starup",1),("fixed",1),("monday",1),("myth",1),("honor",1),("victory",1),("diy",1),("selfselect",1),("theme",2),("festival",1)]{let mut options=params(tag,false)["actclaim"].clone();options["dry_run"]=json!(false);let run=entry_run("actclaim",World::new(tag,7,NOW),options,Fault::None,EntryFault::None,None).await;let row=&run.result.unwrap().results[0];assert_eq!(row.kind,Kind::Completed,"{tag}: {}",row.detail);assert_eq!(row.done,done,"{tag}");assert!(states(&run.free).iter().all(|s|s=="confirmed"),"{tag}");}}
#[tokio::test]async fn activity_entries_actclaim_explicit_empty_bids_never_queries_or_claims_other_pages(){let run=entry_run("actclaim",World::new("generic",7,NOW),json!({"bids":[],"dry_run":false}),Fault::None,EntryFault::None,None).await;assert_eq!(run.result.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(!run.trace.commands.contains(&16601));assert!(states(&run.free).is_empty());}
#[tokio::test]async fn activity_entries_actclaim_existing_unlocked_starup_remains_manual_without_selection(){for extra in[EntryFault::None,EntryFault::SavedMarker]{let mut world=World::new("starup",7,NOW);world.pages.get_mut(&29200).unwrap()["islock"]=json!(0);let run=entry_run("actclaim",world,json!({"dry_run":false}),Fault::None,extra,None).await;assert_eq!(run.result.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(!run.trace.commands.contains(&29201));let original:Value=serde_json::from_slice(&fs::read(run.source.join("task_params.json")).unwrap()).unwrap();if extra==EntryFault::SavedMarker{assert_eq!(original["starup"]["standalone_starup"],true);assert_eq!(original["starup"]["do"],false);}}}
#[tokio::test]async fn activity_entries_setup_unknown_restart_alias_never_repeats_selection_or_lock(){let run=entry_run("starup",World::new("starup",7,NOW),star_options(),Fault::MissingAck,EntryFault::Unchosen,None).await;let old=states(&run.free);assert_eq!(run.trace.writes[0].0,29202);assert_eq!(old.len(),1);assert_ne!(old[0],"confirmed");let again=entry_run("starup",World::new("starup",7,NOW),star_options(),Fault::None,EntryFault::Unchosen,Some((run.source.clone(),run.free.clone()))).await;assert!(again.trace.writes.is_empty());assert_eq!(states(&run.free),old);}
#[tokio::test]async fn activity_entries_wrong_lock_resource_refund_role_source_day_and_partial_do_not_confirm(){for(fault,extra)in[(Fault::None,EntryFault::WrongLock),(Fault::NoCredit,EntryFault::None),(Fault::GoldDip,EntryFault::None),(Fault::ForeignRole,EntryFault::None),(Fault::None,EntryFault::Source),(Fault::None,EntryFault::Day),(Fault::PartialReply,EntryFault::None)]{let run=entry_run("starup",World::new("starup",7,NOW),star_options(),fault,extra,None).await;let row=&run.result.unwrap().results[0];assert_eq!(row.done,0,"{fault:?}/{extra:?}");assert!(run.trace.writes.len()<=1,"{fault:?}/{extra:?}");assert!(states(&run.free).iter().all(|s|s!="confirmed"),"{fault:?}/{extra:?}");}}
