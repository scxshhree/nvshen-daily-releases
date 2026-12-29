//! Private observations, not action permits or native business confirmation.
#[cfg(test)]
use crate::inventory::{EquipmentCompleteness, EquipmentInspection};
use crate::{assets::CoinSnapshot, codec::Codec, transport::Packet};
use serde_json::Value;
#[cfg(test)]
use std::collections::BTreeSet;
use thiserror::Error;

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub(crate) enum ResourceError {
    #[error("native packet fields/body/tail are inconsistent")]
    InvalidPacket,
    #[cfg(test)]
    #[error("native receive sequence is incomplete or changed")]
    SequenceChanged,
    #[error("native observation history is incomplete")]
    IncompleteHistory,
    #[error("resource observation window is invalid")]
    InvalidWindow,
    #[error("fresh full native coin observation is missing")]
    MissingCoinBaseline,
    #[error("native coin changes do not match the exact observed decrease")]
    CoinMismatch,
    #[cfg(test)]
    #[error("equipment bag packet is malformed")]
    MalformedBag,
    #[cfg(test)]
    #[error("equipment base packet is missing")]
    MissingBase,
    #[cfg(test)]
    #[error("equipment base packet is repeated")]
    DuplicateBase,
    #[cfg(test)]
    #[error("equipment supplement arrived before its base")]
    SupplementBeforeBase,
    #[cfg(test)]
    #[error("equipment instance is duplicated in one native packet")]
    DuplicateInstance,
    #[cfg(test)]
    #[error("equipment instance conflicts between native packets")]
    ConflictingInstance,
    #[cfg(test)]
    #[error("equipment supplement packet is repeated")]
    DuplicateSupplement,
    #[cfg(test)]
    #[error("native equipment collection exceeded its bound")]
    CollectionLimit,
    #[cfg(test)]
    #[error("native inventory changed during the protected read window")]
    InventoryChanged,
    #[cfg(test)]
    #[error("native bag collection retained partial TCP bytes")]
    PartialBuffer,
    #[cfg(test)]
    #[error("later native equipment input invalidates the retained snapshot")]
    LateInventoryFrame,
    #[cfg(test)]
    #[error("native equipment completeness is not established")]
    CompletenessUnestablished,
    #[cfg(test)]
    #[error("equipment instances or aggregate deltas do not match")]
    BagMismatch,
    #[cfg(test)]
    #[error("expiring instance eligibility or metadata change is uncheckable")]
    EligibilityUnestablished,
}

pub(crate) fn complete_native_packet<'a>(
    codec: &Codec,
    packet: &'a Packet,
) -> Result<&'a Value, ResourceError> {
    if packet.sequence == 0 || !packet.tail.is_empty() {
        return Err(ResourceError::InvalidPacket);
    }
    let data = packet.data.as_ref().ok_or(ResourceError::InvalidPacket)?;
    let decoded = codec
        .decode(packet.command, &packet.body)
        .map_err(|_| ResourceError::InvalidPacket)?;
    if !decoded.tail.is_empty() || decoded.data != *data {
        return Err(ResourceError::InvalidPacket);
    }
    Ok(data)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ObservedCoinDecrease {
    amount: u32,
    before: u32,
    after: u32,
    wire_cursor: u64,
    ack_cursor: u64,
    decrease_cursor: u64,
    post_full_cursor: u64,
}

impl ObservedCoinDecrease {
    pub(crate) fn amount(&self) -> u32 {
        self.amount
    }

    pub(crate) fn before(&self) -> u32 {
        self.before
    }

    pub(crate) fn after(&self) -> u32 {
        self.after
    }
}

pub(crate) fn observe_exact_coin_decrease(
    before: &CoinSnapshot,
    after: &CoinSnapshot,
    wire_cursor: u64,
    ack_cursor: u64,
    amount: u32,
) -> Result<ObservedCoinDecrease, ResourceError> {
    check_coin_decrease(before,after,wire_cursor,ack_cursor,amount,false)
}

