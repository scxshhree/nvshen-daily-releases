//! Character-bound shop catalogue. Display rows are not purchase quotes or permissions.
use super::{bad, Result};
use crate::{
    inventory::item_name,
    shop_purchase::{self as shop, list, n},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ShopKind {
    Blackshop,
    Exchange,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum OfferKind {
    Shelf,
    Evt,
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct OfferItem {
    pub id: u32,
    pub name: String,
    pub amount: String,
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Offer {
    pub kind: OfferKind,
    pub owner: u32,
    pub id: u32,
    pub rewards: Vec<OfferItem>,
    pub currency: OfferItem,
    pub left: Option<u32>,
    pub locked: bool,
    pub expiry: u64,
}
fn item(id: u32, amount: u32) -> OfferItem {
    OfferItem {
        id,
        name: item_name(id),
        amount: amount.to_string(),
    }
}
impl ShopKind {
    pub(super) fn specs(self) -> Vec<(u16, Option<u32>)> {
        match self {
            Self::Blackshop => vec![(13403, Some(4))],
            Self::Exchange => shop::SHOPS
                .into_iter()
                .map(|s| (13403, Some(s)))
                .chain(std::iter::once((16660, None)))
                .collect(),
        }
    }
}
fn is_live(expiry: u32, now: Option<u32>) -> Result<bool> {
    if expiry == 0 {
        return Ok(true);
    }
    Ok(expiry
        > now
            .filter(|&n| n > 0)
            .ok_or("未取得当前连接的服务器时间，未采用限时货架")?)
}
pub(super) fn project(
    kind: ShopKind,
    pages: &[(u16, Option<u32>, Value)],
    now: Option<u32>,
) -> Result<Vec<Offer>> {
    let expected = kind.specs();
    if expected.len() != pages.len() {
        return Err(bad());
    }
    let mut offers = Vec::new();
    for (&(cmd, identity), (command, owner, raw)) in expected.iter().zip(pages) {
        if (*command, *owner) != (cmd, identity) {
            return Err(bad());
        }
        let value = shop::validate_page(cmd, raw).map_err(|error| match owner {
            Some(id) => format!("货架 {id} 回包无效：{error}"),
            None => format!("活动兑换回包无效：{error}"),
        })?;
        if let Some(shop_id) = owner {
            if n(&value, "type")? != *shop_id {
                return Err(bad());
            }
            let is_black = kind == ShopKind::Blackshop;
            if is_black {
                crate::blackshop::Shelf::parse(&value)?;
            }
            let expiry = n(&value, "refresh_time")?;
            if !is_live(expiry, now)? {
                if is_black {
                    return Err("黑市货架已到刷新时间，请重新读取".into());
                }
                continue;
            }
            let mut rows = list(&value, "item_list")?.iter().collect::<Vec<_>>();
            rows.sort_by_key(|r| r["order"].as_u64());
            for r in rows {
                let discount = n(r, "discount")?;
                let purchased = n(r, "has_buy")?;
                let limit = shop::shelf_limit(r)?;
                // The original black market consumes a single slot on purchase; its ordinary
                // exchange-page view instead reports only the limit supplied by the server.
                let left = if is_black {
                    Some(1u32.checked_sub(purchased).ok_or_else(bad)?)
                } else if limit == 0 {
                    None
                } else {
                    Some(limit.checked_sub(purchased).ok_or_else(bad)?)
                };
                offers.push(Offer {
                    kind: OfferKind::Shelf,
                    owner: *shop_id,
                    id: n(r, "order")?,
                    rewards: vec![item(n(r, "item_id")?, n(r, "item_num")?)],
                    currency: item(
                        n(r, "pay_type")?,
                        if discount == 0 {
                            n(r, "price")?
                        } else {
                            discount
                        },
                    ),
                    left,
                    locked: false,
                    expiry: expiry.into(),
                });
            }
        } else {
            let mut events = list(&value, "holiday_exchanges")?
                .iter()
                .collect::<Vec<_>>();
            events.sort_by_key(|r| r["bid"].as_u64());
            for event in events {
                let expiry = n(event, "end_time")?;
                if !is_live(expiry, now)? {
                    continue;
                }
                let mut rows = list(event, "exchange_list")?.iter().collect::<Vec<_>>();
                rows.sort_by_key(|r| r["aim"].as_u64());
                for r in rows {
                    let mut locked = false;
                    for arg in list(r, "aim_args")? {
                        let key = n(arg, "aim_args_key")?;
                        let value = n(arg, "aim_args_val")?;
                        locked |= key == 3 && value != 1;
                    }
                    let limit = n(r, "limit_buy")?;
                    let bought = n(r, "buy_count")?;
                    offers.push(Offer {
                        kind: OfferKind::Evt,
                        owner: n(event, "bid")?,
                        id: n(r, "aim")?,
                        rewards: list(r, "item_list")?
                            .iter()
                            .map(|it| Ok(item(n(it, "bid")?, n(it, "num")?)))
                            .collect::<Result<_>>()?,
                        currency: item(n(r, "expend_id")?, n(r, "expend_num")?),
                        left: if limit == 0 {
                            None
                        } else {
                            Some(limit.checked_sub(bought).ok_or_else(bad)?)
                        },
                        locked,
                        expiry: expiry.into(),
                    });
                }
            }
        }
    }
    Ok(offers)
}

/// Late duplicate prices or refresh/purchase pushes invalidate the multi-page batch even
/// when an earlier per-page receive window had closed cleanly.
pub(super) fn confirm_window(
    floor: u64,
    packets: &[crate::transport::Packet],
    observed: &[(u64, u16)],
) -> Result<()> {
    if packets
        .first()
        .is_none_or(|p| p.sequence > floor.saturating_add(1))
    {
        return Err(bad());
    }
    let mut expected: BTreeMap<_, _> = observed.iter().copied().collect();
    if expected.len() != observed.len() {
        return Err(bad());
    }
    for p in packets.iter().filter(|p| p.sequence > floor) {
        match p.command {
            13403 | 16660 if expected.remove(&p.sequence) == Some(p.command) => {}
            10102 | 10301 | 10310 | 13402 | 13403 | 13405 | 13407 | 13420 | 16660 | 16661 => {
                return Err("读取期间角色或商店资料发生变化，请重新读取".into())
            }
            _ => {}
        }
    }
    if expected.is_empty() {
        Ok(())
    } else {
        Err(bad())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn shelf(owner: u32, rows: Vec<Value>) -> Value {
        json!({"type":owner,"code":1,"free_count":1,"count":2,"num":rows.len(),"refresh_time":0,"item_list":rows})
    }
    fn row(slot: u32) -> Value {
        json!({"order":slot,"item_id":3,"item_num":4,"pay_type":1,"price":90,"discount":80,"has_buy":0,
            "limit_count":0,"limit_month":0,"limit_week":0,"limit_day":0,"pay_type2":0,"price2":0})
    }
    fn event() -> Value {
        json!({"holiday_exchanges":[{"bid":91,"end_time":1000,"exchange_list":[{"aim":4,"expend_id":2,"expend_num":15,
            "limit_buy":3,"buy_count":1,"aim_args":[{"aim_args_key":3,"aim_args_val":0}],
            "item_list":[{"bid":3,"num":u32::MAX},{"bid":4,"num":7}]}]}]})
    }
    fn pages() -> Vec<(u16, Option<u32>, Value)> {
        ShopKind::Exchange
            .specs()
            .into_iter()
            .map(|(cmd, shop)| {
                (
                    cmd,
                    shop,
                    shop.map_or_else(event, |id| shelf(id, vec![row(1)])),
                )
            })
            .collect()
    }
    #[test]
    fn shop_catalog119_shares_validators_keeps_every_slot_and_preserves_locked_and_unknown_limit() {
        let mut old = row(2);
        old["has_buy"] = json!(1);
        old["discount"] = json!(0);
        let black = vec![(13403, Some(4), shelf(4, vec![old, row(1)]))];
        let b = project(ShopKind::Blackshop, &black, None).unwrap();
        assert_eq!(b.len(), 2);
        assert_eq!((b[0].left, b[1].left), (Some(1), Some(0)));
        assert_eq!(
            (&b[0].currency.amount, &b[1].currency.amount),
            (&"80".to_string(), &"90".to_string())
        );
        assert_eq!((b[0].rewards[0].id, b[1].rewards[0].id), (3, 3));
        let mut p = pages();
        p[1].2["item_list"][0]["limit_day"] = json!(1);
        p[1].2["item_list"][0]["has_buy"] = json!(1);
        let offers = project(ShopKind::Exchange, &p, Some(999)).unwrap();
        assert_eq!(offers.len(), 8);
        assert_eq!((offers[0].left, offers[1].left), (None, Some(0)));
        let e = serde_json::to_value(offers.last().unwrap()).unwrap();
        assert_eq!(
            (e["kind"].as_str(), e["owner"].as_u64(), e["id"].as_u64()),
            (Some("evt"), Some(91), Some(4))
        );
        assert_eq!(e["left"], 2);
        assert_eq!(e["locked"], true);
        assert_eq!(e["expiry"], 1000);
        assert_eq!(e["rewards"][0]["amount"], u32::MAX.to_string());
        assert_eq!(e["rewards"][1]["id"], 4);
        assert!(project(ShopKind::Exchange, &p, None).is_err());
        assert_eq!(
            project(ShopKind::Exchange, &p, Some(1000)).unwrap().len(),
            7
        );
    }
    #[test]
    fn shop_catalog119_refuses_partial_wrong_duplicate_and_ambiguous_offers_instead_of_silently_dropping_them(
    ) {
        let original = pages();
        for fault in 0..7 {
            let mut p = original.clone();
            match fault {
                0 => {
                    p.pop();
                }
                1 => p[2].2["type"] = json!(43),
                2 => p[0].2["code"] = json!(0),
                3 => p[0].2["item_list"] = json!([row(3), row(3)]),
                4 => p[0].2["item_list"][0]["pay_type2"] = json!(3),
                5 => {
                    p.last_mut().unwrap().2["holiday_exchanges"][0]["exchange_list"][0]
                        ["buy_count"] = json!(9)
                }
                _ => p.swap(1, 2),
            }
            assert!(
                project(ShopKind::Exchange, &p, Some(991)).is_err(),
                "fault {fault}"
            );
        }
        let mut expired = shelf(4, vec![row(3)]);
        expired["refresh_time"] = json!(10);
        assert!(project(ShopKind::Blackshop, &[(13403, Some(4), expired)], Some(10)).is_err());
        let p = vec![(13403, Some(4), shelf(4, vec![]))];
        assert!(project(ShopKind::Blackshop, &p, None).unwrap().is_empty());
    }
    #[test]
    fn shop_catalog119_accepts_only_character_bound_shelf_reads() {
        use crate::shop_catalog::Query;
        let current = json!({"generation":1, "rid":7, "serverId":"ns_300"});
        let query =
            serde_json::from_value::<Query>(json!({"current":current,"shop":"blackshop"})).unwrap();
        assert_eq!(query.shop, ShopKind::Blackshop);
        for invalid in [
            json!({"shop":"exchange"}),
            json!({"current":current,"shop":"buy"}),
            json!({"current":current,"shop":"exchange","withAssets":true}),
        ] {
            assert!(serde_json::from_value::<Query>(invalid).is_err());
        }
    }
    #[test]
    fn shop_catalog119_publication_requires_exact_matched_replies_through_the_last_sealed_window() {
        fn pkt(sequence: u64, command: u16) -> crate::transport::Packet {
            crate::transport::Packet {
                sequence,
                command,
                body: vec![].into(),
                data: None,
                tail: vec![].into(),
            }
        }
        let observed = [(11, 13403), (13, 16660)];
        assert!(confirm_window(
            10,
            &[
                pkt(10, 10301),
                pkt(11, 13403),
                pkt(12, 1198),
                pkt(13, 16660)
            ],
            &observed
        )
        .is_ok());
        for changed in [
            10102, 10301, 10310, 13403, 13405, 13407, 13420, 16660, 16661,
        ] {
            assert!(confirm_window(
                10,
                &[pkt(11, 13403), pkt(12, changed), pkt(13, 16660)],
                &observed
            )
            .is_err());
        }
        assert!(confirm_window(10, &[pkt(13, 16660)], &observed).is_err());
        assert!(confirm_window(
            10,
            &[pkt(11, 13403), pkt(13, 16660)],
            &[(11, 13403), (11, 16660)]
        )
        .is_err());
    }
    #[test]
    #[ignore = "root-supplied historical shelves only; no gameplay or account access"]
    fn shop119_recorded_blackshop_shelves() {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Sample {
            shelf: Value,
            expected: Value,
        }
        let path = std::env::var_os("NVSHEN_SHOP_SAMPLES")
            .expect("supply a stripped offline comparison file");
        let file = std::fs::File::open(path).expect("open stripped samples");
        assert!(file.metadata().unwrap().len() <= 8_000_000);
        let rows: Vec<Sample> = serde_json::from_reader(file).expect("parse stripped samples");
        assert!(!rows.is_empty());
        for sample in rows {
            // All epoch-dated original shelves are live at this synthetic historical instant.
            let got = project(
                ShopKind::Blackshop,
                &[(13403, Some(4), sample.shelf)],
                Some(1),
            )
            .expect("original shelf projection");
            assert!(
                serde_json::to_value(got).unwrap() == sample.expected,
                "ordered projected offers differ"
            );
        }
    }
}
