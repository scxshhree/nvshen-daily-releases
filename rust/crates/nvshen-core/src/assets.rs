//! RoleVo receives a full 10302 followed by absolute, labelled 10305 updates.
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    sync::OnceLock,
    time::Instant,
};

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub sequence: u64,
    pub data: Option<Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SessionNonce(uuid::Uuid);
impl SessionNonce {
    pub(crate) fn generate() -> Self {
        Self(uuid::Uuid::new_v4())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObservationPoint {
    sequence: u64,
    observed_at: Instant,
}
impl ObservationPoint {
    pub fn sequence(&self) -> u64 {
        self.sequence
    }
    pub fn observed_at(&self) -> Instant {
        self.observed_at
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalletAmount {
    value: u32,
    observation: ObservationPoint,
}
impl WalletAmount {
    pub fn value(&self) -> u32 {
        self.value
    }
    pub fn observation(&self) -> ObservationPoint {
        self.observation
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalletValues {
    full_baseline: ObservationPoint,
    gold: WalletAmount,
    red_gold: WalletAmount,
}
impl WalletValues {
    pub fn full_baseline(&self) -> ObservationPoint {
        self.full_baseline
    }
    pub fn gold(&self) -> &WalletAmount {
        &self.gold
    }
    pub fn red_gold(&self) -> &WalletAmount {
        &self.red_gold
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalletInvalidationKind {
    InvalidFull,
    InvalidUpdate,
    MissingBaseline,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalletInvalidation {
    observation: ObservationPoint,
    kind: WalletInvalidationKind,
}
impl WalletInvalidation {
    pub fn observation(&self) -> ObservationPoint {
        self.observation
    }
    pub fn kind(&self) -> WalletInvalidationKind {
        self.kind
    }
}

/// Read-only facts from one socket, not a balance refresh or spending authorization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalletSnapshot {
    session_nonce: SessionNonce,
    values: Option<WalletValues>,
    last_invalidation: Option<WalletInvalidation>,
}
impl WalletSnapshot {
    pub fn session_nonce(&self) -> SessionNonce {
        self.session_nonce
    }
    pub fn values(&self) -> Option<&WalletValues> {
        self.values.as_ref()
    }
    /// Historical invalidation remains available even after a newer full baseline heals it.
    pub fn last_invalidation(&self) -> Option<&WalletInvalidation> {
        self.last_invalidation.as_ref()
    }
}

pub(crate) struct WalletTracker {
    snapshot: WalletSnapshot,
}
impl WalletTracker {
    pub(crate) fn new(session_nonce: SessionNonce) -> Self {
        Self {
            snapshot: WalletSnapshot {
                session_nonce,
                values: None,
                last_invalidation: None,
            },
        }
    }
    pub(crate) fn snapshot(&self) -> WalletSnapshot {
        self.snapshot.clone()
    }
    fn invalidate(&mut self, point: ObservationPoint, kind: WalletInvalidationKind) {
        self.snapshot.values = None;
        self.snapshot.last_invalidation = Some(WalletInvalidation {
            observation: point,
            kind,
        });
    }
    pub(crate) fn full(&mut self, sequence: u64, value: Option<&Value>, observed_at: Instant) {
        let point = ObservationPoint {
            sequence,
            observed_at,
        };
        let parsed = value
            .filter(|value| crate::login::gateway::valid_assets(value))
            .and_then(|value| {
                Some((
                    u32::try_from(value.get(wallet_key("gold"))?.as_u64()?).ok()?,
                    u32::try_from(value.get(wallet_key("red_gold"))?.as_u64()?).ok()?,
                ))
            });
        let Some((gold, red_gold)) = parsed else {
            self.invalidate(point, WalletInvalidationKind::InvalidFull);
            return;
        };
        self.snapshot.values = Some(WalletValues {
            full_baseline: point,
            gold: WalletAmount {
                value: gold,
                observation: point,
            },
            red_gold: WalletAmount {
                value: red_gold,
                observation: point,
            },
        });
    }
    pub(crate) fn apply(&mut self, sequence: u64, value: Option<&Value>, observed_at: Instant) {
        let point = ObservationPoint {
            sequence,
            observed_at,
        };
        let Some(updates) = wallet_updates(value) else {
            self.invalidate(point, WalletInvalidationKind::InvalidUpdate);
            return;
        };
        let gold_key = wallet_key("gold");
        let red_gold_key = wallet_key("red_gold");
        let combined_key = wallet_key("red_gold_or_gold");
        let mut gold_update: Option<u32> = None;
        let mut red_gold_update: Option<u32> = None;
        let mut combined_update: Option<u64> = None;
        for (label, raw_value) in updates {
            match labels().get(&label).map(String::as_str) {
                Some(key) if key == gold_key => {
                    let Ok(v) = u32::try_from(raw_value) else {
                        self.invalidate(point, WalletInvalidationKind::InvalidUpdate);
                        return;
                    };
                    gold_update = Some(v);
                }
                Some(key) if key == red_gold_key => {
                    let Ok(v) = u32::try_from(raw_value) else {
                        self.invalidate(point, WalletInvalidationKind::InvalidUpdate);
                        return;
                    };
                    red_gold_update = Some(v);
                }
                Some(key) if key == combined_key => {
                    combined_update = Some(raw_value);
                }
                _ => {}
            }
        }
        let Some(values) = &mut self.snapshot.values else {
            if self.snapshot.last_invalidation.is_none() {
                self.invalidate(point, WalletInvalidationKind::MissingBaseline);
            }
            return;
        };
        if let Some(gold) = gold_update {
            values.gold = WalletAmount {
                value: gold,
                observation: point,
            };
        }
        if let Some(red_gold) = red_gold_update {
            values.red_gold = WalletAmount {
                value: red_gold,
                observation: point,
            };
        }
        if let Some(total) = combined_update {
            match (gold_update.is_some(), red_gold_update.is_some()) {
                (false, false) => {
                    let current_gold = u64::from(values.gold.value);
                    let current_red = u64::from(values.red_gold.value);
                    let current_sum = current_gold + current_red;
                    if total < current_sum {
                        let delta = current_sum - total;
                        let red_spent = current_red.min(delta);
                        let new_red = (current_red - red_spent) as u32;
                        let new_gold = (current_gold - (delta - red_spent)) as u32;
                        values.red_gold = WalletAmount {
                            value: new_red,
                            observation: point,
                        };
                        values.gold = WalletAmount {
                            value: new_gold,
                            observation: point,
                        };
                    } else if total > current_sum {
                        let Ok(new_gold) =
                            u32::try_from(current_gold.saturating_add(total - current_sum))
                        else {
                            self.invalidate(point, WalletInvalidationKind::InvalidUpdate);
                            return;
                        };
                        values.gold = WalletAmount {
                            value: new_gold,
                            observation: point,
                        };
                    }
                }
                (true, false) => {
                    let Ok(new_red) =
                        u32::try_from(total.saturating_sub(u64::from(values.gold.value)))
                    else {
                        self.invalidate(point, WalletInvalidationKind::InvalidUpdate);
                        return;
                    };
                    values.red_gold = WalletAmount {
                        value: new_red,
                        observation: point,
                    };
                }
                (false, true) => {
                    let Ok(new_gold) =
                        u32::try_from(total.saturating_sub(u64::from(values.red_gold.value)))
                    else {
                        self.invalidate(point, WalletInvalidationKind::InvalidUpdate);
                        return;
                    };
                    values.gold = WalletAmount {
                        value: new_gold,
                        observation: point,
                    };
                }
                (true, true) => {}
            }
        }
    }
}

fn wallet_key(name: &str) -> &'static str {
    let mut matches = labels().values().filter(|key| key.as_str() == name);
    let key = matches.next().expect("native wallet label");
    assert!(matches.next().is_none(), "unique native wallet label");
    key
}

fn wallet_updates(value: Option<&Value>) -> Option<Vec<(u8, u64)>> {
    let object = value?.as_object()?;
    if object.len() != 1 {
        return None;
    }
    let rows = object.get("assets")?.as_array()?;
    if rows.len() > usize::from(u16::MAX) {
        return None;
    }
    let mut updates = Vec::with_capacity(rows.len());
    let mut seen = HashSet::new();
    for row in rows {
        let row = row.as_object()?;
        if row.len() != 2 {
            return None;
        }
        let label = u8::try_from(row.get("label")?.as_u64()?).ok()?;
        let value = row.get("val")?.as_u64()?;
        if !seen.insert(label) {
            return None;
        }
        updates.push((label, value));
    }
    Some(updates)
}

fn labels() -> &'static BTreeMap<u8, String> {
    static LABELS: OnceLock<BTreeMap<u8, String>> = OnceLock::new();
    LABELS.get_or_init(|| {
        serde_json::from_str(include_str!("../../../data/asset-labels.json"))
            .expect("native public asset label mapping")
    })
}
impl Snapshot {
    pub fn full(sequence: u64, value: Option<Value>) -> Self {
        Self {
            sequence,
            data: value.filter(crate::login::gateway::valid_assets),
        }
    }
    pub fn apply(&mut self, sequence: u64, value: Option<&Value>) {
        self.sequence = sequence;
        if self.data.is_none() {
            return;
        }
        self.data = self.updated(value);
    }
    fn updated(&self, value: Option<&Value>) -> Option<Value> {
        let updates = value?.get("assets")?.as_array()?;
        let mut next = self.data.clone()?;
        let map = next.as_object_mut()?;
        let mut seen = HashSet::new();
        for update in updates {
            let label = update
                .get("label")?
                .as_u64()
                .and_then(|n| u8::try_from(n).ok())?;
            let amount = update
                .get("val")?
                .as_u64()
                .filter(|n| *n <= u32::MAX.into())?;
            if !seen.insert(label) {
                return None;
            }
            if let Some(key) = labels().get(&label) {
                map.insert(key.clone(), Value::from(amount));
            }
        }
        crate::login::gateway::valid_assets(&next).then_some(next)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Duration;

    fn wallet(gold: u32, red_gold: u32) -> Value {
        json!({"lev":1,"coin":100,"activity":1,"gold":gold,"red_gold":red_gold})
    }

    #[test]
    fn wallet_currency_observations_use_native_labels_and_keep_individual_times() {
        assert_eq!(wallet_key("gold"), labels()[&3]);
        assert_eq!(wallet_key("red_gold"), labels()[&4]);
        let nonce = SessionNonce::generate();
        let mut tracker = WalletTracker::new(nonce);
        let at = Instant::now() - Duration::from_secs(86400);
        tracker.full(1, Some(&wallet(500, 30)), at);
        let first = tracker.snapshot();
        let full = first.values().unwrap();
        assert_eq!(full.full_baseline().sequence(), 1);
        assert_eq!(full.full_baseline().observed_at(), at);
        assert_eq!(full.gold().value(), 500);
        assert_eq!(full.red_gold().value(), 30);
        assert_eq!(full.gold().observation(), full.full_baseline());
        assert_eq!(full.red_gold().observation(), full.full_baseline());
        tracker.apply(
            2,
            Some(&json!({"assets":[{"label":3,"val":450}]})),
            at + Duration::from_secs(1),
        );
        let partial = tracker.snapshot();
        let values = partial.values().unwrap();
        assert_eq!(partial.session_nonce(), nonce);
        assert_eq!(values.full_baseline(), full.full_baseline());
        assert_eq!(values.gold().value(), 450);
        assert_eq!(values.gold().observation().sequence(), 2);
        assert_eq!(
            values.gold().observation().observed_at(),
            at + Duration::from_secs(1)
        );
        assert_eq!(values.red_gold(), full.red_gold());
        for (index, label) in [1, 2, 255].into_iter().enumerate() {
            tracker.apply(
                3 + index as u64,
                Some(&json!({"assets":[{"label":label,"val":900}]})),
                at + Duration::from_secs(2 + index as u64),
            );
            assert_eq!(tracker.snapshot(), partial);
        }
        tracker.apply(
            6,
            Some(&json!({"assets":[{"label":3,"val":450},{"label":4,"val":0}]})),
            at + Duration::from_secs(10),
        );
        let latest = tracker.snapshot();
        let values = latest.values().unwrap();
        assert_eq!(values.gold().value(), 450);
        assert_eq!(values.red_gold().value(), 0);
        assert_eq!(values.gold().observation().sequence(), 6);
        assert_eq!(values.gold().observation(), values.red_gold().observation());
        assert_eq!(values.full_baseline(), full.full_baseline());
        assert_eq!(first.values().unwrap().gold().value(), 500);
    }

    #[test]
    fn wallet_combined_label_15_updates_red_gold_first_and_ignores_large_unrelated_assets() {
        let mut tracker = WalletTracker::new(SessionNonce::generate());
        let at = Instant::now();
        tracker.full(1, Some(&wallet(500, 15)), at);
        // Unrelated asset exceeding u32::MAX (e.g. coin label=1) must not invalidate wallet.
        tracker.apply(
            2,
            Some(&json!({"assets":[{"label":1,"val":9_000_000_000u64}]})),
            at + Duration::from_secs(1),
        );
        let baseline = tracker.snapshot();
        assert_eq!(baseline.values().unwrap().gold().value(), 500);
        assert_eq!(baseline.values().unwrap().red_gold().value(), 15);
        // Spend 20 diamonds via label=15 only: 15 red_gold + 5 gold.
        tracker.apply(
            3,
            Some(&json!({"assets":[{"label":15,"val":495}]})),
            at + Duration::from_secs(2),
        );
        let after_spend = tracker.snapshot();
        let values = after_spend.values().unwrap();
        assert_eq!(values.red_gold().value(), 0);
        assert_eq!(values.gold().value(), 495);
        assert_eq!(values.red_gold().observation().sequence(), 3);
        assert_eq!(values.gold().observation().sequence(), 3);
        // Gain 10 diamonds via label=15 only -> added to gold.
        tracker.apply(
            4,
            Some(&json!({"assets":[{"label":15,"val":505}]})),
            at + Duration::from_secs(3),
        );
        let after_gain = tracker.snapshot();
        let values = after_gain.values().unwrap();
        assert_eq!(values.red_gold().value(), 0);
        assert_eq!(values.gold().value(), 505);
        // Combined label=15 with explicit gold label=3 -> derives red_gold = 520 - 505 = 15.
        tracker.apply(
            5,
            Some(&json!({"assets":[{"label":3,"val":505},{"label":15,"val":520}]})),
            at + Duration::from_secs(4),
        );
        let after_partial = tracker.snapshot();
        let values = after_partial.values().unwrap();
        assert_eq!(values.gold().value(), 505);
        assert_eq!(values.red_gold().value(), 15);
    }

    #[test]
    fn invalid_wallet_updates_remove_values_without_healing_from_later_partials() {
        let invalid = [
            None,
            Some(json!({})),
            Some(json!({"assets":null})),
            Some(json!({"assets":[],"extra":1})),
            Some(json!({"assets":[{"label":3,"val":-1}]})),
            Some(json!({"assets":[{"label":3,"val":true}]})),
            Some(json!({"assets":[{"label":256,"val":5}]})),
            Some(json!({"assets":[{"label":3,"val":4294967296u64}]})),
            Some(json!({"assets":[{"label":3,"val":5,"extra":0}]})),
            Some(json!({"assets":[{"label":3,"val":5},{"label":3,"val":6}]})),
            Some(json!({"assets":[{"label":255,"val":5},{"label":255,"val":6}]})),
        ];
        for bad in invalid {
            let mut tracker = WalletTracker::new(SessionNonce::generate());
            let at = Instant::now();
            tracker.full(1, Some(&wallet(500, 30)), at);
            tracker.apply(2, bad.as_ref(), at + Duration::from_secs(1));
            let invalid = tracker.snapshot();
            assert!(invalid.values().is_none());
            let point = invalid.last_invalidation().unwrap();
            assert_eq!(point.kind(), WalletInvalidationKind::InvalidUpdate);
            assert_eq!(point.observation().sequence(), 2);
            tracker.apply(
                300,
                Some(&json!({"assets":[{"label":3,"val":400},{"label":4,"val":20}]})),
                at + Duration::from_secs(2),
            );
            assert_eq!(tracker.snapshot(), invalid);
            tracker.full(301, Some(&wallet(900, 0)), at + Duration::from_secs(3));
            let healed = tracker.snapshot();
            assert_eq!(healed.values().unwrap().full_baseline().sequence(), 301);
            assert_eq!(healed.values().unwrap().gold().value(), 900);
            assert_eq!(healed.last_invalidation(), invalid.last_invalidation());
        }
    }

    #[test]
    fn wallet_requires_complete_baseline_and_new_sessions_have_distinct_nonces() {
        let at = Instant::now();
        let mut tracker = WalletTracker::new(SessionNonce::generate());
        assert!(tracker.snapshot().values().is_none());
        assert!(tracker.snapshot().last_invalidation().is_none());
        tracker.apply(
            1,
            Some(&json!({"assets":[{"label":3,"val":400},{"label":4,"val":20}]})),
            at,
        );
        assert!(tracker.snapshot().values().is_none());
        assert_eq!(
            tracker.snapshot().last_invalidation().unwrap().kind(),
            WalletInvalidationKind::MissingBaseline
        );
        for value in [
            None,
            Some(json!({"lev":1,"coin":100,"activity":1,"gold":500})),
            Some(json!({"lev":1,"coin":100,"activity":1,"red_gold":30})),
            Some(json!({"gold":500,"red_gold":30})),
            Some(json!({"lev":1,"coin":100,"activity":1,"gold":500,"red_gold":true})),
        ] {
            tracker.full(2, value.as_ref(), at);
            assert!(tracker.snapshot().values().is_none());
            assert_eq!(
                tracker.snapshot().last_invalidation().unwrap().kind(),
                WalletInvalidationKind::InvalidFull
            );
        }
        tracker.full(3, Some(&wallet(0, 0)), at);
        let other = WalletTracker::new(SessionNonce::generate());
        assert_ne!(
            other.snapshot().session_nonce(),
            tracker.snapshot().session_nonce()
        );
        assert!(other.snapshot().values().is_none());
        assert_eq!(tracker.snapshot().values().unwrap().gold().value(), 0);
    }

    #[test]
    fn native_asset_updates_assign_absolute_values_instead_of_adding_deltas() {
        assert_eq!(labels().len(), 43);
        assert_eq!(labels()[&3], "gold");
        let mut assets =
            Snapshot::full(1, Some(json!({"lev":1,"coin":100,"activity":1,"gold":500})));
        assets.apply(
            2,
            Some(&json!({"assets":[{"label":3,"val":450},{"label":1,"val":0}]})),
        );
        assert_eq!(assets.data.as_ref().unwrap()["gold"], 450);
        assert_eq!(assets.data.as_ref().unwrap()["coin"], 0);
        assert_eq!(assets.sequence, 2);
    }
    #[test]
    fn malformed_latest_updates_invalidate_instead_of_resurrecting_old_balances() {
        for update in [
            None,
            Some(json!({"assets":[{"label":3,"val":-1}]})),
            Some(json!({"assets":[{"label":3,"val":1},{"label":3,"val":2}]})),
        ] {
            let mut assets =
                Snapshot::full(1, Some(json!({"lev":1,"coin":100,"activity":1,"gold":500})));
            assets.apply(2, update.as_ref());
            assert!(assets.data.is_none());
            assets.apply(3, Some(&json!({"assets":[{"label":3,"val":400}]})));
            assert!(assets.data.is_none());
        }
    }
    #[test]
    fn partial_updates_cannot_create_a_full_snapshot_and_unknown_labels_are_ignored() {
        let mut assets = Snapshot::full(1, None);
        assets.apply(2, Some(&json!({"assets":[{"label":3,"val":500}]})));
        assert!(assets.data.is_none());
        let mut assets = Snapshot::full(3, Some(json!({"lev":1,"coin":100,"activity":1})));
        assets.apply(4, Some(&json!({"assets":[{"label":255,"val":99}]})));
        assert_eq!(assets.data, Some(json!({"lev":1,"coin":100,"activity":1})));
    }
}

// Append to assets.rs after review. Existing wallet/public snapshot code is unchanged.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CoinInvalidationKind {
    InvalidFull,
    InvalidUpdate,
    MissingBaseline,
    SequenceChanged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CoinInvalidation {
    observation: ObservationPoint,
    kind: CoinInvalidationKind,
}

impl CoinInvalidation {
    pub(crate) fn observation(&self) -> ObservationPoint {
        self.observation
    }

    pub(crate) fn kind(&self) -> CoinInvalidationKind {
        self.kind
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CoinValues {
    full_baseline: ObservationPoint,
    coin: WalletAmount,
}

impl CoinValues {
    pub(crate) fn full_baseline(&self) -> ObservationPoint {
        self.full_baseline
    }

    pub(crate) fn coin(&self) -> &WalletAmount {
        &self.coin
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CoinEvent {
    observation: ObservationPoint,
    value: Option<u32>,
    full: bool,
    invalidation: Option<CoinInvalidationKind>,
}

impl CoinEvent {
    pub(crate) fn observation(&self) -> ObservationPoint {
        self.observation
    }

    pub(crate) fn value(&self) -> Option<u32> {
        self.value
    }

    pub(crate) fn is_full(&self) -> bool {
        self.full
    }

    pub(crate) fn invalidation(&self) -> Option<CoinInvalidationKind> {
        self.invalidation
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CoinSnapshot {
    session_nonce: SessionNonce,
    cursor: u64,
    values: Option<CoinValues>,
    last_invalidation: Option<CoinInvalidation>,
    history_floor: u64,
    history: std::collections::VecDeque<CoinEvent>,
}

impl CoinSnapshot {
    pub(crate) fn session_nonce(&self) -> SessionNonce {
        self.session_nonce
    }

    pub(crate) fn cursor(&self) -> u64 {
        self.cursor
    }

    pub(crate) fn values(&self) -> Option<&CoinValues> {
        self.values.as_ref()
    }

    pub(crate) fn last_invalidation(&self) -> Option<&CoinInvalidation> {
        self.last_invalidation.as_ref()
    }

    pub(crate) fn history(&self) -> &std::collections::VecDeque<CoinEvent> {
        &self.history
    }

    pub(crate) fn history_after(
        &self,
        cursor: u64,
    ) -> Result<Vec<CoinEvent>, crate::economic_resources::ResourceError> {
        if cursor < self.history_floor || cursor > self.cursor {
            return Err(crate::economic_resources::ResourceError::IncompleteHistory);
        }
        Ok(self
            .history
            .iter()
            .filter(|event| event.observation.sequence > cursor)
            .cloned()
            .collect())
    }
}

pub(crate) struct CoinTracker {
    snapshot: CoinSnapshot,
}

impl CoinTracker {
    const HISTORY_LIMIT: usize = 128;

    pub(crate) fn new(session_nonce: SessionNonce) -> Self {
        Self {
            snapshot: CoinSnapshot {
                session_nonce,
                cursor: 0,
                values: None,
                last_invalidation: None,
                history_floor: 0,
                history: std::collections::VecDeque::new(),
            },
        }
    }

    pub(crate) fn snapshot(&self) -> CoinSnapshot {
        self.snapshot.clone()
    }

    fn record(&mut self, event: CoinEvent) {
        self.snapshot.history.push_back(event);
        if self.snapshot.history.len() > Self::HISTORY_LIMIT {
            if let Some(evicted) = self.snapshot.history.pop_front() {
                self.snapshot.history_floor = self
                    .snapshot
                    .history_floor
                    .max(evicted.observation.sequence);
            }
        }
    }

    fn invalidate(&mut self, point: ObservationPoint, kind: CoinInvalidationKind) {
        self.snapshot.values = None;
        self.snapshot.last_invalidation = Some(CoinInvalidation {
            observation: point,
            kind,
        });
        self.record(CoinEvent {
            observation: point,
            value: None,
            full: false,
            invalidation: Some(kind),
        });
    }

    /// Must receive every packet from this actor, including non-asset frames.
    pub(crate) fn remember(
        &mut self,
        codec: &crate::codec::Codec,
        packet: &crate::transport::Packet,
        observed_at: Instant,
    ) {
        let ordered = self.snapshot.cursor.checked_add(1) == Some(packet.sequence);
        self.snapshot.cursor = self.snapshot.cursor.max(packet.sequence);
        let point = ObservationPoint {
            sequence: self.snapshot.cursor,
            observed_at,
        };
        if !ordered {
            self.invalidate(point, CoinInvalidationKind::SequenceChanged);
            return;
        }
        if ![10302, 10305].contains(&packet.command) {
            return;
        }
        let value = crate::economic_resources::complete_native_packet(codec, packet).ok();
        if packet.command == 10302 {
            let coin = value
                .and_then(|value| value.get(coin_key()))
                .and_then(Value::as_u64)
                .and_then(|coin| u32::try_from(coin).ok());
            let Some(coin) = coin else {
                self.invalidate(point, CoinInvalidationKind::InvalidFull);
                return;
            };
            self.snapshot.values = Some(CoinValues {
                full_baseline: point,
                coin: WalletAmount {
                    value: coin,
                    observation: point,
                },
            });
            self.record(CoinEvent {
                observation: point,
                value: Some(coin),
                full: true,
                invalidation: None,
            });
            return;
        }
        let Some(updates) = wallet_updates(value) else {
            self.invalidate(point, CoinInvalidationKind::InvalidUpdate);
            return;
        };
        let Some(values) = &mut self.snapshot.values else {
            if self.snapshot.last_invalidation.is_none() {
                self.invalidate(point, CoinInvalidationKind::MissingBaseline);
            }
            return;
        };
        if let Some((_, coin)) = updates
            .into_iter()
            .find(|(label, _)| labels().get(label).map(String::as_str) == Some(coin_key()))
        {
            let Ok(coin) = u32::try_from(coin) else {
                self.invalidate(point, CoinInvalidationKind::InvalidUpdate);
                return;
            };
            values.coin = WalletAmount {
                value: coin,
                observation: point,
            };
            self.record(CoinEvent {
                observation: point,
                value: Some(coin),
                full: false,
                invalidation: None,
            });
        }
    }
}

fn coin_key() -> &'static str {
    let mut matches = labels().values().filter(|name| name.as_str() == "coin");
    let key = matches.next().expect("native coin label");
    assert!(matches.next().is_none(), "unique native coin label");
    key
}

#[cfg(test)]
mod economic_coin_tests {
    use super::*;
    use crate::{codec::Codec, transport::Packet};
    use serde_json::json;

    fn packet(codec: &Codec, sequence: u64, command: u16, values: Value) -> Packet {
        let body =
            crate::codec::encode_fields(&codec.schema.recv[&command.to_string()], &values, 0)
                .unwrap();
        let decoded = codec.decode(command, &body).unwrap();
        Packet {
            sequence,
            command,
            body: body.into(),
            data: Some(decoded.data),
            tail: decoded.tail.into(),
        }
    }

    #[test]
    fn coin_is_label_one_absolute_and_diamond_tracker_semantics_are_unchanged() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        assert_eq!(labels()[&1], coin_key());
        let nonce = SessionNonce::generate();
        let at = Instant::now();
        let mut coins = CoinTracker::new(nonce);
        let mut wallet = WalletTracker::new(nonce);
        let full = packet(
            &codec,
            1,
            10302,
            json!({"coin":21056,"gold":500,"red_gold":30}),
        );
        coins.remember(&codec, &full, at);
        wallet.full(1, full.data.as_ref(), at);
        let before = wallet.snapshot();
        let update = packet(
            &codec,
            2,
            10305,
            json!({"assets":[{"label":1,"val":20000},{"label":2,"val":999}]}),
        );
        coins.remember(&codec, &update, at);
        wallet.apply(2, update.data.as_ref(), at);
        assert_eq!(coins.snapshot().values().unwrap().coin().value(), 20000);
        assert_eq!(
            coins
                .snapshot()
                .values()
                .unwrap()
                .full_baseline()
                .sequence(),
            1
        );
        assert_eq!(
            coins
                .snapshot()
                .values()
                .unwrap()
                .coin()
                .observation()
                .sequence(),
            2
        );
        assert_eq!(wallet.snapshot(), before);
        let diamond = packet(
            &codec,
            3,
            10305,
            json!({"assets":[{"label":3,"val":450},{"label":4,"val":0}]}),
        );
        coins.remember(&codec, &diamond, at);
        assert_eq!(coins.snapshot().values().unwrap().coin().value(), 20000);
        assert_eq!(coins.snapshot().history().len(), 2);
        assert_eq!(coins.snapshot().cursor(), 3);
    }

    #[test]
    fn malformed_native_full_tail_and_body_data_mismatch_invalidate_coin() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        for fault in ["tail", "body", "data", "partial"] {
            let mut tracker = CoinTracker::new(SessionNonce::generate());
            tracker.remember(
                &codec,
                &packet(&codec, 1, 10302, json!({"coin":21056})),
                Instant::now(),
            );
            let mut bad = packet(&codec, 2, 10302, json!({"coin":20000}));
            match fault {
                "tail" => bad.tail = vec![1].into(),
                "body" => bad.body = vec![0].into(),
                "data" => bad.data.as_mut().unwrap()["coin"] = json!(0),
                _ => bad.data = Some(json!({"lev":1,"coin":20000,"activity":0})),
            }
            tracker.remember(&codec, &bad, Instant::now());
            let invalid = tracker.snapshot();
            assert!(invalid.values().is_none(), "{fault}");
            assert_eq!(
                invalid.last_invalidation().unwrap().kind(),
                CoinInvalidationKind::InvalidFull
            );
            tracker.remember(
                &codec,
                &packet(
                    &codec,
                    3,
                    10305,
                    json!({"assets":[{"label":1,"val":20000}]}),
                ),
                Instant::now(),
            );
            assert!(tracker.snapshot().values().is_none());
            tracker.remember(
                &codec,
                &packet(&codec, 4, 10302, json!({"coin":20000})),
                Instant::now(),
            );
            assert_eq!(tracker.snapshot().values().unwrap().coin().value(), 20000);
            assert_eq!(
                tracker.snapshot().last_invalidation(),
                invalid.last_invalidation()
            );
        }
    }

    #[test]
    fn duplicated_unknown_labels_still_invalidate_and_partials_cannot_bootstrap() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let at = Instant::now();
        let mut tracker = CoinTracker::new(SessionNonce::generate());
        tracker.remember(
            &codec,
            &packet(&codec, 1, 10305, json!({"assets":[{"label":1,"val":50}]})),
            at,
        );
        assert_eq!(
            tracker.snapshot().last_invalidation().unwrap().kind(),
            CoinInvalidationKind::MissingBaseline
        );
        tracker.remember(&codec, &packet(&codec, 2, 10302, json!({"coin":50})), at);
        tracker.remember(
            &codec,
            &packet(
                &codec,
                3,
                10305,
                json!({"assets":[{"label":255,"val":1},{"label":255,"val":2}]}),
            ),
            at,
        );
        assert!(tracker.snapshot().values().is_none());
        assert_eq!(
            tracker.snapshot().last_invalidation().unwrap().kind(),
            CoinInvalidationKind::InvalidUpdate
        );
    }

    #[test]
    fn cursor_gaps_regression_and_missing_asset_packets_are_not_silent() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        for next in [0, 1, 3] {
            let mut tracker = CoinTracker::new(SessionNonce::generate());
            tracker.remember(
                &codec,
                &packet(&codec, 1, 10302, json!({"coin":50})),
                Instant::now(),
            );
            tracker.remember(
                &codec,
                &packet(&codec, next, 1199, json!({"time":1793710000u32})),
                Instant::now(),
            );
            assert!(tracker.snapshot().values().is_none(), "{next}");
            assert_eq!(
                tracker.snapshot().last_invalidation().unwrap().kind(),
                CoinInvalidationKind::SequenceChanged
            );
        }
    }

    #[test]
    fn bounded_history_never_invents_evicted_events() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let mut tracker = CoinTracker::new(SessionNonce::generate());
        for sequence in 1..=130 {
            tracker.remember(
                &codec,
                &packet(&codec, sequence, 10302, json!({"coin":21056})),
                Instant::now(),
            );
        }
        let snapshot = tracker.snapshot();
        assert_eq!(snapshot.history().len(), 128);
        assert!(snapshot.history_after(0).is_err());
        assert!(snapshot.history_after(1).is_err());
        assert_eq!(snapshot.history_after(2).unwrap().len(), 128);
        assert!(snapshot.history_after(131).is_err());
        assert!(snapshot.history_after(130).unwrap().is_empty());
    }
}

#[path = "diamond_history.rs"]
pub(crate) mod diamond_history;
