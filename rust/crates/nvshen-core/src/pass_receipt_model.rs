//! Strict durable data. None of these deserializable records grants native authority.
use crate::{
    battlepass::{self, Options, Rules, State, Target},
    codec::Codec,
    inventory::battlepass::{receipt_record::ResourceRecord, AssetFields},
    transport::Packet,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

// Observes only the original expression/result; no data or authority is logged.
macro_rules! origin_refusal_r3 {
    ($point:literal => $condition:expr) => {{
        let refused=$condition;
        #[cfg(all(test,windows))]if refused{eprintln!("[pass-origin-r3-refusal] point={}",$point);}
        refused
    }};
    ($point:literal, $expression:expr) => {{
        let result=$expression;
        #[cfg(all(test,windows))]if result.is_err(){eprintln!("[pass-origin-r3-refusal] point={}",$point);}
        result
    }};
}
pub(crate) use origin_refusal_r3;

#[path="pass_composite_origin.rs"]
pub(crate) mod composite;

pub(crate) const CONTRACT: &str = "native-battlepass-four-family-receipts-v2";
pub(crate) const RULES_SHA256: &str =
    "CA58690EADEB122AAE97055B7D3410F05B022219D33433D108544654A26C2DB5";
pub(crate) const MAX_RECORD: usize = 256 * 1024 * 1024;

pub(crate) fn invalid() -> String {
    "Battlepass receipt evidence is invalid or changed; original records retained".into()
}
pub(crate) fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub(crate) fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub(crate) fn id(value: &str) -> bool {
    value.len() == 32
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub(crate) fn encode<T: Serialize>(value: &T) -> Result<String, String> {
    let raw = serde_json::to_string(value).map_err(|_| invalid())?;
    if raw.len() > MAX_RECORD {
        return Err(invalid());
    }
    Ok(raw)
}
pub(crate) fn decode<T: Serialize + serde::de::DeserializeOwned>(raw: &str) -> Result<T, String> {
    if raw.len() > MAX_RECORD {
        return Err(invalid());
    }
    let value = serde_json::from_str(raw).map_err(|_| invalid())?;
    // This also refuses duplicate keys, noncanonical map keys and trailing material.
    if encode(&value)? != raw {
        return Err(invalid());
    }
    Ok(value)
}
pub(crate) fn rules() -> Result<(Rules, AssetFields), String> {
    static RULES_CACHE: OnceLock<Result<(Rules, AssetFields), String>> = OnceLock::new();
    RULES_CACHE
        .get_or_init(|| {
            let rules_bytes = crate::embedded_json::battlepass_rules_bytes().map_err(|_| invalid())?;
            if format!("{:X}", Sha256::digest(rules_bytes)) != RULES_SHA256 {
                return Err(invalid());
            }
            let raw: Value = serde_json::from_slice(rules_bytes).map_err(|_| invalid())?;
            Ok((
                Rules::parse(&raw)?,
                AssetFields::from_config(&raw["diamondUnlocks"]["assetFields"])
                    .map_err(|_| invalid())?,
            ))
        })
        .clone()
}
pub(crate) fn option_value(value: &Options) -> Value {
    json!({
        "claim":value.claim,"meme_only":value.meme_only,
        "unlock_profitable":value.unlock_profitable,
        "allow_meme_resources":value.allow_meme_resources,
        "max_unlock_cost":value.max_unlock_cost,"dry_run":value.dry_run,
        "max_claim":value.max_claim,
    })
}

fn exact_keys(value: &Value, expected: &[&str]) -> bool {
    value.as_object().is_some_and(|object| {
        object.len() == expected.len() && expected.iter().all(|key| object.contains_key(*key))
    })
}

fn nullable_digest(value: &Value) -> bool {
    value.is_null() || value.as_str().is_some_and(digest)
}

fn valid_journal_evidence(value: &Value) -> bool {
    value.as_array().is_some_and(|rows| {
        if rows.len() > 4096 {
            return false;
        }
        let mut names = BTreeSet::new();
        rows.iter().all(|row| {
            exact_keys(row, &["file", "sha256"])
                && row["file"].as_str().is_some_and(|name| {
                    !name.is_empty()
                        && name.len() <= 4096
                        && name.ends_with(".json")
                        && !name.contains('/')
                        && !name.contains('\\')
                        && names.insert(name)
                })
                && row["sha256"].as_str().is_some_and(digest)
        })
    })
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Identity {
    pub(crate) query: u16,
    pub(crate) command: u16,
    pub(crate) group: u32,
    pub(crate) reward: u32,
    pub(crate) prayer_count: Option<u32>,
}
impl Identity {
    pub(crate) fn from_target(target: &Target) -> Self {
        let identity = target.identity();
        Self {
            query: identity.query,
            command: target.command(),
            group: identity.group,
            reward: identity.reward_id,
            prayer_count: identity.prayer_count,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) enum Intent {
    Unlock,
    Claim(Identity),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Track {
    pub(crate) reward: u32,
    pub(crate) junior: bool,
    pub(crate) senior: bool,
    pub(crate) items: BTreeMap<u32, u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Recipe {
    pub(crate) actions: Vec<Identity>,
    pub(crate) cost: u32,
    pub(crate) policy: String,
    pub(crate) tracks: Vec<Track>,
    pub(crate) items: BTreeMap<u32, u64>,
}

fn policy(value: &battlepass::Policy) -> &'static str {
    match value {
        battlepass::Policy::ImmediateDiamondReturn => "immediate-diamond-return",
        battlepass::Policy::UserAuthorizedMemeResources => "user-authorized-meme-resources",
        battlepass::Policy::AlreadyOwnedJunior => "already-owned-junior",
        battlepass::Policy::AlreadyOwnedTracks => "already-owned-tracks",
    }
}
impl Recipe {
    pub(crate) fn derive(
        state: &State,
        intent: &Intent,
        options: &Options,
        remaining: u32,
        now: u64,
    ) -> Result<Self, String> {
        let (rules, _) = rules()?;
        if options.preview()
            || remaining == 0
            || remaining > options.max_claim
            || !options.queries().contains(&state.query())
        {
            return Err(invalid());
        }
        if matches!(state.query(), 29331 | 29620) {
            let plan = match intent {
                Intent::Unlock => battlepass::plan_unlock(state, &rules, options, remaining, now)?,
                Intent::Claim(identity) => {
                    let plan = battlepass::plan_claim(state, &rules, options, remaining, now)?;
                    if plan.as_ref().and_then(|p| p.reward_ids.first()).copied()
                        != Some(identity.reward)
                        || identity.query != state.query()
                        || identity.command != if state.query() == 29331 { 29333 } else { 29622 }
                    {
                        return Err(invalid());
                    }
                    plan
                }
            }
            .ok_or_else(invalid)?;
            let mut actions = Vec::new();
            if let Some(target) = &plan.activation {
                actions.push(Identity::from_target(target));
            }
            for reward in &plan.reward_ids {
                actions.push(Identity {
                    query: plan.query,
                    command: if plan.query == 29331 { 29333 } else { 29622 },
                    group: plan.group,
                    reward: *reward,
                    prayer_count: None,
                });
            }
            if let Intent::Claim(identity) = intent {
                if actions.first() != Some(identity) {
                    return Err(invalid());
                }
            }
            Ok(Self {
                actions,
                cost: plan.cost,
                policy: policy(&plan.policy).into(),
                tracks: plan
                    .tracks
                    .iter()
                    .map(|track| Track {
                        reward: track.reward_id,
                        junior: track.junior,
                        senior: track.senior,
                        items: track.items.clone(),
                    })
                    .collect(),
                items: plan.items,
            })
        } else {
            let Intent::Claim(identity) = intent else {
                return Err(invalid());
            };
            let found = state
                .ready(&rules, now)?
                .into_iter()
                .find(|target| Identity::from_target(target) == *identity)
                .ok_or_else(invalid)?;
            Ok(Self {
                actions: vec![Identity::from_target(&found)],
                cost: 0,
                policy: "native-state-only-no-exported-items".into(),
                tracks: vec![],
                items: BTreeMap::new(),
            })
        }
    }
    pub(crate) fn claims(&self) -> usize {
        self.actions
            .iter()
            .filter(|action| ![29332, 29621].contains(&action.command))
            .count()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Frame {
    pub(crate) sequence: u64,
    pub(crate) command: u16,
    pub(crate) body: Vec<u8>,
    pub(crate) data: Value,
}
impl Frame {
    pub(crate) fn capture(codec: &Codec, packet: &Packet) -> Result<Self, String> {
        let data = crate::economic_resources::complete_native_packet(codec, packet)
            .map_err(|_| invalid())?
            .clone();
        Ok(Self {
            sequence: packet.sequence,
            command: packet.command,
            body: packet.body.to_vec(),
            data,
        })
    }
    pub(crate) fn validate(&self, codec: &Codec) -> Result<(), String> {
        if self.sequence == 0 || self.body.len() > 8 * 1024 * 1024 {
            return Err(invalid());
        }
        let decoded = codec
            .decode(self.command, &self.body)
            .map_err(|_| invalid())?;
        if !decoded.tail.is_empty() || decoded.data != self.data {
            return Err(invalid());
        }
        Ok(())
    }
    pub(crate) fn ack_for(&self, command: u16) -> Result<(), String> {
        let object = self.data.as_object().ok_or_else(invalid)?;
        if self.command != command
            || object.len() != 2
            || !object.contains_key("flag")
            || self.data["flag"].as_u64().is_none_or(|flag| flag > 1)
            || self.data["msg"].as_str().is_none()
        {
            return Err(invalid());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct StateFact {
    pub(crate) frame: Frame,
    /// Exact elapsed milliseconds from this run's original state receive Instant.
    pub(crate) at_ms: u64,
    pub(crate) now: i64,
    pub(crate) actor_cursor: u64,
}
impl StateFact {
    pub(crate) fn state(&self, codec: &Codec, rules: &Rules, query: u16) -> Result<State, String> {
        self.frame.validate(codec)?;
        if self.frame.command != query
            || self.actor_cursor < self.frame.sequence
            || crate::spending::server_day(self.now).is_err()
        {
            return Err(invalid());
        }
        State::parse(query, self.frame.data.clone(), rules)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredTarget {
    pub(crate) contract: String,
    pub(crate) rules_sha256: String,
    pub(crate) identity: String,
    pub(crate) run_id: String,
    pub(crate) rid: u32,
    pub(crate) server: String,
    pub(crate) name: String,
    pub(crate) day: i64,
    pub(crate) query: u16,
    pub(crate) options: Value,
    pub(crate) remaining: u32,
    pub(crate) intent: Intent,
    pub(crate) recipe: Recipe,
    pub(crate) initial: StateFact,
    pub(crate) before: ResourceRecord,
    pub(crate) origin: Value,
    pub(crate) policy: Option<Value>,
    pub(crate) deadline: Option<u64>,
}
impl StoredTarget {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if origin_refusal_r3!("target.shape.clause-0" => self.contract != CONTRACT)
            || origin_refusal_r3!("target.shape.clause-1" => self.rules_sha256 != RULES_SHA256)
            || origin_refusal_r3!("target.shape.clause-2" => !digest(&self.identity))
            || origin_refusal_r3!("target.shape.clause-3" => !id(&self.run_id))
            || origin_refusal_r3!("target.shape.clause-4" => self.rid == 0)
            || origin_refusal_r3!("target.shape.clause-5" => !crate::login::directory::valid_server_id(&self.server))
            || origin_refusal_r3!("target.shape.clause-6" => self.name.trim().is_empty())
            || origin_refusal_r3!("target.shape.clause-7" => self.name.len() > 512)
            || origin_refusal_r3!("target.shape.clause-8" => self.initial.at_ms != 0)
            || origin_refusal_r3!("target.shape.clause-9" => !self.origin.is_object())
            || origin_refusal_r3!("target.shape.clause-10" => crate::spending::server_day(self.initial.now).ok() != Some(self.day))
            || origin_refusal_r3!("target.shape.clause-11" => self.before.cursor > self.initial.actor_cursor)
            || origin_refusal_r3!("target.shape.clause-12" => self.initial.frame.sequence >= self.before.cursor)
        {
            return origin_refusal_r3!("target.original-group-0",Err(invalid()));
        }
        let codec = origin_refusal_r3!("target.codec",Codec::bundled().map_err(|_| invalid()))?;
        let (rules, _) = origin_refusal_r3!("target.rules",rules())?;
        origin_refusal_r3!("target.resource-record",self.before.validate(codec))?;
        let state = origin_refusal_r3!("target.initial-state",self.initial.state(codec, &rules, self.query))?;
        let options = origin_refusal_r3!("target.options",Options::parse(Some(&self.options)))?;
        let original = &self.origin["original"];
        let saved = &original["settings"];
        let legacy = &original["legacy"];
        let receipt_key = origin_refusal_r3!("target.receipt-key",crate::legacy_admission::battlepass::receipt_key(self.rid, &self.server))?;
        let is_composite = saved.get("kind").is_some();
        let raw_options = if is_composite { origin_refusal_r3!("target.composite",composite::for_target(saved, self))? }
            else { origin_refusal_r3!("target.canonical-source-replay",Options::replay_original_settings(saved))? };
        let empty_sources = serde_json::Map::new();
        let saved_sources = if is_composite { &empty_sources }
            else { origin_refusal_r3!("target.canonical-source-hashes",saved["sourceHashes"].as_object().ok_or_else(invalid))? };
        if origin_refusal_r3!("target.original.clause-0" => self.origin.as_object().is_none_or(|row| row.len() != 2))
            || origin_refusal_r3!("target.original.clause-1" => !exact_keys(original, &["settings", "legacy"]))
            || origin_refusal_r3!("target.original.clause-2" => !is_composite && (if saved.get("executionProfile").is_some(){!exact_keys(saved,&["revision","sourceHashes","options","row","executionProfile"])}else{!exact_keys(saved,&["revision","sourceHashes","options","row"])}))
            || origin_refusal_r3!("target.original.clause-3" => !exact_keys(
                legacy,
                &[
                    "kind",
                    "mode",
                    "entry",
                    "role",
                    "receiptKey",
                    "caretakerSha256",
                    "receiptSha256",
                    "pending",
                    "journals",
                    "nativeAuthority",
                ],
            ))
            || origin_refusal_r3!("target.original.clause-4" => !is_composite && (saved_sources.len() != 2
            || !saved_sources.contains_key("task_params.json")
            || !saved_sources.contains_key("unattended_settings.json")
            || saved_sources
                .values()
                .any(|value| !value.is_null() && value.as_str().is_none_or(|value| !digest(value)))
            || !nullable_digest(&saved["revision"])
            || !saved["row"].is_null() && !saved["row"].is_object()))
            || origin_refusal_r3!("target.original.clause-5" => option_value(&raw_options) != self.options)
            || origin_refusal_r3!("target.original.clause-6" => !is_composite && saved["options"] != self.options)
            || origin_refusal_r3!("target.original.clause-7" => !nullable_digest(&legacy["caretakerSha256"]))
            || origin_refusal_r3!("target.original.clause-8" => !nullable_digest(&legacy["receiptSha256"]))
            || origin_refusal_r3!("target.original.clause-9" => !legacy["pending"].is_null())
            || origin_refusal_r3!("target.original.clause-10" => !valid_journal_evidence(&legacy["journals"]))
            || origin_refusal_r3!("target.original.clause-11" => legacy["kind"] != "legacy-battlepass-file-fence")
            || origin_refusal_r3!("target.original.clause-12" => legacy["mode"] != "execute")
            || origin_refusal_r3!("target.original.clause-13" => legacy["nativeAuthority"] != false)
            || origin_refusal_r3!("target.original.clause-14" => !legacy["pending"].is_null())
            || origin_refusal_r3!("target.original.clause-15" => legacy["role"] != json!({"rid":self.rid,"server":self.server}))
            || origin_refusal_r3!("target.original.clause-16" => legacy["receiptKey"].as_str() != Some(receipt_key.as_str()))
            || origin_refusal_r3!("target.original.clause-17" => !["battlepass", "actclaim-native-holiday"]
                .contains(&legacy["entry"].as_str().ok_or_else(invalid)?))
            || origin_refusal_r3!("target.original.clause-18" => legacy["entry"] == "actclaim-native-holiday"
                && (self.query != 29331 || self.recipe.cost > 0))
        {
            return origin_refusal_r3!("target.original-group-1",Err(invalid()));
        }
        origin_refusal_r3!("target.scope-record",crate::quickbattle::scope_record(&self.origin["scope"], self.rid, &self.server, self.day))?;
        if self.origin["scope"]["name"] != self.name {
            return origin_refusal_r3!("target.original-group-2",Err(invalid()));
        }
        if origin_refusal_r3!("target.recipe.clause-0" => option_value(&options) != self.options)
            || origin_refusal_r3!("target.recipe.clause-1" => origin_refusal_r3!("target.recipe-derive",Recipe::derive(
                &state,
                &self.intent,
                &options,
                self.remaining,
                self.initial.now as u64,
            ))? != self.recipe)
            || origin_refusal_r3!("target.recipe.clause-2" => self.recipe.actions.is_empty())
            || origin_refusal_r3!("target.recipe.clause-3" => self.recipe.actions.len() > 51)
        {
            return origin_refusal_r3!("target.original-group-3",Err(invalid()));
        }
        if self.recipe.cost > 0 {
            let value = self.policy.as_ref().ok_or_else(invalid)?;
            let policy: crate::spending::Policy =
                serde_json::from_value(value.clone()).map_err(|_| invalid())?;
            policy.validate().map_err(|_| invalid())?;
            if serde_json::to_value(policy).map_err(|_| invalid())? != *value {
                return origin_refusal_r3!("target.original-group-4",Err(invalid()));
            }
            if self.before.total()? < u64::from(self.recipe.cost) {
                return origin_refusal_r3!("target.original-group-5",Err(invalid()));
            }
        } else if self.policy.is_some() {
            return origin_refusal_r3!("target.original-group-6",Err(invalid()));
        }
        let expected = match self.query {
            29331 | 29620 => Some(
                (self.initial.now as u64)
                    .checked_add(state.value()["end_time"].as_u64().ok_or_else(invalid)?)
                    .ok_or_else(invalid)?,
            ),
            24952 => Some(state.value()["end_time"].as_u64().ok_or_else(invalid)?),
            25219 => None,
            _ => return Err(invalid()),
        };
        if expected != self.deadline {
            return origin_refusal_r3!("target.original-group-7",Err(invalid()));
        }
        origin_refusal_r3!("target.encode",encode(self))?;
        Ok(())
    }
    pub(crate) fn canonical(&self) -> Result<String, String> {
        let (rules, _) = rules()?;
        let state = State::parse(self.query, self.initial.frame.data.clone(), &rules)?;
        let period = match self.query {
            24952 => json!({
                "period":state.value()["period"],"end":self.deadline,
                "covered":state.value()["list"].as_array().ok_or_else(invalid)?.iter()
                    .filter(|row|row["id"].as_u64()<=state.value()["lev"].as_u64())
                    .filter_map(|row|{
                        let free=row["award_status"]==0;
                        let paid=state.value()["rmb_status"]==1&&row["rmb_award_status"]==0;
                        (free||paid).then(||json!({"id":row["id"],"free":free,"paid":paid}))
                    }).collect::<Vec<_>>(),
            }),
            29331 | 29620 => json!({"group":self.recipe.actions[0].group,"end":self.deadline}),
            25219 => {
                let identity = &self.recipe.actions[0];
                let row = state.value()["recruit_list"]
                    .as_array()
                    .ok_or_else(invalid)?
                    .iter()
                    .find(|row| row["group_id"] == identity.group)
                    .ok_or_else(invalid)?;
                json!({"group":identity.group,"reset":row["reset_time"],
                    "originalCount":identity.prayer_count,"claimed":row["do_awards"]})
            }
            _ => return Err(invalid()),
        };
        encode(&json!([
            self.rid,
            self.server,
            self.query,
            period,
            self.recipe.actions,
            self.recipe.tracks
        ]))
    }
    pub(crate) fn target_for(&self, before: &StateFact, index: usize) -> Result<Target, String> {
        let codec = Codec::bundled().map_err(|_| invalid())?;
        let (rules, _) = rules()?;
        let state = before.state(codec, &rules, self.query)?;
        let action = self.recipe.actions.get(index).ok_or_else(invalid)?;
        if [29332, 29621].contains(&action.command) {
            let options = Options::parse(Some(&self.options))?;
            battlepass::plan_unlock(&state, &rules, &options, self.remaining, before.now as u64)?
                .and_then(|plan| plan.activation)
                .filter(|target| Identity::from_target(target) == *action)
                .ok_or_else(invalid)
        } else {
            state
                .ready(&rules, before.now as u64)?
                .into_iter()
                .find(|target| Identity::from_target(target) == *action)
                .ok_or_else(invalid)
        }
    }
    pub(crate) fn check_deadline(&self, native_now: i64, elapsed_ms: u64) -> Result<(), String> {
        let elapsed_now = self
            .initial
            .now
            .checked_add(i64::try_from(elapsed_ms / 1000).map_err(|_| invalid())?)
            .ok_or_else(invalid)?;
        if native_now < self.initial.now
            || elapsed_now < self.initial.now
            || self.deadline.is_some_and(|end| {
                native_now < 0
                    || native_now as u64 >= end
                    || elapsed_now < 0
                    || elapsed_now as u64 >= end
            })
        {
            return Err(invalid());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Wire {
    pub(crate) cursor: u64,
    pub(crate) now: i64,
    pub(crate) scope: Value,
}
impl Wire {
    pub(crate) fn validate(&self, target: &StoredTarget, before: &StateFact) -> Result<(), String> {
        crate::quickbattle::scope_record(&self.scope, target.rid, &target.server, target.day)?;
        if self.cursor < before.actor_cursor
            || self.now < before.now
            || self.scope["serverTime"].as_i64() != Some(self.now)
            || self.scope["name"] != target.name
            || target.deadline.is_some_and(|end| self.now as u64 >= end)
        {
            return Err(invalid());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Step {
    pub(crate) before: StateFact,
    pub(crate) wire: Option<Wire>,
    pub(crate) ack: Option<Frame>,
    pub(crate) after: Option<StateFact>,
    pub(crate) debit: Option<ResourceRecord>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", deny_unknown_fields)]
pub(crate) enum Terminal {
    ManagedDelivery {
        resources: Box<ResourceRecord>,
        final_state: StateFact,
        published: NativeMoment,
    },
    /// Original elite/prayer rules export no complete expected-item contract.
    NativeStateOnly {
        state_sequence: u64,
    },
    NotSent {
        original_sha256: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct NativeMoment {
    pub(crate) now: i64,
    pub(crate) at_ms: u64,
    pub(crate) scope: Value,
}
impl NativeMoment {
    pub(crate) fn validate(&self, target: &StoredTarget) -> Result<(), String> {
        crate::quickbattle::scope_record(&self.scope, target.rid, &target.server, target.day)?;
        if self.scope["serverTime"].as_i64() != Some(self.now) || self.scope["name"] != target.name
        {
            return Err(invalid());
        }
        target.check_deadline(self.now, self.at_ms)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct NativeCloseEvidence {
    pub(crate) receipt: String,
    pub(crate) progress_sha256: String,
    pub(crate) state_sequence: u64,
    pub(crate) moment: NativeMoment,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Progress {
    pub(crate) steps: Vec<Step>,
    pub(crate) terminal: Option<Terminal>,
    pub(crate) unknown: Vec<String>,
    pub(crate) awaiting_native_close: bool,
    pub(crate) native_close: Option<NativeCloseEvidence>,
}
impl Progress {
    pub(crate) fn reserved(target: &StoredTarget) -> Self {
        Self {
            steps: vec![Step {
                before: target.initial.clone(),
                wire: None,
                ack: None,
                after: None,
                debit: None,
            }],
            terminal: None,
            unknown: vec![],
            awaiting_native_close: false,
            native_close: None,
        }
    }
    pub(crate) fn confirmed_claims(&self, target: &StoredTarget) -> usize {
        self.steps
            .iter()
            .enumerate()
            .filter(|(index, step)| {
                step.after.is_some()
                    && ![29332, 29621].contains(&target.recipe.actions[*index].command)
            })
            .count()
    }
    pub(crate) fn state(&self) -> &'static str {
        match &self.terminal {
            Some(Terminal::ManagedDelivery { .. }) => "confirmed",
            Some(Terminal::NativeStateOnly { .. }) => "native_confirmed",
            Some(Terminal::NotSent { .. }) => "not_sent",
            None if self.steps.iter().any(|step| step.after.is_some()) => "state_confirmed",
            None if self.steps.iter().any(|step| step.wire.is_some()) => "attempted",
            None => "reserved",
        }
    }
    pub(crate) fn pending(&self) -> bool {
        self.terminal.is_none() || self.awaiting_native_close
    }
    pub(crate) fn income(&self, target: &StoredTarget) -> u64 {
        if matches!(self.terminal, Some(Terminal::ManagedDelivery { .. })) {
            target.recipe.items.get(&3).copied().unwrap_or(0)
        } else {
            0
        }
    }
    pub(crate) fn debit(&self) -> Option<&ResourceRecord> {
        self.steps.first().and_then(|step| step.debit.as_ref())
    }
    pub(crate) fn validate(&self, target: &StoredTarget) -> Result<(), String> {
        target.validate()?;
        if self.steps.is_empty()
            || self.steps.len() > target.recipe.actions.len()
            || self.steps[0].before != target.initial
            || self.unknown.len() > 16
            || self
                .unknown
                .iter()
                .any(|text| text.is_empty() || text.len() > 2048)
        {
            return Err(invalid());
        }
        match (
            &self.terminal,
            self.awaiting_native_close,
            &self.native_close,
        ) {
            (None, false, None) | (Some(Terminal::NotSent { .. }), false, None) => {}
            (
                Some(Terminal::ManagedDelivery { .. } | Terminal::NativeStateOnly { .. }),
                true,
                None,
            )
            | (
                Some(Terminal::ManagedDelivery { .. } | Terminal::NativeStateOnly { .. }),
                true,
                Some(_),
            )
            | (
                Some(Terminal::ManagedDelivery { .. } | Terminal::NativeStateOnly { .. }),
                false,
                Some(_),
            ) => {}
            _ => return Err(invalid()),
        }
        let codec = Codec::bundled().map_err(|_| invalid())?;
        let (rules, fields) = rules()?;
        for (index, step) in self.steps.iter().enumerate() {
            let before = step.before.state(codec, &rules, target.query)?;
            let action = target.target_for(&step.before, index)?;
            if crate::spending::server_day(step.before.now).ok() != Some(target.day) {
                return Err(invalid());
            }
            if index > 0 {
                let previous = &self.steps[index - 1];
                let after = previous.after.as_ref().ok_or_else(invalid)?;
                if target.recipe.cost > 0 && index == 1 && previous.debit.is_none()
                    || step.before.frame.sequence < after.frame.sequence
                    || step.before.at_ms < after.at_ms
                    || step.before.now < after.now
                    || previous
                        .debit
                        .as_ref()
                        .is_some_and(|debit| step.before.actor_cursor < debit.cursor)
                {
                    return Err(invalid());
                }
                let mut expected = after.state(codec, &rules, target.query)?.value().clone();
                if matches!(target.query, 29331 | 29620) {
                    let old = expected["end_time"].as_u64().ok_or_else(invalid)?;
                    let new = before.value()["end_time"].as_u64().ok_or_else(invalid)?;
                    if new == 0
                        || new > old
                        || old - new > (step.before.at_ms - after.at_ms) / 1000 + 3
                    {
                        return Err(invalid());
                    }
                    expected["end_time"] = json!(new);
                }
                if *before.value() != expected {
                    return Err(invalid());
                }
            }
            if let Some(wire) = &step.wire {
                wire.validate(target, &step.before)?;
            }
            if let Some(ack) = &step.ack {
                let wire = step.wire.as_ref().ok_or_else(invalid)?;
                ack.validate(codec)?;
                if ack.sequence <= wire.cursor || ack.command != action.command() {
                    return Err(invalid());
                }
                ack.ack_for(action.command())?;
            }
            if let Some(after) = &step.after {
                let ack = step.ack.as_ref().ok_or_else(invalid)?;
                let wire = step.wire.as_ref().ok_or_else(invalid)?;
                let native = after.state(codec, &rules, target.query)?;
                battlepass::confirmed_ack(ack.command, &ack.data)?;
                if after.frame.sequence <= ack.sequence
                    || after.at_ms < step.before.at_ms
                    || after.now < wire.now
                    || crate::spending::server_day(after.now).ok() != Some(target.day)
                    || !before.confirm_after(
                        &action,
                        &native,
                        &rules,
                        (after.at_ms - step.before.at_ms) / 1000,
                    )?
                {
                    return Err(invalid());
                }
            }
            if let Some(debit) = &step.debit {
                if index != 0 || target.recipe.cost == 0 || step.after.is_none() {
                    return Err(invalid());
                }
                debit.validate(codec)?;
                debit.debit(
                    &target.before,
                    step.wire.as_ref().ok_or_else(invalid)?.cursor,
                    u64::from(target.recipe.cost),
                )?;
                if debit.cursor < step.after.as_ref().ok_or_else(invalid)?.frame.sequence {
                    return Err(invalid());
                }
            }
            if step.wire.is_none()
                && (step.ack.is_some() || step.after.is_some() || step.debit.is_some())
            {
                return Err(invalid());
            }
        }
        match &self.terminal {
            Some(Terminal::NotSent { original_sha256 }) => {
                if self.steps.len() != 1
                    || self.steps[0].wire.is_some()
                    || *original_sha256 != hash(encode(target)?.as_bytes())
                {
                    return Err(invalid());
                }
            }
            Some(terminal) => {
                if self.steps.len() != target.recipe.actions.len()
                    || self.steps.iter().any(|step| step.after.is_none())
                    || self.confirmed_claims(target) != target.recipe.claims()
                {
                    return Err(invalid());
                }
                let last = self.steps.last().ok_or_else(invalid)?;
                let wire = last.wire.as_ref().ok_or_else(invalid)?.cursor;
                let after_sequence = last.after.as_ref().ok_or_else(invalid)?.frame.sequence;
                match terminal {
                    Terminal::ManagedDelivery {
                        resources,
                        final_state,
                        published,
                    } if matches!(target.query, 29331 | 29620) => {
                        if target.recipe.cost > 0 && self.debit().is_none() {
                            return Err(invalid());
                        }
                        let before = last.before.state(codec, &rules, target.query)?;
                        let final_native = final_state.state(codec, &rules, target.query)?;
                        let action = target.target_for(&last.before, self.steps.len() - 1)?;
                        if final_state.frame.sequence < after_sequence
                            || final_state.at_ms < last.before.at_ms
                            || final_state.now < last.after.as_ref().ok_or_else(invalid)?.now
                            || crate::spending::server_day(final_state.now).ok() != Some(target.day)
                            || target.deadline.is_some_and(|end| {
                                final_state.now < 0 || final_state.now as u64 >= end
                            })
                            || !before.confirm_after(
                                &action,
                                &final_native,
                                &rules,
                                (final_state.at_ms - last.before.at_ms) / 1000,
                            )?
                        {
                            return Err(invalid());
                        }
                        resources.delivery(
                            &target.before,
                            self.debit()
                                .map(|debit| (debit, u64::from(target.recipe.cost))),
                            wire,
                            &target.recipe.items,
                            &fields,
                        )?;
                        resources.validate(codec)?;
                        if resources.cursor < final_state.frame.sequence {
                            return Err(invalid());
                        }
                        published.validate(target)?;
                        if published.at_ms < final_state.at_ms || published.now < final_state.now {
                            return Err(invalid());
                        }
                    }
                    Terminal::NativeStateOnly { state_sequence }
                        if matches!(target.query, 24952 | 25219) =>
                    {
                        if *state_sequence != after_sequence {
                            return Err(invalid());
                        }
                    }
                    _ => return Err(invalid()),
                }
            }
            None => {}
        }
        if let Some(close) = &self.native_close {
            let state_sequence = match self.terminal.as_ref().ok_or_else(invalid)? {
                Terminal::ManagedDelivery { final_state, .. } => final_state.frame.sequence,
                Terminal::NativeStateOnly { state_sequence } => *state_sequence,
                Terminal::NotSent { .. } => return Err(invalid()),
            };
            let mut before_close = self.clone();
            before_close.awaiting_native_close = true;
            before_close.native_close = None;
            if !id(&close.receipt)
                || !digest(&close.progress_sha256)
                || close.state_sequence != state_sequence
                || close.progress_sha256 != hash(encode(&before_close)?.as_bytes())
            {
                return Err(invalid());
            }
            close.moment.validate(target)?;
            let (last_ms, last_now) = match self.terminal.as_ref().ok_or_else(invalid)? {
                Terminal::ManagedDelivery { published, .. } => (published.at_ms, published.now),
                Terminal::NativeStateOnly { .. } => {
                    let state = self
                        .steps
                        .last()
                        .and_then(|step| step.after.as_ref())
                        .ok_or_else(invalid)?;
                    (state.at_ms, state.now)
                }
                Terminal::NotSent { .. } => return Err(invalid()),
            };
            if close.moment.at_ms < last_ms || close.moment.now < last_now {
                return Err(invalid());
            }
        }
        encode(self)?;
        Ok(())
    }
}
