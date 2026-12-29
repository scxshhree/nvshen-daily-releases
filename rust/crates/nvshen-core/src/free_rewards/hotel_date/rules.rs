use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Node {
    pub(crate) next: Vec<u32>,
    pub(crate) reward: Vec<[u32; 2]>,
    pub(crate) point: u32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct Rules {
    schema: u8,
    daily_count: u8,
    pub(crate) partners: BTreeMap<u32, String>,
    pub(crate) plots: BTreeMap<u32, BTreeMap<u32, Node>>,
    source_hashes: BTreeMap<String, String>,
}
pub(crate) fn rewards(rows: &[[u32; 2]]) -> Result<BTreeMap<u32, u32>, String> {
    let mut items = BTreeMap::new();
    for &[bid, quantity] in rows {
        if bid == 0 || quantity == 0 || items.insert(bid, quantity).is_some() {
            return Err("Invalid date reward identity".into());
        }
    }
    Ok(items)
}
impl Rules {
    pub(crate) fn bundled() -> Result<Self, String> {
        let rules: Self = serde_json::from_str(include_str!("date_rules.json"))
            .map_err(|_| "Date rules are unavailable")?;
        rules.validate()?;
        Ok(rules)
    }
    fn validate(&self) -> Result<(), String> {
        if self.schema != 1
            || self.daily_count != 5
            || self.partners.len() != 22
            || self
                .partners
                .iter()
                .any(|(bid, name)| *bid == 0 || name.trim().is_empty())
            || self.plots.keys().copied().collect::<Vec<_>>() != [101, 102, 103, 104]
            || self.source_hashes
                != BTreeMap::from([
                    (
                        "src_lua/config/partner_love_data.lua".into(),
                        "f04c08ffe4f47b655e4723882eabb0ed02ef913d7d978ab648cac4309b6f0020".into(),
                    ),
                    (
                        "hotfix_lua/config/partner_data.lua".into(),
                        "bee8b2850bd6628c007fbf662671c66719728a5c8624a6822af9cba0137f1244".into(),
                    ),
                ])
        {
            return Err("Pinned native date rules changed".into());
        }
        for graph in self.plots.values() {
            if !graph.contains_key(&1) || graph.len() > 256 {
                return Err("Invalid date graph".into());
            }
            for (&id, row) in graph {
                if id == 0
                    || row.next.iter().copied().collect::<BTreeSet<_>>().len() != row.next.len()
                    || row
                        .next
                        .iter()
                        .any(|next| *next <= id || !graph.contains_key(next))
                {
                    return Err("Invalid native date branch".into());
                }
                rewards(&row.reward)?;
            }
        }
        Ok(())
    }
    fn best(graph: &BTreeMap<u32, Node>, at: u32) -> (Vec<u32>, u32) {
        let row = &graph[&at];
        let mut best = (Vec::new(), 0);
        for next in &row.next {
            let candidate = Self::best(graph, *next);
            if best.0.is_empty() || candidate.1 > best.1 {
                best = candidate;
            }
        }
        let mut path = vec![at];
        path.extend(best.0);
        (
            path,
            best.1
                + row
                    .reward
                    .iter()
                    .filter(|row| row[0] == 3)
                    .map(|row| row[1])
                    .sum::<u32>(),
        )
    }
    pub(crate) fn node(&self, plot: u32, node: u32) -> Result<&Node, String> {
        self.plots
            .get(&plot)
            .and_then(|graph| graph.get(&node))
            .ok_or("Unknown date node".into())
    }
}

#[derive(Clone, Serialize, PartialEq, Eq)]
pub(crate) struct Tier {
    pub(crate) id: Value,
    pub(crate) plot: u32,
    pub(crate) times: u8,
    pub(crate) path: Vec<u32>,
    pub(crate) nodes: Vec<u32>,
    pub(crate) diamonds: u32,
}
#[derive(Clone, Serialize, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) dry: bool,
    pub(crate) skip: bool,
    pub(crate) requested: u32,
    pub(crate) tiers: Vec<Tier>,
}
impl Plan {
    pub(crate) fn parse(value: Option<&Value>) -> Result<Self, String> {
        let rules = Rules::bundled()?;
        let empty = serde_json::Map::new();
        let row = match value {
            None => &empty,
            Some(value) => value.as_object().ok_or("Invalid original date row")?,
        };
        let boolean = |key| {
            row.get(key).map_or(Ok(false), |value| {
                value.as_bool().ok_or("Invalid date bool".to_string())
            })
        };
        let dry = boolean("dry_run")?;
        let skip = boolean("skip")?;
        let requested = row
            .get("partner")
            .map_or(Some(0), Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
            .ok_or("Invalid date partner BID")?;
        if requested != 0 && !rules.partners.contains_key(&requested) {
            return Err("Unsupported date partner BID".into());
        }
        let defaults = json!([{"plot":row.get("plot").cloned().unwrap_or(json!(103)),
            "times":row.get("times").cloned().unwrap_or(json!(5))}]);
        let tiers = match row.get("tiers") {
            None | Some(Value::Null) => &defaults,
            Some(value) => value,
        };
        let tiers = tiers
            .as_array()
            .filter(|rows| rows.len() <= 20)
            .ok_or("Invalid date tiers")?;
        let mut selected = Vec::new();
        for tier in tiers {
            let tier = tier.as_object().ok_or("Invalid date tier")?;
            let enabled = tier.get("enabled").map_or(Ok(true), |value| {
                value.as_bool().ok_or("Invalid date tier enabled")
            })?;
            let plot = tier
                .get("plot")
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
                .filter(|plot| rules.plots.contains_key(plot))
                .ok_or("Invalid date plot")?;
            let times = tier
                .get("times")
                .map_or(Some(0), Value::as_u64)
                .filter(|value| *value <= 10)
                .ok_or("Invalid date count")? as u8;
            let graph = &rules.plots[&plot];
            let path = match tier.get("path") {
                None | Some(Value::Null) => Rules::best(graph, 1).0,
                Some(value) => serde_json::from_value::<Vec<u32>>(value.clone())
                    .map_err(|_| "Invalid date path")?,
            };
            if path.first() != Some(&1)
                || path.len() != path.iter().collect::<BTreeSet<_>>().len()
                || path.iter().any(|id| !graph.contains_key(id))
                || path
                    .windows(2)
                    .any(|pair| !graph[&pair[0]].next.contains(&pair[1]))
                || path.last().is_none_or(|id| !graph[id].next.is_empty())
            {
                return Err("Incomplete original date path; no replacement".into());
            }
            let nodes = path
                .iter()
                .copied()
                .filter(|id| !graph[id].reward.is_empty())
                .collect::<Vec<_>>();
            let diamonds = nodes.iter().try_fold(0u32, |sum, id| {
                let quantity = rewards(&graph[id].reward)?.get(&3).copied().unwrap_or(0);
                sum.checked_add(quantity)
                    .ok_or("Date diamond notification sum overflow".to_string())
            })?;
            if tier
                .get("dia")
                .is_some_and(|value| value.as_u64() != Some(u64::from(diamonds)))
            {
                return Err("Original date tier diamonds differ from path".into());
            }
            if enabled && times > 0 {
                selected.push(Tier {
                    id: tier.get("id").cloned().unwrap_or(json!(plot.to_string())),
                    plot,
                    times,
                    path,
                    nodes,
                    diamonds,
                });
            }
        }
        Ok(Self {
            dry,
            skip,
            requested,
            tiers: selected,
        })
    }
}

#[cfg(test)]
#[path = "rules_tests.rs"]
mod tests;
