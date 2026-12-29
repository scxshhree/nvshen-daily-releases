//! Existing saved Store/AccountGuard/Context/Actor loopback harness; no live site.
use super::*;
use crate::public_profile::{self as p, Current, Query, SearchQuery, Target};
#[derive(Clone, Copy, PartialEq, Eq)]
enum ProfileFault {
    None,
    WrongTarget,
    WrongPartner,
    PartialPartner,
    ForeignCurrent,
    WrongRank,
    PartialTotem,
}
fn profile_shape(fields: &[crate::codec::Field], value: &Value) -> Value {
    fields
        .iter()
        .map(|field| {
            let supplied = value.get(&field.name);
            let result = if field.kind == "array" {
                Value::Array(
                    supplied
                        .and_then(Value::as_array)
                        .map(|rows| {
                            rows.iter()
                                .map(|row| profile_shape(&field.fields, row))
                                .collect()
                        })
                        .unwrap_or_default(),
                )
            } else {
                supplied.cloned().unwrap_or_else(|| {
                    if field.kind == "string" {
                        json!("")
                    } else {
                        json!(0)
                    }
                })
            };
            (field.name.clone(), result)
        })
        .collect()
}
pub(super) fn profile_frame(command: u16, value: Value) -> Vec<u8> {
    let native = p::native::codec().unwrap();
    let codec = if native.schema.recv.contains_key(&command.to_string()) {
        &native
    } else {
        Codec::bundled().unwrap()
    };
    let fields = &codec.schema.recv[&command.to_string()];
    let value = profile_shape(fields, &value);
    let body = crate::codec::encode_fields(fields, &value, 0).unwrap();
    crate::codec::frame(command, &body).unwrap()
}
async fn profile_peer(peer: &mut TcpStream, target: &Target, fault: ProfileFault) -> Vec<u16> {
    let mut trace = Vec::new();
    loop {
        let mut header = [0; 4];
        if peer.read_exact(&mut header).await.is_err() {
            break;
        }
        let len = u32::from_be_bytes(header) as usize;
        assert!((2..1024 * 1024).contains(&len));
        let mut bytes = vec![0; len];
        if peer.read_exact(&mut bytes).await.is_err() {
            break;
        }
        let command = u16::from_be_bytes(bytes[..2].try_into().unwrap());
        if command == 1197 {
            continue;
        }
        trace.push(command);
        assert!(
            [10315, 11061, 31626, 31500, 13314, 13300, 20201, 25601, 24309, 12900]
                .contains(&command),
            "non-public-read command {command}"
        );
        let native = p::native::codec().unwrap();
        let mut used = 0;
        let request = crate::codec::decode_fields(
            &native.schema.send[&command.to_string()],
            &bytes[2..],
            &mut used,
            0,
        )
        .unwrap();
        assert_eq!(used, bytes.len() - 2);
        let reply = match command {
            10315 => {
                assert_eq!(request, json!({"rid":target.rid,"srv_id":target.server}));
                profile_frame(
                    command,
                    json!({"rid":target.rid,"srv_id":if fault==ProfileFault::WrongTarget{"ns_999"}else{target.server.as_str()},"name":"Target","gname":"Guild","lev":80,"power":4294967295u32,"is_show_vip":0,"vip_lev":99,"partner_list":[{"id":11,"bid":1001,"lev":80,"star":5,"quality":3,"awaken_lev":1}],"room_partner_list":[{"id":11,"bid":1001,"lev":80,"star":5,"quality":3,"awaken_lev":1}]}),
                )
            }
            11061 => {
                assert_eq!(
                    request,
                    json!({"r_rid":target.rid,"r_srvid":target.server,"partner_id":11})
                );
                let mut hero = json!({"r_rid":target.rid,"r_srvid":target.server,"partner_id":11,"bid":if fault==ProfileFault::WrongPartner{1002}else{1001},"lev":80,"star":5,"power":4294967295u32,"eqms":[{"id":1,"base_id":72001,"type":2}]});
                for key in p::ATTRS {
                    hero[*key] = json!(4294967295u32);
                }
                let reply = profile_frame(command, hero);
                if fault == ProfileFault::PartialPartner {
                    let body = &reply[6..reply.len() - 1];
                    crate::codec::frame(command, body).unwrap()
                } else {
                    reply
                }
            }
            31626 => {
                assert_eq!(
                    request,
                    json!({"rid":target.rid,"srv_id":target.server,"partner_id":11})
                );
                let mut reply = profile_frame(
                    command,
                    json!({"rid":target.rid,"srv_id":target.server,"partner_id":11,"fishing_list":[{"slot_id":1,"fish_id":1,"star":5}]}),
                );
                if fault == ProfileFault::ForeignCurrent {
                    reply.extend(profile_frame(
                        10301,
                        json!({"rid":99,"srv_id":"ns_300","name":"Foreign","lev":80}),
                    ));
                }
                reply
            }
            31500 => {
                assert_eq!(
                    target,
                    &Target {
                        rid: 7,
                        server: "ns_300".into()
                    }
                );
                assert_eq!(request, json!({}));
                let reply=profile_frame(
                    command,
                    json!({"level":9,"army_list":[{"army_id":1,"star":2}],"army_deployment_list":[{"army_id":1,"pos":3}]}),
                );
                if fault==ProfileFault::PartialTotem{crate::codec::frame(command,&reply[6..reply.len()-1]).unwrap()}else{reply}
            }
            13314 => {
                assert_eq!(request, json!({"name":"Test"}));
                profile_frame(
                    command,
                    json!({"role_list":[{"rid":7,"srv_id":"ns_301","name":"TEST","lev":80,"power":1}]}),
                )
            }
            13300 => profile_frame(command, json!({"friend_list":[]})),
            20201 | 25601 => profile_frame(command, json!({"f_list":[]})),
            24309 => profile_frame(command, json!({"rank_list":[]})),
            12900 => profile_frame(
                command,
                json!({"type":request["type"],"start":request["start"],"num":request["num"],"is_cluster":if fault==ProfileFault::WrongRank{json!(7)}else{request["is_cluster"].clone()},"rank_list":[{"rid":99,"srv_id":"ns_301","name":"Ｔｅｓｔ","lev":80,"val1":"90071992547409931234567890","val2":"0","val3":"0","desc":"native"}]}),
            ),
            _ => unreachable!(),
        };
        if peer.write_all(&reply).await.is_err() {
            break;
        }
    }
    trace
}
async fn profile_query_run(
    target: Target,
    fault: ProfileFault,
) -> (Result<p::Profile, String>, Vec<u16>) {
    let f = fixture_as(params("none", true), 7, NOW, None, "recruit71").await;
    let Fixture {
        root: _root,
        source: _,
        settings: _,
        authority,
        actor,
        peer,
        ..
    } = f;
    let (service, _execution, http) = authority.arena315_into_service().await;
    let mut peer = peer.unwrap();
    let current = Current {
        generation: 7,
        rid: 7,
        server_id: "ns_300".into(),
    };
    let call = async {
        let result = service
            .query_public_profile(Query {
                current,
                target: target.clone(),
            })
            .await;
        service.disconnect().await;
        result
    };
    let (result, (), trace) = tokio::join!(
        Box::pin(call),
        Box::pin(actor.unwrap().run()),
        Box::pin(profile_peer(&mut peer, &target, fault))
    );
    assert_eq!(http.completed().0, 0);
    (result, trace)
}
#[tokio::test]
async fn public_profile_same_rid_different_server_and_own_totem_use_exact_native_targets() {
    let (result, trace) = profile_query_run(
        Target {
            rid: 7,
            server: "ns_301".into(),
        },
        ProfileFault::None,
    )
    .await;
    let profile = result.unwrap();
    assert_eq!(trace, vec![10315, 11061, 31626]);
    assert!(profile.totems.is_none());
    assert_eq!(profile.partners.len(), 1);
    assert_eq!(profile.partners[0].display_sources.len(), 2);
    assert_eq!(
        profile
            .detail
            .unwrap()
            .attributes
            .iter()
            .find(|a| a.key == "crit_rate")
            .unwrap()
            .text,
        "429496729.5%"
    );
    assert!(profile.vip.is_none());
    let (result, trace) = profile_query_run(
        Target {
            rid: 7,
            server: "ns_300".into(),
        },
        ProfileFault::None,
    )
    .await;
    let profile = result.unwrap();
    assert_eq!(trace, vec![10315, 31500, 11061, 31626]);
    assert_eq!(profile.totem_level, Some(9));
    assert_eq!(profile.totems.unwrap()[0].position, Some(3));
}
#[tokio::test]
async fn public_profile_wrong_public_target_partner_species_partial_reply_and_changed_current_fail_without_writes(
) {
    for fault in [
        ProfileFault::WrongTarget,
        ProfileFault::WrongPartner,
        ProfileFault::PartialPartner,
        ProfileFault::ForeignCurrent,
    ] {
        let (result, trace) = profile_query_run(
            Target {
                rid: 7,
                server: "ns_301".into(),
            },
            fault,
        )
        .await;
        assert!(result.is_err());
        assert!(trace.iter().all(|c| [10315, 11061, 31626].contains(c)));
    }
}
#[tokio::test]
async fn public_profile_malformed_own_totem_is_a_missing_source_without_publishing_partial_totems(){
    let(result,trace)=profile_query_run(Target{rid:7,server:"ns_300".into()},ProfileFault::PartialTotem).await;
    let profile=result.unwrap();assert!(profile.totems.is_none()&&profile.totem_level.is_none());assert_eq!(profile.totem_status,"当前角色图腾资料未返回");assert_eq!(trace,vec![10315,31500,11061,31626]);
}
async fn profile_search_run(fault: ProfileFault) -> p::Search {
    let f = fixture_as(params("none", true), 7, NOW, None, "recruit71").await;
    let Fixture {
        root: _root,
        authority,
        actor,
        peer,
        ..
    } = f;
    let (service, _execution, http) = authority.arena315_into_service().await;
    let mut peer = peer.unwrap();
    let target = Target {
        rid: 7,
        server: "ns_301".into(),
    };
    let call = async {
        let result = service
            .search_public_nickname(SearchQuery {
                current: Current {
                    generation: 7,
                    rid: 7,
                    server_id: "ns_300".into(),
                },
                nickname: "Test".into(),
                server_filter: None,
                fuzzy: true,
            })
            .await;
        service.disconnect().await;
        result
    };
    let (result, (), trace) = tokio::join!(
        Box::pin(call),
        Box::pin(actor.unwrap().run()),
        Box::pin(profile_peer(&mut peer, &target, fault))
    );
    assert_eq!(http.completed().0, 0);
    assert_eq!(trace, vec![13314, 13300, 20201, 25601, 24309, 12900, 12900]);
    result.unwrap()
}
#[tokio::test]
async fn public_profile_rank_native_override_retains_huge_decimal_and_partial_source_status() {
    let result = profile_search_run(ProfileFault::None).await;
    assert_eq!(result.candidates.len(), 2);
    assert_eq!(
        result
            .candidates
            .iter()
            .find(|c| c.target.rid == 99)
            .unwrap()
            .power,
        "90071992547409931234567890"
    );
    assert!(result.sources.iter().all(|s| s.ok));
    let partial = profile_search_run(ProfileFault::WrongRank).await;
    assert_eq!(partial.candidates.len(), 1);
    assert_eq!(partial.sources.iter().filter(|s| !s.ok).count(), 2);
}
