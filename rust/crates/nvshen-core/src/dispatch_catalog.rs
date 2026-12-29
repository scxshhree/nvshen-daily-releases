//! Read-only order choices from the same pinned rules used by the dispatch planner.
use super::rules::Rules;
use crate::inventory::item_name;
use serde::Serialize;
use std::cmp::Reverse;

const SOURCE: &[u8] = include_bytes!("../../../bot/dispatch_cfg.json");
const QUALITY: [&str; 6] = ["普通", "精良", "稀有", "史诗", "传说", "不朽"];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: u32,
    pub amount: u32,
    pub name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Order {
    pub id: u32,
    pub name: String,
    pub quality: u8,
    pub quality_name: String,
    pub duration_seconds: u32,
    pub rewards: Vec<Item>,
    pub costs: Vec<Item>,
}

fn items(pairs: Vec<[u32; 2]>) -> Vec<Item> {
    pairs
        .into_iter()
        .map(|[id, amount]| Item {
            id,
            amount,
            name: item_name(id),
        })
        .collect()
}

fn from_pinned(raw: &[u8]) -> Result<Vec<Order>, String> {
    let rules = Rules::from_pinned(raw)?;
    let mut result: Vec<_> = rules
        .into_orders()
        .map(|row| Order {
            id: row.id,
            name: row.name,
            quality: row.quality,
            quality_name: QUALITY[usize::from(row.quality)].into(),
            duration_seconds: row.need_time,
            rewards: items(row.award),
            costs: items(row.expend),
        })
        .collect();
    result.sort_unstable_by_key(|row| (Reverse(row.quality), row.id));
    Ok(result)
}

pub fn orders() -> Result<Vec<Order>, String> {
    from_pinned(SOURCE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::collections::BTreeSet;

    #[test]
    fn dispatch_catalog117_all_rows_match_original_order_rewards_costs_and_reference_names() {
        let original: Value = serde_json::from_slice(SOURCE).unwrap();
        let source = original["orders"].as_object().unwrap();
        let rows = orders().unwrap();
        assert_eq!(rows.len(), 86);
        assert_eq!(rows.len(), source.len());
        assert_eq!(
            rows.iter().map(|r| r.id).collect::<BTreeSet<_>>().len(),
            rows.len()
        );
        assert!(rows
            .windows(2)
            .all(|p| p[0].quality > p[1].quality
                || (p[0].quality == p[1].quality && p[0].id < p[1].id)));
        let mut counts = [0; 6];
        let mut item_ids = BTreeSet::new();
        for row in &rows {
            counts[usize::from(row.quality)] += 1;
            let raw = &source[&row.id.to_string()];
            assert_eq!(json!(row.name), raw["name"]);
            assert_eq!(json!(row.duration_seconds), raw["need_time"]);
            assert_eq!(json!(row.quality), raw["quality"]);
            for (field, list) in [("award", &row.rewards), ("expend", &row.costs)] {
                let pairs: Vec<_> = list
                    .iter()
                    .map(|item| {
                        assert!(!item.name.is_empty() && !item.name.starts_with("未收录道具"));
                        item_ids.insert(item.id);
                        [item.id, item.amount]
                    })
                    .collect();
                assert_eq!(json!(pairs), raw[field]);
            }
        }
        assert_eq!(counts, [9, 9, 19, 25, 12, 12]);
        assert_eq!(item_ids.len(), 24);
        assert_eq!(
            serde_json::to_value(&rows[0]).unwrap(),
            json!({
                "id":10501,"name":"新型義肢人體試驗","quality":5,"qualityName":"不朽","durationSeconds":57600,
                "rewards":[{"id":3,"amount":600,"name":"鑽石"}],"costs":[{"id":7,"amount":2000,"name":"派遣情報"}]
            })
        );
        assert_eq!(rows.last().unwrap().id, 10604);
    }

    #[test]
    fn dispatch_catalog117_modified_config_is_rejected_and_unknown_item_keeps_its_id() {
        let mut changed = SOURCE.to_vec();
        let pos = changed.windows(5).position(|w| w == b"57600").unwrap();
        changed[pos] = b'6';
        assert!(serde_json::from_slice::<Value>(&changed).is_ok());
        assert!(from_pinned(&changed).is_err());
        assert!(from_pinned(&SOURCE[..SOURCE.len() - 1]).is_err());
        let item = items(vec![[u32::MAX, 12]]).pop().unwrap();
        assert_eq!((item.id, item.amount), (u32::MAX, 12));
        assert!(item.name.contains(&u32::MAX.to_string()));
    }
}
