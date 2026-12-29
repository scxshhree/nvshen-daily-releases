//! Child of the existing saved Store/Authority/Actor/TCP fixture. No fabricated result.
use super::*;
use crate::formation::{self as f, Apply, Input, Mode, State};
#[derive(Clone, Copy, PartialEq, Eq)]
enum FormationFault {
    None,
    MissingAck,
    PartialAck,
    WrongPost,
    ForeignRole,
    ChangedBase,
    DuplicateRoster,
    CancelAfterAck,
    UpdatedLevel,
    InvalidAssets,
    ConflictingLevel,
}
fn formation_frame(command: u16, value: Value) -> Vec<u8> {
    let codec = Codec::bundled().unwrap();
    let value = native(command, value);
    let body = codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    codec::frame(command, &body).unwrap()
}
fn base(mode: Mode) -> State {
    let spec = mode.spec();
    let team = json!({"formation_type":1,"hallows_id":0,"pos_info":[if mode.flagged(){json!({"pos":1,"id":1,"flag":0})}else{json!({"pos":1,"id":1})}]});
    let value = if spec["kind"] == "common" {
        let mut v = team;
        v["type"] = spec["type"].clone();
        v
    } else if spec["kind"] == "heaven" {
        let rows = (1..=spec["htype"].as_u64().unwrap())
            .map(|order| {
                let mut t = team.clone();
                t["order"] = json!(order);
                t["pos_info"][0]["id"] = json!(order);
                t
            })
            .collect::<Vec<_>>();
        json!({"type":spec["htype"],"formations":rows})
    } else {
        team
    };
    State::parse(mode, &value).unwrap()
}
fn formation_reply(state: &State) -> Value {
    let mut v = state.body().unwrap();
    if state.mode.spec()["kind"] != "heaven" {
        v.as_object_mut().unwrap().remove("order");
    }
    v
}
async fn formation_peer(
    peer: &mut TcpStream,
    mode: Mode,
    rid: u32,
    now: u32,
    started: Instant,
    fault: FormationFault,
    stopped: &CancellationToken,
) -> Vec<(u16, Value)> {
    let mut state = base(mode);
    let mut writes = Vec::new();
    let mut queries = 0;
    loop {
        let mut head = [0; 4];
        if peer.read_exact(&mut head).await.is_err() {
            break;
        }
        let size = u32::from_be_bytes(head) as usize;
        assert!((2..1024 * 1024).contains(&size));
        let mut bytes = vec![0; size];
        if peer.read_exact(&mut bytes).await.is_err() {
            break;
        }
        let command = u16::from_be_bytes(bytes[..2].try_into().unwrap());
        if command == 1197 {
            continue;
        }
        let request = decoded(&Request111 {
            command,
            body: bytes[2..].to_vec(),
            complete: true,
            signature: needs_signature(command),
        });
        let reply = match command {
            1199 => formation_frame(1199, json!({"time":now+started.elapsed().as_secs()as u32})),
            11025 => {
                let hero = json!({"partner_id":1,"bid":1001,"lev":80,"star":5,"power":100});
                let rows = if fault == FormationFault::DuplicateRoster {
                    vec![hero.clone(), hero]
                } else {
                    vec![
                        hero,
                        json!({"partner_id":2,"bid":1002,"lev":80,"star":5,"power":90}),
                        json!({"partner_id":3,"bid":1003,"lev":80,"star":5,"power":80}),
                    ]
                };
                let mut reply = formation_frame(
                    11025,
                    json!({"num":100,"sort_type":0,"buy_num":0,"partners":rows}),
                );
                if fault == FormationFault::ForeignRole {
                    reply.extend(formation_frame(
                        10301,
                        json!({"rid":99,"srv_id":"ns_300","name":"Foreign","lev":80}),
                    ));
                }
                reply
            }
            28613 => formation_frame(
                28613,
                json!({"partners":[{"flag":0,"partner_id":1,"bid":1001,"lev":80,"star":5,"power":100,"hp_per":100},{"flag":1,"partner_id":1,"bid":1002,"lev":80,"star":5,"power":90,"hp_per":100}]}),
            ),
            24100 => {
                let mut reply=formation_frame(24100,json!({"hallows":[]}));
                if fault==FormationFault::UpdatedLevel {
                    reply.extend(formation_frame(10301,json!({"rid":rid,"srv_id":"ns_300","name":"Fixture","lev":83})));
                }
                if matches!(fault,FormationFault::UpdatedLevel|FormationFault::ConflictingLevel) {
                    reply.extend(formation_frame(10302,json!({"lev":83,"gold":5000,"red_gold":0,"coin":100000})));
                }
                if fault==FormationFault::InvalidAssets {
                    reply.extend(codec::frame(10302,&[0]).unwrap());
                }
                reply
            }
            11211 | 25210 | 28612 => {
                queries += 1;
                if fault == FormationFault::ChangedBase && queries >= 3 {
                    state.teams[0].hallows = 77;
                }
                formation_frame(command, formation_reply(&state))
            }
            11212 | 25211 | 28611 => {
                assert_eq!(command, mode.command().unwrap());
                writes.push((command, request.clone()));
                if fault != FormationFault::WrongPost {
                    state = State::parse(mode, &request).unwrap();
                }
                if fault == FormationFault::MissingAck {
                    let _ = peer.shutdown().await;
                    break;
                }
                let reply = formation_frame(
                    command,
                    if command == 28611 {
                        json!({"flag":1,"msg":""})
                    } else if command == 11212 {
                        json!({"code":1,"msg":"","type":mode.spec()["type"]})
                    } else {
                        json!({"code":1,"msg":""})
                    },
                );
                if fault == FormationFault::PartialAck {
                    peer.write_all(&reply[..reply.len() - 1]).await.unwrap();
                    let _ = peer.shutdown().await;
                    break;
                }
                reply
            }
            _ => panic!("unexpected formation wire command {command}"),
        };
        if peer.write_all(&reply).await.is_err() {
            break;
        }
        if matches!(command, 11212 | 25211 | 28611) && fault == FormationFault::CancelAfterAck {
            stopped.cancel();
        }
    }
    writes
}
struct FormationRun {
    root: tempfile::TempDir,
    source: PathBuf,
    settings: Store,
    query: Result<f::Editor, String>,
    result: Result<f::Applied, String>,
    writes: Vec<(u16, Value)>,
}
async fn formation_run(
    mode: Mode,
    fault: FormationFault,
    rid: u32,
    now: u32,
    shared: Option<(PathBuf, PathBuf, Store)>,
    alias: &str,
) -> FormationRun {
    let imported = shared
        .as_ref()
        .map(|(source, free, _)| (source.clone(), free.clone()));
    let fixture = fixture_as(params("none", true), rid, now, imported, alias).await;
    let Fixture {
        root,
        source,
        settings,
        authority,
        actor,
        peer,
        native_started,
        ..
    } = fixture;
    let settings = shared.map_or(settings, |(_, _, saved)| saved);
    let before = fs::read(source.join("task_params.json")).unwrap();
    let protected = settings.snapshot().unwrap().revision;
    let (service, _execution, http) = authority.arena315_into_service().await;
    http.repeat_first_pending_for_fixture(1);
    let input = Input {
        generation: 7,
        rid,
        server_id: "ns_300".into(),
        revision: protected.clone(),
        mode,
    };
    let mut peer = peer.unwrap();
    let stopped = CancellationToken::new();
    let caller = async {
        let query = service
            .query_formation(settings.clone(), input.clone())
            .await;
        let result = if let Ok(editor) = &query {
            let mut target = editor.state.teams.clone();
            if mode.flagged() {
                target[0].positions[0].flag = Some(1);
            } else if target.len() > 1 {
                target[0].positions[0].id = 3;
            } else {
                target[0].positions[0].id = 2;
            }
            let operation = service.apply_formation(
                settings.clone(),
                Apply {
                    input: input.clone(),
                    base: editor.state.clone(),
                    target,
                },
            );
            tokio::pin!(operation);
            tokio::select! {biased;result=&mut operation=>result,_=stopped.cancelled()=>{service.cancel();operation.await}}
        } else {
            Err("query failed before any formation write".into())
        };
        service.disconnect().await;
        (query, result)
    };
    let ((query, result), (), writes) = tokio::join!(
        Box::pin(caller),
        Box::pin(actor.unwrap().run()),
        Box::pin(formation_peer(
            &mut peer,
            mode,
            rid,
            now,
            native_started,
            fault,
            &stopped
        ))
    );
    assert_eq!(fs::read(source.join("task_params.json")).unwrap(), before);
    assert_eq!(settings.snapshot().unwrap().revision, protected);
    // Failed queries consume only one policy; successful query+apply consume two.
    assert_eq!(http.completed().0, usize::from(query.is_err()));
    FormationRun {
        root,
        source,
        settings,
        query,
        result,
        writes,
    }
}
#[tokio::test]
async fn formation_hallows_refresh_uses_only_original_read_and_refuses_a_foreign_role() {
    let fixture = fixture_as(params("none", true), 7, NOW, None, "recruit71").await;
    let Fixture { settings, authority, actor, peer, .. } = fixture;
    let (service, _execution, _http) = authority.arena315_into_service().await;
    let revision = settings.snapshot().unwrap().revision;
    let input = Input {
        generation: 7,
        rid: 7,
        server_id: "ns_300".into(),
        revision: revision.clone(),
        mode: Mode::Arena,
    };
    let caller = async {
        let mut wrong = input.clone();
        wrong.rid = 99;
        assert!(service.query_formation_hallows(settings.clone(), wrong).await.is_err());
        let mut read_only_mode = input.clone();
        read_only_mode.mode = Mode::Labyrinth;
        assert!(service.query_formation_hallows(settings.clone(), read_only_mode).await.is_err());
        let response = service.query_formation_hallows(settings.clone(), input).await.unwrap();
        assert_eq!(response.input.rid, 7);
        assert_eq!(response.input.revision, revision);
        assert_eq!(response.hallows.len(), 1);
        assert_eq!((response.hallows[0].id, response.hallows[0].step), (2, 3));
        assert_eq!(settings.snapshot().unwrap().revision, revision);
        service.disconnect().await;
    };
    let server = async {
        let mut peer = peer.unwrap();
        let mut commands = Vec::new();
        let mut head = [0; 4];
        while peer.read_exact(&mut head).await.is_ok() {
            let size = u32::from_be_bytes(head) as usize;
            assert!((2..1024 * 1024).contains(&size));
            let mut frame = vec![0; size];
            peer.read_exact(&mut frame).await.unwrap();
            let command = u16::from_be_bytes(frame[..2].try_into().unwrap());
            match command {
                1197 => continue,
                1199 => peer.write_all(&formation_frame(1199, json!({"time":NOW}))).await.unwrap(),
                24100 => {
                    commands.push(command);
                    peer.write_all(&formation_frame(24100, json!({"hallows":[{"id":2,"step":3}]}))).await.unwrap();
                }
                _ => panic!("unexpected wire command {command}"),
            }
        }
        assert_eq!(commands, [24100]);
    };
    tokio::time::timeout(
        Duration::from_secs(20),
        async { tokio::join!(Box::pin(caller), Box::pin(actor.unwrap().run()), Box::pin(server)); },
    ).await.expect("read-only hallow refresh did not finish");
}

