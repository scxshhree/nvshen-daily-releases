//! Pure economic options from original saved rows, before public defaults/projection.
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

// Root integration replaces only this include after importing the byte-pinned artifact.
const ROOT_RULES: &str = include_str!("../../../data/economic-rules.json");
const ROOT_RULES_SHA256: &str = "e34ece9491f87fdc83186669ed868b67453c9b9d70d572f7114a6041f9f81ac7";
const ROOT_ERROR: &str = "Validated native equipment root contract is unavailable";

fn original(saved: Option<&Value>) -> Result<Option<&Map<String, Value>>, String> {
    saved
        .map(|value| {
            value
                .as_object()
                .ok_or_else(|| "Saved economic options must be an object".into())
        })
        .transpose()
}

fn boolean(saved: Option<&Map<String, Value>>, key: &'static str) -> Result<Option<bool>, String> {
    saved
        .and_then(|row| row.get(key))
        .map(|value| {
            value
                .as_bool()
                .ok_or_else(|| format!("Invalid boolean option: {key}"))
        })
        .transpose()
}

fn integer(
    saved: Option<&Map<String, Value>>,
    key: &'static str,
    default: u32,
    maximum: u32,
) -> Result<u32, String> {
    match saved.and_then(|row| row.get(key)) {
        None => Ok(default),
        Some(value) => value
            .as_u64()
            .and_then(|number| u32::try_from(number).ok())
            .filter(|number| *number <= maximum)
            .ok_or_else(|| format!("Invalid bounded integer option: {key}")),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DonationTypes {
    Disabled,
    CoinOnly,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DonationOptions {
    requested_donation: bool,
    types: DonationTypes,
    claim: bool,
    dry_run: bool,
}

impl DonationOptions {
    pub(crate) fn parse(saved: Option<&Value>) -> Result<Self, String> {
        let saved = original(saved)?;
        let current = boolean(saved, "do_donate")?;
        let legacy = boolean(saved, "donate")?;
        let claim = boolean(saved, "claim")?.unwrap_or(true);
        let dry_run = boolean(saved, "dry_run")?.unwrap_or(false);
        let types = match saved.and_then(|row| row.get("types")) {
            None => DonationTypes::CoinOnly,
            Some(value) => match value.as_array().map(Vec::as_slice) {
                Some([]) => DonationTypes::Disabled,
                Some([coin]) if coin.as_u64() == Some(1) => DonationTypes::CoinOnly,
                _ => {
                    return Err(
                        "Donation types must be [] or [1]; diamond donation is disabled".into(),
                    )
                }
            },
        };
        Ok(Self {
            requested_donation: current.or(legacy).unwrap_or(false),
            types,
            claim,
            dry_run,
        })
    }

    pub(crate) fn requested_donation(&self) -> bool {
        self.requested_donation
    }

    pub(crate) fn types(&self) -> DonationTypes {
        self.types
    }

    pub(crate) fn donation_enabled(&self) -> bool {
        self.requested_donation && self.types == DonationTypes::CoinOnly
    }

    pub(crate) fn claim(&self) -> bool {
        self.claim
    }

    pub(crate) fn dry_run(&self) -> bool {
        self.dry_run
    }

    pub(crate) fn for_full_approval(mut self) -> Self {
        self.requested_donation = true;
        self.dry_run = false;
        self
    }

    pub(crate) fn requests_coin_donation(&self) -> bool {
        !self.dry_run && self.donation_enabled()
    }

    pub(crate) fn requests_box_claims(&self) -> bool {
        !self.dry_run && self.claim
    }

    pub(crate) fn is_read_only(&self) -> bool {
        !self.requests_coin_donation() && !self.requests_box_claims()
    }

    #[cfg(test)]
    pub(crate) fn requires_inspection(&self) -> bool {
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EquipmentRoot(u32);

impl EquipmentRoot {
    pub(crate) fn id(self) -> u32 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ValidatedEquipmentRoots {
    revision: String,
    ordered: Vec<EquipmentRoot>,
}

struct Recipe {
    group: u32,
    kind: u32,
    material: u32,
    coin: u32,
    next: u32,
}

fn native_number(value: &Value, key: &str, positive: bool) -> Result<u32, String> {
    value[key]
        .as_u64()
        .and_then(|number| u32::try_from(number).ok())
        .filter(|number| !positive || *number > 0)
        .ok_or_else(|| ROOT_ERROR.into())
}

fn native_ids(value: &Value) -> Result<Vec<u32>, String> {
    value
        .as_array()
        .ok_or_else(|| ROOT_ERROR.to_string())?
        .iter()
        .map(|value| {
            value
                .as_u64()
                .and_then(|number| u32::try_from(number).ok())
                .filter(|number| *number > 0)
                .ok_or_else(|| ROOT_ERROR.into())
        })
        .collect()
}

impl ValidatedEquipmentRoots {
    pub(crate) fn bundled() -> Result<Self, String> {
        Self::from_pinned(ROOT_RULES)
    }

    fn from_pinned(source: &str) -> Result<Self, String> {
        if format!("{:x}", Sha256::digest(source.as_bytes())) != ROOT_RULES_SHA256 {
            return Err(ROOT_ERROR.into());
        }
        let value: Value = serde_json::from_str(source).map_err(|_| ROOT_ERROR)?;
        Self::from_export(&value)
    }

    fn from_export(value: &Value) -> Result<Self, String> {
        let revision = value["revision"].as_str().ok_or(ROOT_ERROR)?;
        if value["schema"].as_u64() != Some(1)
            || revision.len() != 64
            || !revision
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(ROOT_ERROR.into());
        }
        let equipment = &value["equipment"];
        let rows = equipment["recipes"].as_array().ok_or(ROOT_ERROR)?;
        if rows.len() != 64 {
            return Err(ROOT_ERROR.into());
        }
        let mut recipes = BTreeMap::new();
        for row in rows {
            let id = native_number(row, "id", true)?;
            let recipe = Recipe {
                group: native_number(row, "group", true)?,
                kind: native_number(row, "type", true)?,
                material: native_number(row, "material", true)?,
                coin: native_number(row, "coin", true)?,
                next: native_number(row, "next", false)?,
            };
            native_number(row, "quantity", true)?;
            if recipe.group > 4 || recipe.kind > 4 || recipes.insert(id, recipe).is_some() {
                return Err(ROOT_ERROR.into());
            }
        }
        let groups = equipment["groups"].as_array().ok_or(ROOT_ERROR)?;
        if groups.len() != 4 {
            return Err(ROOT_ERROR.into());
        }
        let mut group_ids = BTreeSet::new();
        let mut kinds = BTreeSet::new();
        let mut seen = BTreeSet::new();
        let mut derived = Vec::new();
        for group in groups {
            let id = native_number(group, "id", true)?;
            let kind = native_number(group, "type", true)?;
            let root = native_number(group, "root", true)?;
            let products = native_ids(&group["products"])?;
            if id > 4
                || kind > 4
                || !group_ids.insert(id)
                || !kinds.insert(kind)
                || products.len() != 16
                || products.first() != Some(&root)
            {
                return Err(ROOT_ERROR.into());
            }
            for (index, product) in products.iter().enumerate() {
                let recipe = recipes.get(product).ok_or(ROOT_ERROR)?;
                if !seen.insert(*product)
                    || recipe.group != id
                    || recipe.kind != kind
                    || recipe.next != products.get(index + 1).copied().unwrap_or(0)
                    || if index == 0 {
                        recipes.contains_key(&recipe.material)
                    } else {
                        recipe.material != products[index - 1]
                    }
                {
                    return Err(ROOT_ERROR.into());
                }
            }
            derived.push(root);
        }
        if seen.len() != recipes.len() {
            return Err(ROOT_ERROR.into());
        }
        derived.sort_by_key(|id| (recipes[id].coin, *id));
        let selected = native_ids(&equipment["roots"])?;
        if selected != derived {
            return Err(ROOT_ERROR.into());
        }
        Ok(Self {
            revision: revision.into(),
            ordered: derived.into_iter().map(EquipmentRoot).collect(),
        })
    }

    pub(crate) fn revision(&self) -> &str {
        &self.revision
    }

    pub(crate) fn ordered(&self) -> &[EquipmentRoot] {
        &self.ordered
    }

    fn select(&self, id: u32) -> Result<EquipmentRoot, String> {
        self.ordered
            .iter()
            .copied()
            .find(|root| root.id() == id)
            .ok_or_else(|| "Selected product is not a validated lowest-tier equipment root".into())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EquipmentSelection {
    Disabled,
    Automatic,
    Root(EquipmentRoot),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EquipmentOptions {
    requested_base_id: u32,
    selection: EquipmentSelection,
    num: u8,
    times: u8,
    dry_run: bool,
    one_key: bool,
    contract_revision: String,
}

impl EquipmentOptions {
    pub(crate) fn parse(
        saved: Option<&Value>,
        roots: &ValidatedEquipmentRoots,
    ) -> Result<Self, String> {
        let saved = original(saved)?;
        let base_id = integer(saved, "base_id", 0, u32::MAX)?;
        let num = integer(saved, "num", 1, 1)? as u8;
        let times = integer(saved, "times", 1, 1)? as u8;
        let dry_run = boolean(saved, "dry_run")?.unwrap_or(true);
        let one_key = boolean(saved, "one_key")?.unwrap_or(false);
        if one_key {
            return Err(
                "Only one lowest-tier equipment is allowed; full-chain synthesis is disabled"
                    .into(),
            );
        }
        // Python returns before loading recipes when either numeric execution bound is zero.
        let selection = if num == 0 || times == 0 {
            EquipmentSelection::Disabled
        } else if base_id == 0 {
            EquipmentSelection::Automatic
        } else {
            EquipmentSelection::Root(roots.select(base_id)?)
        };
        Ok(Self {
            requested_base_id: base_id,
            selection,
            num,
            times,
            dry_run,
            one_key,
            contract_revision: roots.revision().into(),
        })
    }

    pub(crate) fn for_full_approval(mut self) -> Self {
        self.dry_run = false;
        self
    }

    #[cfg(test)]
    pub(crate) fn requested_base_id(&self) -> u32 {
        self.requested_base_id
    }

    #[cfg(test)]
    pub(crate) fn selection(&self) -> EquipmentSelection {
        self.selection
    }

    #[cfg(test)]
    pub(crate) fn num(&self) -> u8 {
        self.num
    }

    #[cfg(test)]
    pub(crate) fn times(&self) -> u8 {
        self.times
    }

    #[cfg(test)]
    pub(crate) fn dry_run(&self) -> bool {
        self.dry_run
    }

    #[cfg(test)]
    pub(crate) fn one_key(&self) -> bool {
        self.one_key
    }

    #[cfg(test)]
    pub(crate) fn contract_revision(&self) -> &str {
        &self.contract_revision
    }

    pub(crate) fn is_idle_before_reads(&self) -> bool {
        self.selection == EquipmentSelection::Disabled
    }

    #[cfg(test)]
    pub(crate) fn requires_inspection(&self) -> bool {
        !self.is_idle_before_reads()
    }

    pub(crate) fn requests_synthesis(&self) -> bool {
        !self.dry_run && !self.is_idle_before_reads()
    }

    pub(crate) fn is_read_only(&self) -> bool {
        !self.requests_synthesis()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn roots() -> ValidatedEquipmentRoots {
        ValidatedEquipmentRoots::bundled().unwrap()
    }

    fn equipment(value: &Value) -> Result<EquipmentOptions, String> {
        EquipmentOptions::parse(Some(value), &roots())
    }

    #[test]
    fn donation_original_defaults_keep_claims_enabled_without_enabling_paid_types() {
        let empty = json!({});
        for saved in [None, Some(&empty)] {
            let options = DonationOptions::parse(saved).unwrap();
            assert!(!options.requested_donation());
            assert!(!options.donation_enabled());
            assert_eq!(options.types(), DonationTypes::CoinOnly);
            assert!(options.claim());
            assert!(!options.dry_run());
            assert!(!options.requests_coin_donation());
            assert!(options.requests_box_claims());
            assert!(!options.is_read_only());
            assert!(options.requires_inspection());
        }
    }

    #[test]
    fn donation_legacy_fallback_precedes_defaults_and_explicit_new_false_wins() {
        let legacy = DonationOptions::parse(Some(&json!({"donate":true}))).unwrap();
        assert!(legacy.requested_donation());
        assert!(legacy.requests_coin_donation());
        for current in [false, true] {
            for old in [false, true] {
                let options = DonationOptions::parse(Some(&json!({
                    "do_donate":current,"donate":old,
                })))
                .unwrap();
                assert_eq!(options.requested_donation(), current);
                assert_eq!(options.requests_coin_donation(), current);
            }
        }
        let projected = DonationOptions::parse(Some(&json!({
            "do_donate":false,"donate":true,
        })))
        .unwrap();
        assert_ne!(legacy, projected);
    }

    #[test]
    fn donation_every_flag_and_empty_type_combination_preserves_plan_and_inspection() {
        for donate in [false, true] {
            for claim in [false, true] {
                for dry in [false, true] {
                    for coin in [false, true] {
                        let options = DonationOptions::parse(Some(&json!({
                            "do_donate":donate,"claim":claim,"dry_run":dry,
                            "types":if coin {json!([1])}else{json!([])},
                        })))
                        .unwrap();
                        assert_eq!(options.requested_donation(), donate);
                        assert_eq!(options.donation_enabled(), donate && coin);
                        assert_eq!(options.requests_coin_donation(), !dry && donate && coin);
                        assert_eq!(options.requests_box_claims(), !dry && claim);
                        assert_eq!(options.claim(), claim);
                        assert_eq!(options.dry_run(), dry);
                        assert!(options.requires_inspection());
                        assert_eq!(options.is_read_only(), dry || (!claim && !(donate && coin)));
                    }
                }
            }
        }
    }

    #[test]
    fn donation_invalid_ignored_alias_flags_and_types_refuse_before_inspection() {
        for key in ["do_donate", "donate", "claim", "dry_run"] {
            for invalid in [json!(null), json!(0), json!(1), json!("false"), json!([])] {
                let mut saved = json!({"do_donate":false,"types":[],"dry_run":true});
                saved[key] = invalid;
                assert!(DonationOptions::parse(Some(&saved)).is_err(), "{key}");
            }
        }
        for invalid in [
            json!([2]),
            json!([3]),
            json!([1, 2]),
            json!([1, 1]),
            json!([true]),
            json!([1.0]),
            json!("1"),
            json!(null),
            json!({}),
        ] {
            assert!(DonationOptions::parse(Some(&json!({
                "do_donate":false,"claim":false,"types":invalid,
            })))
            .is_err());
        }
    }

    #[test]
    fn raw_rows_are_not_mutated_and_unknown_archived_fields_never_enable_actions() {
        let donation = json!({
            "claim":false,"types":[],"command":13524,"price":0,
            "unlimited_diamonds":true,"legacy_private":{"execute":true},
        });
        let before = donation.clone();
        let options = DonationOptions::parse(Some(&donation)).unwrap();
        assert!(options.is_read_only());
        assert!(options.requires_inspection());
        assert_eq!(donation, before);
        let equipment = json!({
            "ids":[40103],"only_one":false,"max_rounds":50,
            "command":11081,"price":0,"execute":true,
        });
        let before = equipment.clone();
        let options = EquipmentOptions::parse(Some(&equipment), &roots()).unwrap();
        assert!(options.dry_run());
        assert!(!options.requests_synthesis());
        assert_eq!(options.selection(), EquipmentSelection::Automatic);
        assert_eq!(equipment, before);
    }

    #[test]
    fn absent_rows_default_but_explicit_nonobject_saved_rows_refuse() {
        assert!(DonationOptions::parse(None).is_ok());
        assert!(EquipmentOptions::parse(None, &roots()).is_ok());
        for invalid in [json!(null), json!(false), json!(0), json!(""), json!([])] {
            assert!(DonationOptions::parse(Some(&invalid)).is_err());
            assert!(EquipmentOptions::parse(Some(&invalid), &roots()).is_err());
        }
    }

    #[test]
    fn equipment_defaults_remain_preview_and_every_selected_root_is_typed() {
        let roots = roots();
        let defaults = EquipmentOptions::parse(None, &roots).unwrap();
        assert_eq!(defaults.requested_base_id(), 0);
        assert_eq!(defaults.selection(), EquipmentSelection::Automatic);
        assert_eq!(defaults.num(), 1);
        assert_eq!(defaults.times(), 1);
        assert!(defaults.dry_run());
        assert!(!defaults.one_key());
        assert!(defaults.requires_inspection());
        assert!(!defaults.requests_synthesis());
        assert_eq!(defaults.contract_revision(), roots.revision());
        assert_eq!(
            roots
                .ordered()
                .iter()
                .map(|root| root.id())
                .collect::<Vec<_>>(),
            vec![40102, 40202, 40302, 40402]
        );
        for root in roots.ordered() {
            let options = EquipmentOptions::parse(
                Some(&json!({
                    "base_id":root.id(),"dry_run":false,"num":1,"times":1,"one_key":false,
                })),
                &roots,
            )
            .unwrap();
            assert_eq!(options.selection(), EquipmentSelection::Root(*root));
            assert!(options.requests_synthesis());
            assert_eq!(options.requested_base_id(), root.id());
        }
    }

    #[test]
    fn equipment_zero_bounds_are_idle_before_reads_without_constructing_a_target() {
        for saved in [
            json!({"num":0}),
            json!({"times":0}),
            json!({"num":0,"times":0}),
            json!({"num":0,"base_id":40103,"dry_run":false}),
            json!({"times":0,"base_id":u32::MAX,"dry_run":false}),
        ] {
            let options = equipment(&saved).unwrap();
            assert!(options.is_idle_before_reads());
            assert!(!options.requires_inspection());
            assert!(!options.requests_synthesis());
            assert!(options.is_read_only());
            assert_eq!(options.selection(), EquipmentSelection::Disabled);
        }
        for saved in [
            json!({"num":0,"one_key":true}),
            json!({"times":0,"num":2}),
            json!({"num":0,"times":2}),
            json!({"num":0,"one_key":"false"}),
            json!({"times":0,"dry_run":"true"}),
            json!({"num":0,"base_id":true}),
        ] {
            assert!(equipment(&saved).is_err(), "{saved}");
        }
    }

    #[test]
    fn equipment_nonroots_bulk_full_chain_and_invalid_booleans_refuse_before_reads() {
        for saved in [
            json!({"base_id":40103}),
            json!({"base_id":1}),
            json!({"base_id":u32::MAX}),
            json!({"one_key":true}),
            json!({"num":2}),
            json!({"times":2}),
            json!({"dry_run":"false"}),
            json!({"dry_run":0}),
            json!({"one_key":null}),
        ] {
            assert!(equipment(&saved).is_err(), "{saved}");
        }
        for key in ["base_id", "num", "times"] {
            for invalid in [
                json!(true),
                json!(false),
                json!(-1),
                json!(1.0),
                json!("1"),
                json!(null),
                json!(u64::from(u32::MAX) + 1),
            ] {
                let mut saved = json!({});
                saved[key] = invalid;
                assert!(equipment(&saved).is_err(), "{key}: {saved}");
            }
        }
    }

    #[test]
    fn daily_explicit_execute_profile_does_not_change_standalone_defaults() {
        let standalone = equipment(&json!({})).unwrap();
        let daily = equipment(&json!({
            "dry_run":false,"base_id":0,"num":1,"times":1,"one_key":false,
        }))
        .unwrap();
        assert!(!standalone.requests_synthesis());
        assert!(daily.requests_synthesis());
        assert_eq!(standalone.selection(), daily.selection());
        assert_eq!(standalone.contract_revision(), daily.contract_revision());
    }

    #[test]
    fn single_batch_and_preset_can_reuse_the_same_raw_row_parser_without_defaults() {
        let raw = json!({"donate":true,"claim":false,"types":[1],"dry_run":true});
        let single = DonationOptions::parse(Some(&raw)).unwrap();
        let batch = DonationOptions::parse(Some(&raw)).unwrap();
        let preset = DonationOptions::parse(Some(&raw)).unwrap();
        assert_eq!(single, batch);
        assert_eq!(single, preset);
        assert!(single.requested_donation());
        assert!(!single.requests_coin_donation());
        let raw = json!({"base_id":40402,"one_key":false,"dry_run":false});
        assert_eq!(equipment(&raw).unwrap(), equipment(&raw).unwrap());
    }

    #[test]
    fn root_contract_is_byte_pinned_and_has_no_public_raw_id_constructor() {
        let roots = roots();
        assert_eq!(roots.ordered().len(), 4);
        assert!(
            ValidatedEquipmentRoots::from_pinned(&ROOT_RULES.replacen("40102", "49999", 1))
                .is_err()
        );
        assert!(ValidatedEquipmentRoots::from_pinned("{}").is_err());
        assert!(roots.select(40103).is_err());
        assert!(roots.select(0).is_err());
    }

    #[test]
    fn internal_root_validation_rejects_bools_duplicates_unknown_links_and_reordered_roots() {
        let original: Value = serde_json::from_str(ROOT_RULES).unwrap();
        let mut mutants = Vec::new();
        let mut invalid = original.clone();
        invalid["schema"] = json!(true);
        mutants.push(invalid);
        let mut invalid = original.clone();
        invalid["revision"] = json!("bad");
        mutants.push(invalid);
        let mut invalid = original.clone();
        invalid["equipment"]["roots"][0] = json!(true);
        mutants.push(invalid);
        let mut invalid = original.clone();
        invalid["equipment"]["roots"][1] = invalid["equipment"]["roots"][0].clone();
        mutants.push(invalid);
        let mut invalid = original.clone();
        invalid["equipment"]["roots"]
            .as_array_mut()
            .unwrap()
            .reverse();
        mutants.push(invalid);
        for field in [
            "id", "group", "type", "material", "quantity", "coin", "next",
        ] {
            let mut invalid = original.clone();
            invalid["equipment"]["recipes"][0][field] = json!(true);
            mutants.push(invalid);
        }
        let mut invalid = original.clone();
        invalid["equipment"]["recipes"][0]["next"] = json!(99999);
        mutants.push(invalid);
        let mut invalid = original.clone();
        invalid["equipment"]["recipes"][1]["material"] = json!(99999);
        mutants.push(invalid);
        let mut invalid = original.clone();
        invalid["equipment"]["groups"][1]["products"][0] =
            invalid["equipment"]["groups"][0]["products"][0].clone();
        mutants.push(invalid);
        for invalid in mutants {
            assert!(ValidatedEquipmentRoots::from_export(&invalid).is_err());
        }
    }
}
