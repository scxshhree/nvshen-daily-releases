//! Current savedStore/Context/Actor/TCP tests; every observed request must be read-only.
use super::*;
use crate::public_profile::Current;
use crate::shop_catalog::{Query, ShopKind, Snapshot as CatalogSnapshot};
use std::{future::Future, pin::Pin};
#[derive(Clone, Copy, PartialEq, Eq)]
enum CatalogFault {
    None,
    WrongShop,
    DuplicateShopReply,
    WrongShopItem,
    PartialShopReply,
    RoleChangedAtShop,
    ShopRefreshed,
}
// Reuse the owning complete native-schema builder used by this saved Actor harness.
// Every supplied fixture field must survive unchanged; unknown/typo fields are refused.
// The original frame() still independently asserts exact encode/decode equality.
fn catalog_frame(command: u16, supplied: Value) -> Vec<u8> {
    fn retained(complete: &Value, supplied: &Value) {
        match supplied {
            Value::Object(fields) => {
                for (key, value) in fields {
                    let found = complete
                        .get(key)
                        .unwrap_or_else(|| panic!("unknown fixture field {key}"));
                    retained(found, value)
                }
            }
            Value::Array(rows) => {
                let found = complete.as_array().expect("native fixture array");
                assert_eq!(found.len(), rows.len());
                for (a, b) in found.iter().zip(rows) {
                    retained(a, b)
                }
            }
            _ => assert_eq!(complete, supplied, "explicit native fixture value changed"),
        }
    }
    let complete = native(command, supplied.clone());
    retained(&complete, &supplied);
    frame(command, complete)
}
async fn catalog_peer(peer: &mut TcpStream, fault: CatalogFault) -> Vec<(u16, Value)> {
    let mut trace = Vec::new();
    loop {
        let mut head = [0; 4];
        if peer.read_exact(&mut head).await.is_err() {
            break;
        }
        let count = u32::from_be_bytes(head) as usize;
        assert!((2..1024 * 1024).contains(&count));
        let mut bytes = vec![0; count];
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
        trace.push((command, request.clone()));
        let reply = match command {
            13403 => {
                let asked = request["type"].as_u64().unwrap();
                let owner = if fault == CatalogFault::WrongShop {
                    9
                } else {
                    asked
                };
                let row = |id| json!({"order":id,"item_id":3,"item_num":2,"pay_type":1,"price":50,"discount":40,"has_buy":0});
                let rows = if fault == CatalogFault::WrongShopItem {
                    vec![row(1), row(1)]
                } else {
                    vec![row(1), row(2)]
                };
                let packet = catalog_frame(
                    command,
                    json!({"code":1,"type":owner,"msg":"","num":2,"count":0,"free_count":5,"refresh_time":0,"item_list":rows}),
                );
                let mut output = packet.clone();
                if fault == CatalogFault::DuplicateShopReply {
                    output.extend_from_slice(&packet);
                }
                if fault == CatalogFault::PartialShopReply {
                    output.pop();
                    peer.write_all(&output).await.unwrap();
                    peer.shutdown().await.unwrap();
                    break;
                }
                if fault == CatalogFault::RoleChangedAtShop {
                    output.extend_from_slice(&catalog_frame(
                        10301,
                        json!({"rid":8,"srv_id":"ns_300","name":"Other","lev":80}),
                    ));
                }
                if fault == CatalogFault::ShopRefreshed {
                    output.extend_from_slice(&catalog_frame(
                        13420,
                        json!({"type":4,"count":1,"free_count":4,"refresh_time":0}),
                    ));
                }
                output
            }
            16660 => catalog_frame(command, json!({"holiday_exchanges":[]})),
            _ => panic!("unexpected catalog operation {command}"),
        };
        if peer.write_all(&reply).await.is_err() {
            break;
        }
    }
    trace
}

type CatalogRun = (Result<CatalogSnapshot, String>, Vec<(u16, Value)>);
type CatalogRunFuture = Pin<Box<dyn Future<Output = CatalogRun>>>;

fn catalog_run(shop: ShopKind, fault: CatalogFault) -> CatalogRunFuture {
    // Keep the large Actor fixture out of each test's async stack frame.
    Box::pin(catalog_run_inner(shop, fault))
}

async fn catalog_run_inner(shop: ShopKind, fault: CatalogFault) -> CatalogRun {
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
    let actor = actor.unwrap();
    let call = async {
        let result = service
            .query_shop_catalog(Query {
                current: Current {
                    generation: 7,
                    rid: 7,
                    server_id: "ns_300".into(),
                },
                shop,
            })
            .await;
        service.disconnect().await;
        result
    };
    let (result, (), trace) = tokio::join!(
        Box::pin(call),
        Box::pin(actor.run()),
        Box::pin(catalog_peer(&mut peer, fault))
    );
    assert_eq!(http.completed().0, 0);
    (result, trace)
}
#[tokio::test]
async fn shop_catalog119_current_character_editor_reads_exactly_one_or_eight_native_pages_never_writes(
) {
    for shop in [ShopKind::Blackshop, ShopKind::Exchange] {
        let (result, trace) = catalog_run(shop, CatalogFault::None).await;
        let data = result.unwrap();
        let offers = data.shop_offers;
        let expected = if shop == ShopKind::Blackshop {
            vec![(13403, json!({"type":4}))]
        } else {
            crate::shop_purchase::SHOPS
                .into_iter()
                .map(|id| (13403, json!({"type":id})))
                .chain(std::iter::once((16660, json!({}))))
                .collect()
        };
        assert_eq!(trace, expected);
        assert_eq!(
            offers.len(),
            if shop == ShopKind::Blackshop { 2 } else { 14 }
        );
        assert_eq!(offers[0].rewards[0].id, 3);
        assert_eq!(offers[1].rewards[0].id, 3);
        assert_eq!(data.sources.len(), 1);
        assert!(data.sources[0].ok);
        assert_eq!(data.sources[0].returned, offers.len());
    }
}
#[tokio::test]
async fn shop_catalog119_current_character_editor_rejects_duplicate_partial_wrong_and_role_switched_native_replies(
) {
    for fault in [
        CatalogFault::WrongShop,
        CatalogFault::DuplicateShopReply,
        CatalogFault::WrongShopItem,
        CatalogFault::PartialShopReply,
        CatalogFault::RoleChangedAtShop,
        CatalogFault::ShopRefreshed,
    ] {
        let (result, trace) = catalog_run(ShopKind::Blackshop, fault).await;
        assert!(result.is_err());
        assert_eq!(trace, [(13403, json!({"type":4}))]);
    }
}