pub(crate) fn observe_streamed_donation(before:&CoinSnapshot,after:&CoinSnapshot,wire_cursor:u64,ack_cursor:u64)
    ->Result<ObservedCoinDecrease,ResourceError> {
    check_coin_decrease(before,after,wire_cursor,ack_cursor,20000,true)
}
fn check_coin_decrease(before:&CoinSnapshot,after:&CoinSnapshot,wire_cursor:u64,ack_cursor:u64,amount:u32,stream:bool)
    ->Result<ObservedCoinDecrease,ResourceError> {
    if amount == 0
        || before.session_nonce() != after.session_nonce()
        || before.cursor() == 0
        || before.cursor() > wire_cursor
        || wire_cursor >= ack_cursor
        || ack_cursor >= after.cursor()
    {
        return Err(ResourceError::InvalidWindow);
    }
    let start = before.values().ok_or(ResourceError::MissingCoinBaseline)?;
    let end = after.values().ok_or(ResourceError::MissingCoinBaseline)?;
    if start.full_baseline().sequence() == 0
        || start.full_baseline().sequence() > start.coin().observation().sequence()
        || start.coin().observation().sequence() > before.cursor()
        || (!stream && end.full_baseline().sequence() <= ack_cursor)
        || (stream && (end.full_baseline()!=start.full_baseline() || end.coin().observation().sequence()<=wire_cursor))
        || end.full_baseline().sequence() > end.coin().observation().sequence()
        || end.coin().observation().sequence() > after.cursor()
        || before.last_invalidation() != after.last_invalidation()
    {
        return Err(ResourceError::MissingCoinBaseline);
    }
    let events = after.history_after(before.cursor())?;
    let mut value = start.coin().value();
    let mut previous_cursor = before.cursor();
    let mut decreased = None;
    for event in events {
        let cursor = event.observation().sequence();
        if cursor <= previous_cursor || cursor > after.cursor() || event.invalidation().is_some() {
            return Err(ResourceError::IncompleteHistory);
        }
        previous_cursor = cursor;
        let next = event.value().ok_or(ResourceError::MissingCoinBaseline)?;
        if next == value {
            continue;
        }
        if cursor <= wire_cursor || decreased.is_some() || value.checked_sub(amount) != Some(next) {
            return Err(ResourceError::CoinMismatch);
        }
        decreased = Some(cursor);
        value = next;
    }
    if value != end.coin().value()
        || start.coin().value().checked_sub(amount) != Some(end.coin().value())
    {
        return Err(ResourceError::CoinMismatch);
    }
    Ok(ObservedCoinDecrease {
        amount,
        before: start.coin().value(),
        after: end.coin().value(),
        wire_cursor,
        ack_cursor,
        decrease_cursor: decreased.ok_or(ResourceError::CoinMismatch)?,
        post_full_cursor: end.full_baseline().sequence(),
    })
}

#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ObservedEquipmentDelta {
    material_bid: u32,
    product_bid: u32,
    material_before: u64,
    material_after: u64,
    product_before: u64,
    product_after: u64,
    changed_instances: Vec<u32>,
    completeness: EquipmentCompleteness,
}

#[cfg(test)]
impl ObservedEquipmentDelta {
    pub(crate) fn material_before(&self) -> u64 {
        self.material_before
    }

    pub(crate) fn material_after(&self) -> u64 {
        self.material_after
    }

    pub(crate) fn product_before(&self) -> u64 {
        self.product_before
    }

    pub(crate) fn product_after(&self) -> u64 {
        self.product_after
    }

    pub(crate) fn changed_instances(&self) -> &[u32] {
        &self.changed_instances
    }

    pub(crate) fn require_complete(&self) -> Result<(), ResourceError> {
        match self.completeness {
            EquipmentCompleteness::QuietWindowOnly => Err(ResourceError::CompletenessUnestablished),
        }
    }
}

#[cfg(test)]
fn quantity(inspection: &EquipmentInspection, bid: u32) -> Result<u64, ResourceError> {
    inspection
        .instances()
        .values()
        .filter(|item| item.base_id() == bid)
        .try_fold(0_u64, |total, item| {
            total
                .checked_add(u64::from(item.quantity()))
                .ok_or(ResourceError::BagMismatch)
        })
}