#[tokio::test]
async fn formation_common_heaven_and_planes_native_tcp_save_is_independently_confirmed() {
    for mode in [Mode::Arena, Mode::Heavenboss, Mode::Planes] {
        let run = formation_run(mode, FormationFault::None, 7, NOW, None, "recruit71").await;
        assert_eq!(run.query.unwrap().level,80);
        let result = run.result.unwrap();
        assert!(result.changed);
        assert_eq!(run.writes.len(), 1);
        assert_eq!(run.writes[0].0, mode.command().unwrap());
        let path = run.root.path().join("free-rewards-v1.sqlite3");
        let rows = f::receipts::read(&path, 7, "ns_300").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].state, "confirmed");
    }
}
#[tokio::test]
async fn formation_current_level_uses_same_session_pushes_and_rejects_invalid_or_conflicting_assets() {
    let updated=formation_run(Mode::Arena,FormationFault::UpdatedLevel,7,NOW,None,"recruit71").await;
    assert_eq!(updated.query.unwrap().level,83);
    assert!(updated.result.unwrap().changed);
    for fault in [FormationFault::InvalidAssets,FormationFault::ConflictingLevel] {
        let run=formation_run(Mode::Arena,fault,7,NOW,None,"recruit71").await;
        let error=run.query.unwrap_err();
        assert!(error.contains(if fault==FormationFault::InvalidAssets{"完整的角色资产"}else{"等级或身份"}),"{error}");
        assert!(run.writes.is_empty());
    }
}
#[tokio::test]
async fn formation_partial_or_missing_ack_and_wrong_post_state_stay_unknown_without_retry() {
    for fault in [
        FormationFault::MissingAck,
        FormationFault::PartialAck,
        FormationFault::WrongPost,
        FormationFault::CancelAfterAck,
    ] {
        let run = formation_run(Mode::Arena, fault, 7, NOW, None, "recruit71").await;
        assert!(run.result.is_err());
        assert_eq!(run.writes.len(), 1);
        let rows = f::receipts::read(
            &run.root.path().join("free-rewards-v1.sqlite3"),
            7,
            "ns_300",
        )
        .unwrap();
        assert_eq!(rows[0].state, "attempted");
    }
}
#[tokio::test]
async fn formation_same_rid_account_alias_on_next_day_observes_unknown_and_sends_zero() {
    let first = formation_run(
        Mode::Arena,
        FormationFault::MissingAck,
        7,
        NOW,
        None,
        "recruit71",
    )
    .await;
    let free = first.root.path().join("free-rewards-v1.sqlite3");
    assert_eq!(first.writes.len(), 1);
    let second = formation_run(
        Mode::Arena,
        FormationFault::None,
        7,
        NOW + 86400,
        Some((first.source.clone(), free.clone(), first.settings.clone())),
        "formation-alias",
    )
    .await;
    assert!(second.result.is_err());
    assert!(second.writes.is_empty());
    assert_eq!(f::receipts::read(&free, 7, "ns_300").unwrap().len(), 1);
}
#[tokio::test]
async fn formation_duplicate_roster_foreign_role_or_changed_base_is_zero_write() {
    for fault in [
        FormationFault::DuplicateRoster,
        FormationFault::ForeignRole,
        FormationFault::ChangedBase,
    ] {
        let run = formation_run(Mode::Arena, fault, 7, NOW, None, "recruit71").await;
        assert!(run.result.is_err());
        assert!(run.writes.is_empty());
    }
}
