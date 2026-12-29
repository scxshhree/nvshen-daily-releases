//! Original type16 GuildModes peer through public prepared PVP wrapper.
use super::*;
async fn pvp_war_peer(
    peer: &mut TcpStream,
    world: &mut GuildWorld,
    fault: GuildFault,
    started: Instant,
    source: &Path,
) -> GuildTrace {
    let mut trace = GuildTrace::default();
    let mut signatures = vec![];
    let mut pending = None::<Value>;
    let mut repeated = 0u32;
    loop {
        let mut header = [0; 4];
        let received = fill(peer, &mut header).await;
        if received == 0 {
            break;
        }
        assert_eq!(received, 4);
        let size = u32::from_be_bytes(header) as usize;
        assert!((2..=1024 * 1024).contains(&size));
        let mut command = [0; 2];
        assert_eq!(fill(peer, &mut command).await, 2);
        let c = u16::from_be_bytes(command);
        let mut body = vec![0; size - 2];
        let received = fill(peer, &mut body).await;
        let complete = received == body.len();
        body.truncate(received);
        if c == 1197 {
            assert!(complete);
            assert_eq!(repeated, 0);
            assert!(pending.is_none());
            let codec = Codec::bundled().unwrap();
            let mut used = 0;
            let value =
                codec::decode_fields(&codec.schema.send["1197"], &body, &mut used, 0).unwrap();
            assert_eq!(used, body.len());
            signatures.push(value.clone());
            pending = Some(value);
            continue;
        }
        let signed = if repeated > 0 {
            assert_eq!(c, 21317);
            assert!(pending.is_none());
            repeated -= 1;
            false
        } else if needs_signature(c) {
            let signature = pending
                .take()
                .expect("one original signature before nonrepeated command");
            let index = signature["idx"].as_u64().unwrap() as u32;
            let time = signature["time"].as_u64().unwrap() as u32;
            assert_eq!(signature, signing_fields(c, index, time));
            if c == 21317 {
                repeated = world.frames - 1;
            }
            true
        } else {
            assert!(pending.is_none());
            false
        };
        let request = Request111 {
            command: c,
            body,
            complete,
            signature: signed,
        };

        let c = request.command;
        if !request.complete {
            trace.partial.push(c);
            break;
        }
        let values = decoded(&request);
        trace.commands.push(c);
        let mut bytes = if domain::MUTATIONS.contains(&c) {
            trace.writes.push((c, values.clone()));
            let bytes = world.begin(c, &values, fault);
            if fault == GuildFault::Source {
                equal_replace(&source.join("task_params.json"));
            }
            bytes
        } else if matches!(c, 20001 | 20019 | 20005) {
            trace.controls.push(c);
            world.control(c, fault)
        } else {
            match c {
                1199 => frame(
                    c,
                    json!({"time":world.now+started.elapsed().as_secs()as u32+if world.writes>0&&fault==GuildFault::Day{86400}else{0}}),
                ),
                10300 => {
                    let mut out = frame(
                        10301,
                        json!({"rid":if world.writes>0&&fault==GuildFault::ForeignRole{99}else{world.rid},"srv_id":"ns_300","name":"Fixture","lev":80,"gid":77,"gsrv_id":"ns_300","guild_lev":3}),
                    );
                    out.extend(frame(10302, world.wallet.clone()));
                    out
                }
                10500..=10503 => frame(c, json!({"volume":1000,"open_times":0,"item_list":[]})),
                11025 if world.groups.is_some() => world
                    .groups
                    .as_ref()
                    .unwrap()
                    .iter()
                    .flat_map(|group| frame(11025, group.clone()))
                    .collect(),
                c if domain::PAGES.contains(&c) => frame(c, world.pages[&c].clone()),
                10906=>frame(c,json!({"open_day":10})),24205=>frame(c,json!({})),12900=>frame(c,values.clone()),_ => panic!("unknown guild query {c}"),
            }
        };
        if domain::MUTATIONS.contains(&c) && fault == GuildFault::Refund {
            let old = world.wallet["gold"].as_u64().unwrap();
            bytes.extend(frame(10305, json!({"assets":[{"label":3,"val":old-100}]})));
            bytes.extend(frame(10305, json!({"assets":[{"label":3,"val":old}]})));
        }
        if peer.write_all(&bytes).await.is_err() {
            break;
        }
    }
    for pair in signatures.windows(2){assert!(pair[0]["idx"].as_u64().unwrap()+1==pair[1]["idx"].as_u64().unwrap(),"continuous original actor signature index");assert!(pair[0]["time"].as_u64()<=pair[1]["time"].as_u64(),"native guarded signature time cannot regress after1199");}
    trace.signatures = signatures;
    trace
}
#[tokio::test]async fn pvp_complete_original_war_one_fight_never_claims_box_or_uses_saved_two_fight_limit(){
 let params=json!({"arena":options235(0),"pvp":{"fight":true,"dry_run":false,"only":["guildwar"],"show_rank":false},"guildwar":{"fight":false,"claim_box":true,"difficulty":3,"max_fight":2,"opaque":{"off":false,"zero":0}}});let seed=tempfile::tempdir().unwrap();let source=seed.path().join("legacy");fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&params).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();let fixture=fixture_as(params,7,NOW,Some((source,seed.path().join("free-rewards-v1.sqlite3"))),"recruit71").await;let original=fs::read(fixture.source.join("task_params.json")).unwrap();let Fixture{root:_root,source,authority,mut actor,mut peer,native_started,..}=fixture;
 // Complete current role/guild data enters through the actual original TCP.
 let mut peer=peer.take().unwrap();let mut bytes=frame(10301,native(10301,json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80,"gid":77,"gsrv_id":"ns_300","guild_lev":3})));bytes.extend(frame(10302,native(10302,json!({"lev":80,"gold":10000,"red_gold":10,"coin":100000,"energy":100,"energy_max":50000}))));peer.write_all(&bytes).await.unwrap();let held_actor=actor.as_mut().unwrap();let input=held_actor.stonedun_reads.input_counter();for expected in[10301,10302]{let packet=stonedun_native_read::read_observed_packet(&mut held_actor.stream,&mut held_actor.buffer,&held_actor.codec,&mut held_actor.sequence,&input).await.unwrap();assert_eq!(packet.command,expected);held_actor.remember(packet).unwrap();}
 let(service,execution,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(1);let mut world=GuildWorld::new("guildwar");let call=async{let result=service.run_prepared_tasks(vec!["pvp".into()],7,7,"ns_300".into(),execution).await;service.disconnect().await;result};let(result,(),trace)=tokio::join!(Box::pin(call),Box::pin(actor.take().unwrap().run()),Box::pin(pvp_war_peer(&mut peer,&mut world,GuildFault::None,native_started,&source)));assert_eq!(http.completed().0,0);assert_eq!(fs::read(source.join("task_params.json")).unwrap(),original);let batch=result.unwrap();let row=&batch.results[0];assert_eq!(row.kind,Kind::Completed,"{}",row.detail);assert_eq!(row.done,1);assert_eq!(trace.writes.iter().map(|(c,_)|*c).collect::<Vec<_>>(),[24202]);assert_eq!(trace.writes[0].1,json!({"pos":1,"hp":1,"flag":0}));let db=Connection::open_with_flags(source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let raw:String=db.query_row("SELECT record_json FROM guild_modes_attempts_v1",[],|r|r.get(0)).unwrap();let raw:Value=serde_json::from_str(&raw).unwrap();assert_eq!(raw["state"],"complete");assert_eq!(raw["before"]["options"]["params"]["max_fight"],1);assert_eq!(raw["before"]["options"]["params"]["__pvpDelegation"]["savedChild"]["max_fight"],2);assert!(!trace.commands.iter().any(|c|[24221,24205,12900,20022,20062].contains(c)));
}