#[cfg(test)]
pub(crate) fn observe_equipment_delta(
    before: &EquipmentInspection,
    after: &EquipmentInspection,
    material_bid: u32,
    product_bid: u32,
    consumed: u32,
    produced: u32,
) -> Result<ObservedEquipmentDelta, ResourceError> {
    if material_bid == 0
        || product_bid == 0
        || material_bid == product_bid
        || consumed == 0
        || produced == 0
        || before.nonce() != after.nonce()
        || before.end_cursor() >= after.request_cursor()
        || before.epoch() > after.epoch()
        || before.observed_at() > after.observed_at()
        || before.header() != after.header()
    {
        return Err(ResourceError::InvalidWindow);
    }
    let material_before = quantity(before, material_bid)?;
    let material_after = quantity(after, material_bid)?;
    let product_before = quantity(before, product_bid)?;
    let product_after = quantity(after, product_bid)?;
    if material_before.checked_sub(u64::from(consumed)) != Some(material_after)
        || product_before.checked_add(u64::from(produced)) != Some(product_after)
    {
        return Err(ResourceError::BagMismatch);
    }
    let identities: BTreeSet<_> = before
        .instances()
        .keys()
        .chain(after.instances().keys())
        .copied()
        .collect();
    let mut changed_instances = Vec::new();
    for identity in identities {
        let old = before.instances().get(&identity);
        let new = after.instances().get(&identity);
        match (old, new) {
            (Some(old), Some(new)) => {
                if old == new {
                    continue;
                }
                if !old.same_metadata(new) {
                    return Err(ResourceError::BagMismatch);
                }
                if old.has_expiration_metadata() || new.has_expiration_metadata() {
                    return Err(ResourceError::EligibilityUnestablished);
                }
                if !((old.base_id() == material_bid && new.quantity() <= old.quantity())
                    || (old.base_id() == product_bid && new.quantity() >= old.quantity()))
                {
                    return Err(ResourceError::BagMismatch);
                }
            }
            (Some(old), None) => {
                if old.base_id() != material_bid {
                    return Err(ResourceError::BagMismatch);
                }
                if old.has_expiration_metadata() {
                    return Err(ResourceError::EligibilityUnestablished);
                }
            }
            (None, Some(new)) => {
                if new.base_id() != product_bid {
                    return Err(ResourceError::BagMismatch);
                }
                if new.has_expiration_metadata() {
                    return Err(ResourceError::EligibilityUnestablished);
                }
            }
            (None, None) => return Err(ResourceError::BagMismatch),
        }
        changed_instances.push(identity);
    }
    Ok(ObservedEquipmentDelta {
        material_bid,
        product_bid,
        material_before,
        material_after,
        product_before,
        product_after,
        changed_instances,
        completeness: EquipmentCompleteness::QuietWindowOnly,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{assets::CoinTracker, inventory::EquipmentCollection};
    use serde_json::json;
    use std::time::Instant;

    fn packet(codec: &Codec, sequence: u64, command: u16, value: Value) -> Packet {
        let body = crate::codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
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

    fn coin_case(start: u32, updates: &[(u16, Value)]) -> (CoinSnapshot, CoinSnapshot) {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let mut tracker = CoinTracker::new(crate::assets::SessionNonce::generate());
        tracker.remember(
            &codec,
            &packet(&codec, 1, 10302, json!({"coin":start})),
            Instant::now(),
        );
        let before = tracker.snapshot();
        for (index, (command, value)) in updates.iter().enumerate() {
            tracker.remember(
                &codec,
                &packet(&codec, index as u64 + 2, *command, value.clone()),
                Instant::now(),
            );
        }
        (before, tracker.snapshot())
    }

    #[test]
    fn streamed_donation_needs_one_exact_change_in_a_continuous_window() {
        let delta=|value| (10305,json!({"assets":[{"label":1,"val":value}]}));
        let ack=(13524,json!({"code":1,"msg":""}));
        let post=(1199,json!({"time":1733000000}));
        let (before,after)=coin_case(50000,&[delta(30000),ack.clone(),post.clone()]);
        assert_eq!(observe_streamed_donation(&before,&after,1,3).unwrap().after(),30000);
        assert!(observe_exact_coin_decrease(&before,&after,1,3,20000).is_err());
        assert!(observe_streamed_donation(&before,&after,2,3).is_err());
        for changes in [vec![delta(29000)],vec![delta(29000),delta(30000)],vec![delta(30000),delta(50000),delta(30000)],vec![delta(40000),delta(30000)],vec![delta(50000);135]] {
            let mut window=changes;
            let reply=window.len() as u64 + 2;
            window.extend([ack.clone(),post.clone()]);
            let (before,after)=coin_case(50000,&window);
            assert!(observe_streamed_donation(&before,&after,1,reply).is_err());
        }
    }
    #[test]
    fn exact_coin_decrease_requires_correlated_history_and_post_ack_full() {
        let (before, after) = coin_case(
            21056,
            &[
                (10305, json!({"assets":[{"label":1,"val":20000}]})),
                (11080, json!({"result":1})),
                (10302, json!({"coin":20000})),
            ],
        );
        let observation = observe_exact_coin_decrease(&before, &after, 1, 3, 1056).unwrap();
        assert_eq!(observation.amount(), 1056);
        assert_eq!(observation.before(), 21056);
        assert_eq!(observation.after(), 20000);
        assert_eq!(observation.decrease_cursor, 2);
        assert_eq!(observation.post_full_cursor, 4);
        assert!(observe_exact_coin_decrease(&before, &after, 2, 3, 1056).is_err());
        assert!(observe_exact_coin_decrease(&before, &after, 1, 4, 1056).is_err());
        assert!(observe_exact_coin_decrease(&before, &after, 1, 3, 0).is_err());
    }

    #[test]
    fn exact_affordability_and_coin_zero_do_not_require_an_extra_coin() {
        for (start, end, accepted) in [(1056, 0, true), (1055, 0, false), (1057, 1, true)] {
            let (before, after) = coin_case(
                start,
                &[
                    (10305, json!({"assets":[{"label":1,"val":end}]})),
                    (11080, json!({"result":1})),
                    (10302, json!({"coin":end})),
                ],
            );
            assert_eq!(
                observe_exact_coin_decrease(&before, &after, 1, 3, 1056).is_ok(),
                accepted
            );
        }
    }

    #[test]
    fn diamonds_virtual_assets_passive_income_and_extra_debits_are_not_coin_cost() {
        for updates in [
            vec![
                (
                    10305,
                    json!({"assets":[{"label":3,"val":0},{"label":15,"val":0}]}),
                ),
                (11080, json!({"result":1})),
                (10302, json!({"coin":21056})),
            ],
            vec![
                (10305, json!({"assets":[{"label":1,"val":22056}]})),
                (10305, json!({"assets":[{"label":1,"val":20000}]})),
                (11080, json!({"result":1})),
                (10302, json!({"coin":20000})),
            ],
            vec![
                (10305, json!({"assets":[{"label":1,"val":19000}]})),
                (11080, json!({"result":1})),
                (10302, json!({"coin":19000})),
            ],
            vec![
                (10305, json!({"assets":[{"label":1,"val":20000}]})),
                (10305, json!({"assets":[{"label":1,"val":20001}]})),
                (11080, json!({"result":1})),
                (10302, json!({"coin":20001})),
            ],
        ] {
            let (before, after) = coin_case(21056, &updates);
            let ack = after.cursor() - 1;
            assert!(observe_exact_coin_decrease(&before, &after, 1, ack, 1056).is_err());
        }
    }

    #[test]
    fn invalidation_even_when_healed_and_cross_session_snapshots_refuse_cost() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let mut tracker = CoinTracker::new(crate::assets::SessionNonce::generate());
        tracker.remember(
            &codec,
            &packet(&codec, 1, 10302, json!({"coin":21056})),
            Instant::now(),
        );
        let before = tracker.snapshot();
        let mut bad = packet(&codec, 2, 10305, json!({"assets":[]}));
        bad.tail = vec![1].into();
        tracker.remember(&codec, &bad, Instant::now());
        tracker.remember(
            &codec,
            &packet(&codec, 3, 11080, json!({"result":1})),
            Instant::now(),
        );
        tracker.remember(
            &codec,
            &packet(&codec, 4, 10302, json!({"coin":20000})),
            Instant::now(),
        );
        let healed = tracker.snapshot();
        assert!(observe_exact_coin_decrease(&before, &healed, 1, 3, 1056).is_err());
        let (other, _) = coin_case(21056, &[]);
        assert!(observe_exact_coin_decrease(&other, &healed, 1, 3, 1056).is_err());
    }

    #[test]
    fn partial_only_post_state_and_lost_coin_history_cannot_confirm_observed_cost() {
        let (before, after) = coin_case(
            21056,
            &[
                (11080, json!({"result":1})),
                (10305, json!({"assets":[{"label":1,"val":20000}]})),
            ],
        );
        assert!(observe_exact_coin_decrease(&before, &after, 1, 2, 1056).is_err());
        let mut updates = vec![
            (10305, json!({"assets":[{"label":1,"val":20000}]})),
            (11080, json!({"result":1})),
        ];
        updates.extend((0..130).map(|_| (10302, json!({"coin":20000}))));
        let (before, after) = coin_case(21056, &updates);
        assert_eq!(
            observe_exact_coin_decrease(&before, &after, 1, 3, 1056),
            Err(ResourceError::IncompleteHistory)
        );
    }

    fn instance(id: u32, bid: u32, quantity: u32) -> Value {
        json!({
            "id":id,"base_id":bid,"bind":1,"quantity":quantity,"pos":12,
            "expire_type":0,"expire_time":0,"main_attr":[{"attr_id":4,"attr_val":9}],
            "enchant":7,"attr":[{"attr_id":2,"attr_val":5}],
            "extra_attr":[{"attr_id":8,"attr_val":3}],"score":51,"all_score":67,
            "extra":[{"extra_k":4,"extra_v":6}],"gemstones":[{"lev":3}],
            "holy_eqm_attr":[{"pos":1,"attr_id":6,"attr_val":10}]
        })
    }

    fn bag(
        nonce: crate::assets::SessionNonce,
        request: u64,
        epoch: u64,
        rows: Vec<Value>,
    ) -> EquipmentInspection {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let mut collector = EquipmentCollection::begin(nonce, request, epoch);
        collector
            .push(
                &codec,
                &packet(
                    &codec,
                    request + 1,
                    10501,
                    json!({"volume":200,"open_times":1,"item_list":rows}),
                ),
            )
            .unwrap();
        collector
            .finish(request + 1, epoch, true, Instant::now())
            .unwrap()
    }

    #[test]
    fn exact_three_material_one_product_allows_any_observed_stack_consumption_order() {
        let nonce = crate::assets::SessionNonce::generate();
        for rows in [
            vec![
                instance(2, 40101, 2),
                instance(3, 10004, 10),
                instance(4, 40102, 1),
            ],
            vec![
                instance(1, 40101, 2),
                instance(3, 10004, 10),
                instance(4, 40102, 1),
            ],
            vec![
                instance(1, 40101, 1),
                instance(2, 40101, 1),
                instance(3, 10004, 10),
                instance(4, 40102, 1),
            ],
        ] {
            let before = bag(
                nonce,
                1,
                0,
                vec![
                    instance(1, 40101, 2),
                    instance(2, 40101, 3),
                    instance(3, 10004, 10),
                ],
            );
            let after = bag(nonce, 8, 3, rows);
            let delta = observe_equipment_delta(&before, &after, 40101, 40102, 3, 1).unwrap();
            assert_eq!(delta.material_before(), 5);
            assert_eq!(delta.material_after(), 2);
            assert_eq!(delta.product_before(), 0);
            assert_eq!(delta.product_after(), 1);
            assert!(!delta.changed_instances().contains(&3));
            assert_eq!(
                delta.require_complete(),
                Err(ResourceError::CompletenessUnestablished)
            );
        }
    }

    #[test]
    fn surviving_product_stack_can_grow_without_metadata_changes() {
        let nonce = crate::assets::SessionNonce::generate();
        let before = bag(
            nonce,
            1,
            0,
            vec![instance(1, 40101, 3), instance(2, 40102, 5)],
        );
        let after = bag(nonce, 8, 2, vec![instance(2, 40102, 6)]);
        let delta = observe_equipment_delta(&before, &after, 40101, 40102, 3, 1).unwrap();
        assert_eq!(delta.product_before(), 5);
        assert_eq!(delta.product_after(), 6);
        assert!(delta.require_complete().is_err());
    }

    #[test]
    fn every_native_metadata_field_of_unrelated_or_surviving_instances_is_protected() {
        let nonce = crate::assets::SessionNonce::generate();
        for field in [
            "bind",
            "pos",
            "expire_type",
            "expire_time",
            "main_attr",
            "enchant",
            "attr",
            "extra_attr",
            "score",
            "all_score",
            "extra",
            "gemstones",
            "holy_eqm_attr",
        ] {
            for changed_id in [1, 3] {
                let before = bag(
                    nonce,
                    1,
                    0,
                    vec![instance(1, 40101, 5), instance(3, 10004, 10)],
                );
                let mut material = instance(1, 40101, 2);
                let mut unrelated = instance(3, 10004, 10);
                let changed = if changed_id == 1 {
                    &mut material
                } else {
                    &mut unrelated
                };
                if changed[field].is_array() {
                    changed[field] = json!([]);
                } else {
                    changed[field] = json!(changed[field].as_u64().unwrap() + 1);
                }
                let after = bag(
                    nonce,
                    8,
                    2,
                    vec![material, unrelated, instance(4, 40102, 1)],
                );
                assert!(
                    observe_equipment_delta(&before, &after, 40101, 40102, 3, 1).is_err(),
                    "{field}/{changed_id}"
                );
            }
        }
    }

    #[test]
    fn wrong_deltas_unrelated_add_delete_and_reused_id_are_refused() {
        let nonce = crate::assets::SessionNonce::generate();
        for rows in [
            vec![
                instance(1, 40101, 3),
                instance(3, 10004, 10),
                instance(4, 40102, 1),
            ],
            vec![
                instance(1, 40101, 2),
                instance(3, 10004, 10),
                instance(4, 40102, 2),
            ],
            vec![instance(1, 40101, 2), instance(4, 40102, 1)],
            vec![
                instance(1, 40101, 2),
                instance(3, 10004, 10),
                instance(4, 40102, 1),
                instance(5, 10004, 1),
            ],
            vec![
                instance(1, 40102, 1),
                instance(2, 40101, 2),
                instance(3, 10004, 10),
            ],
        ] {
            let before = bag(
                nonce,
                1,
                0,
                vec![instance(1, 40101, 5), instance(3, 10004, 10)],
            );
            let after = bag(nonce, 8, 2, rows);
            assert!(observe_equipment_delta(&before, &after, 40101, 40102, 3, 1).is_err());
        }
    }

    #[test]
    fn expiring_changed_material_and_product_remain_uncheckable() {
        let nonce = crate::assets::SessionNonce::generate();
        for expiring in ["material", "product"] {
            let mut material_before = instance(1, 40101, 5);
            let mut material_after = instance(1, 40101, 2);
            let mut product = instance(4, 40102, 1);
            if expiring == "material" {
                material_before["expire_type"] = json!(1);
                material_after["expire_type"] = json!(1);
                material_before["expire_time"] = json!(1793710000u32);
                material_after["expire_time"] = json!(1793710000u32);
            } else {
                product["expire_type"] = json!(1);
                product["expire_time"] = json!(1793710000u32);
            }
            let before = bag(nonce, 1, 0, vec![material_before]);
            let after = bag(nonce, 8, 2, vec![material_after, product]);
            assert_eq!(
                observe_equipment_delta(&before, &after, 40101, 40102, 3, 1),
                Err(ResourceError::EligibilityUnestablished)
            );
        }
    }

    #[test]
    fn bag_context_regression_and_cross_session_never_become_resource_proof() {
        let nonce = crate::assets::SessionNonce::generate();
        let before = bag(nonce, 3, 3, vec![instance(1, 40101, 3)]);
        for (after_nonce, cursor, epoch) in [
            (crate::assets::SessionNonce::generate(), 8, 4),
            (nonce, 4, 4),
            (nonce, 8, 2),
        ] {
            let after = bag(after_nonce, cursor, epoch, vec![instance(4, 40102, 1)]);
            assert!(observe_equipment_delta(&before, &after, 40101, 40102, 3, 1).is_err());
        }
    }
}
