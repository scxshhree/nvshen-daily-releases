//! Durable original daily-dungeon attempts, including free quota consumption.
//! This child has no production factory for original Actor authority.
use super::{Error, Journal};
use crate::{
    assets::SessionNonce,
    codec::{self, Codec},
    stonedun::{
        StonedunAck, StonedunBattle, StonedunCombatState, StonedunNext, StonedunObservedOutcome,
        StonedunOptions, StonedunPlanner, StonedunProposal, StonedunRules, StonedunState, StonedunStats,
    },
    transport::Packet,
};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, path::PathBuf, sync::Arc, time::Duration};
use tokio::time::Instant;

const TABLE: &str = "stonedun_attempts_v1";
#[path = "economic_stonedun_preflight.rs"]
mod public_preflight;
const LIMIT: usize = 4 * 1024 * 1024;
const MAX_ROWS: usize = 100_000;
const FINAL_PACKETS: usize = 2048;
const FINAL_FRESH: Duration = Duration::from_secs(9);
const COLUMNS: &[&str] = &[
    "id", "identity", "role_key", "day", "kind", "attempt_index", "run_owner",
    "before_json", "state", "handoff_json", "ack_json", "known_json", "cost_json",
    "terminal_json", "debit_id", "version", "created", "updated",
];

fn hash(bytes: &[u8]) -> String {
    format!("{:X}", Sha256::digest(bytes))
}
fn valid_hash(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}
fn raw<T: Serialize>(value: &T) -> Result<String, Error> {
    let value = serde_json::to_string(value).map_err(|_| Error::Invalid)?;
    if value.len() > LIMIT {
        return Err(Error::Invalid);
    }
    Ok(value)
}
fn parse<T: for<'de> Deserialize<'de> + Serialize>(value: &str) -> Result<T, Error> {
    if value.len() > LIMIT {
        return Err(Error::Storage);
    }
    let parsed: T = serde_json::from_str(value).map_err(|_| Error::Storage)?;
    if raw(&parsed).map_err(|_| Error::Storage)? != value {
        return Err(Error::Storage);
    }
    Ok(parsed)
}
fn number(value: &Value, key: &str) -> Result<u32, Error> {
    value[key].as_u64().and_then(|value| u32::try_from(value).ok()).ok_or(Error::Proof)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Source {
    path: PathBuf,
    sha256: String,
}
impl Source {
    fn validate(&self) -> Result<(), Error> {
        if !crate::migration_lineage::historical_absolute(&self.path) || !valid_hash(&self.sha256) {
            return Err(Error::Invalid);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct OriginalSource {
    account: String,
    channel: String,
    rid: u32,
    server: String,
    name: String,
    accounts: Source,
    settings: Source,
    imported: Option<Source>,
    saved_options: Value,
    saved_policy: Value,
    policy_sha256: String,
}
impl OriginalSource {
    fn identity(&self) -> Result<String, Error> {
        crate::spending::identity(&self.account, &self.channel, self.rid, &self.server)
            .map_err(|_| Error::Invalid)
    }
    fn role_key(&self) -> Result<String, Error> {
        crate::legacy_giftcode::role_digest(self.rid, &self.server).map_err(|_| Error::Invalid)
    }
    fn validate(&self) -> Result<(), Error> {
        self.accounts.validate()?;
        self.settings.validate()?;
        if let Some(source) = &self.imported {
            source.validate()?;
        }
        self.identity()?;
        self.role_key()?;
        if self.name.is_empty() || self.name.chars().any(char::is_control) {
            return Err(Error::Invalid);
        }
        StonedunOptions::parse_normalized(&self.saved_options).map_err(|_| Error::Invalid)?;
        if self.saved_policy.is_null() {
            if self.policy_sha256 != hash(b"null") { return Err(Error::Invalid); }
        } else {
            let policy: crate::spending::Policy =
                serde_json::from_value(self.saved_policy.clone()).map_err(|_| Error::Invalid)?;
            policy.validate().map_err(|_| Error::Invalid)?;
            if hash(raw(&policy)?.as_bytes()) != self.policy_sha256 {
                return Err(Error::Invalid);
            }
        }
        Ok(())
    }
}

/// Persisted evidence is validated data, not a live execution credential.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Before {
    schema: u8,
    journal: PathBuf,
    origin: OriginalSource,
    run_owner: uuid::Uuid,
    attempt_owner: uuid::Uuid,
    day: i64,
    native_timestamp: i64,
    native_clock: Value,
    proposal: Value,
    request_body: Vec<u8>,
    wallet: Value,
    #[serde(skip)]
    validated_proposal: std::sync::OnceLock<(String, StonedunProposal)>,
}

impl PartialEq for Before {
    fn eq(&self, other: &Self) -> bool {
        self.schema == other.schema && self.journal == other.journal
            && self.origin == other.origin && self.run_owner == other.run_owner
            && self.attempt_owner == other.attempt_owner && self.day == other.day
            && self.native_timestamp == other.native_timestamp
            && self.native_clock == other.native_clock && self.proposal == other.proposal
            && self.request_body == other.request_body && self.wallet == other.wallet
    }
}
impl Eq for Before {}

impl Before {
    fn proposal(&self) -> Result<StonedunProposal, Error> {
        let fingerprint = self.digest()?;
        self.proposal_at_fingerprint(&fingerprint)
    }

    fn proposal_at_fingerprint(&self, fingerprint: &str) -> Result<StonedunProposal, Error> {
        if let Some((original, proposal)) = self.validated_proposal.get() {
            if original == fingerprint {
                return Ok(proposal.clone());
            }
        }
        let proposal = self.validate_proposal()?;
        let _ = self.validated_proposal.set((fingerprint.into(), proposal.clone()));
        Ok(proposal)
    }

    fn validated(&self) -> Result<ValidatedBefore<'_>, Error> {
        let fingerprint = self.digest()?;
        let proposal = self.proposal_at_fingerprint(&fingerprint)?;
        Ok(ValidatedBefore { before: self, fingerprint, proposal })
    }

    fn validate_proposal(&self) -> Result<StonedunProposal, Error> {
        #[cfg(test)]
        BEFORE_VALIDATIONS.with(|count| count.set(count.get() + 1));
        self.origin.validate()?;
        if self.schema != 1
            || !crate::migration_lineage::historical_absolute(&self.journal)
            || crate::migration_lineage::historical_file_name(&self.journal) != Some("diamond_spending.sqlite3")
            || self.run_owner.is_nil()
            || self.attempt_owner.is_nil()
            || crate::spending::server_day(self.native_timestamp).map_err(|_| Error::Invalid)? != self.day
        {
            return Err(Error::Invalid);
        }
        let codec = Codec::bundled().map_err(|_| Error::Invalid)?;
        let clock = packet(codec, &self.native_clock)?;
        if clock.command != 1199
            || i64::from(number(clock.data.as_ref().unwrap(), "time")?) != self.native_timestamp
        { return Err(Error::Invalid); }
        let rules = StonedunRules::bundled().map_err(|_| Error::Invalid)?;
        let original = &self.proposal;
        let role = packet(codec, &original["stats"]["role10301"])?;
        let power = packet(codec, &original["stats"]["power"])?;
        if role.data.as_ref().unwrap()["rid"] != self.origin.rid
            || role.data.as_ref().unwrap()["srv_id"] != self.origin.server
            || role.data.as_ref().unwrap()["name"] != self.origin.name
        {
            return Err(Error::Invalid);
        }
        let stats = StonedunStats::from_packets(
            codec, &role, (power.command == 10306).then_some(&power),
        ).map_err(|_| Error::Invalid)?;
        let state = StonedunState::from_packet(
            codec, &packet(codec, &original["before"]["native13030"])?,
            &rules, Some(stats.level()),
        ).map_err(|_| Error::Invalid)?;
        let combat = if original["combat20030"].is_null() {
            None
        } else {
            Some(StonedunCombatState::from_packet(
                codec, &packet(codec, &original["combat20030"])?,
            ).map_err(|_| Error::Invalid)?)
        };
        let kind = u8::try_from(number(&original["stage"], "dun_type")?).map_err(|_| Error::Invalid)?;
        let round = u8::try_from(number(original, "round")?).map_err(|_| Error::Invalid)?;
        let options = StonedunOptions::parse_normalized(&self.origin.saved_options)
            .map_err(|_| Error::Invalid)?;
        let proposal = match StonedunPlanner::new(rules, options)
            .plan_kind(&state, &stats, combat.as_ref(), kind, round)
            .map_err(|_| Error::Invalid)?
        {
            StonedunNext::Proposal(proposal) => *proposal,
            _ => return Err(Error::Invalid),
        };
        if proposal.evidence() != *original
            || codec.encode(proposal.command().id(), &proposal.request_values())
                .map_err(|_| Error::Invalid)? != self.request_body
        {
            return Err(Error::Invalid);
        }
        if proposal.required_gold() != 0 && self.origin.saved_policy.is_null() {
            return Err(Error::Invalid);
        }
        let wallet = packet(codec, &self.wallet)?;
        if wallet.command != 10302 {
            return Err(Error::Invalid);
        }
        for key in ["gold", "red_gold", "coin"] {
            number(wallet.data.as_ref().unwrap(), key)?;
        }
        if proposal.required_gold() != 0
            && (number(wallet.data.as_ref().unwrap(), "red_gold")? != 0
                || number(wallet.data.as_ref().unwrap(), "gold")? < proposal.required_gold())
        {
            return Err(Error::Invalid);
        }
        Ok(proposal)
    }
    fn validate(&self) -> Result<(), Error> {
        self.proposal().map(|_| ())
    }
    fn digest(&self) -> Result<String, Error> {
        #[cfg(test)]
        BEFORE_DIGESTS.with(|count| count.set(count.get() + 1));
        Ok(hash(raw(self)?.as_bytes()))
    }
    fn amount(&self) -> Result<u32, Error> {
        Ok(self.proposal()?.required_gold())
    }
    fn kind(&self) -> Result<u8, Error> {
        Ok(self.proposal()?.stage().kind())
    }
    fn attempt(&self) -> Result<u8, Error> {
        Ok(self.proposal()?.attempt_index())
    }
    fn cursor(&self) -> Result<u64, Error> {
        let mut cursor = number_sequence(&self.proposal["before"]["native13030"])?
            .max(number_sequence(&self.proposal["stats"]["role10301"])?)
            .max(number_sequence(&self.proposal["stats"]["power"])?)
            .max(number_sequence(&self.wallet)?)
            .max(number_sequence(&self.native_clock)?);
        if !self.proposal["combat20030"].is_null() {
            cursor = cursor.max(number_sequence(&self.proposal["combat20030"])?);
        }
        Ok(cursor)
    }
    fn debit_id(&self) -> Result<Option<String>, Error> {
        if self.amount()? == 0 { return Ok(None); }
        let binding = raw(&json!(["stonedun-funding-v1",self.digest()?]))?;
        Ok(Some(hash(binding.as_bytes())[..32].to_ascii_lowercase()))
    }
}

/// Pure derivations live only as long as the exact immutable BEFORE borrow.
struct ValidatedBefore<'a> {
    before: &'a Before,
    fingerprint: String,
    proposal: StonedunProposal,
}

impl ValidatedBefore<'_> {
    fn debit_id(&self) -> Result<Option<String>, Error> {
        if self.proposal.required_gold() == 0 { return Ok(None); }
        let binding = raw(&json!(["stonedun-funding-v1", self.fingerprint]))?;
        Ok(Some(hash(binding.as_bytes())[..32].to_ascii_lowercase()))
    }
}

#[cfg(test)]
std::thread_local! {
    static BEFORE_VALIDATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static BEFORE_DIGESTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static KNOWN_VALIDATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static RESOURCE_VALIDATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static ROW_SCAN_METRICS: std::cell::Cell<(u64, u64, u128)> = const { std::cell::Cell::new((0, 0, 0)) };
}

#[cfg(test)]
pub(crate) fn reset_stonedun_scan_metrics() {
    ROW_SCAN_METRICS.with(|metrics| metrics.set((0, 0, 0)));
    BEFORE_DIGESTS.with(|count| count.set(0));
}

#[cfg(test)]
pub(crate) fn stonedun_scan_metrics() -> (u64, u64, u128, usize) {
    let (scans, rows, elapsed) = ROW_SCAN_METRICS.with(std::cell::Cell::get);
    (scans, rows, elapsed, BEFORE_DIGESTS.with(std::cell::Cell::get))
}

#[cfg(test)]
struct RowScanTimer {
    started: std::time::Instant,
    rows: u64,
}

#[cfg(test)]
impl Drop for RowScanTimer {
    fn drop(&mut self) {
        ROW_SCAN_METRICS.with(|metrics| {
            let (scans, rows, elapsed) = metrics.get();
            metrics.set((scans + 1, rows + self.rows,
                elapsed + self.started.elapsed().as_micros()));
        });
    }
}

fn packet(codec: &Codec, fact: &Value) -> Result<Packet, Error> {
    if fact.as_object().is_none_or(|object| object.len() != 4) {
        return Err(Error::Proof);
    }
    let command = u16::try_from(number(fact, "command")?).map_err(|_| Error::Proof)?;
    let sequence = fact["sequence"].as_u64().filter(|value| *value > 0).ok_or(Error::Proof)?;
    let fields = codec.schema.recv.get(&command.to_string()).ok_or(Error::Proof)?;
    let body = codec::encode_fields(fields, &fact["data"], 0).map_err(|_| Error::Proof)?;
    let decoded = codec.decode(command, &body).map_err(|_| Error::Proof)?;
    if decoded.data != fact["data"] || !decoded.tail.is_empty() || fact["bodySha256"] != hash(&body) {
        return Err(Error::Proof);
    }
    Ok(Packet { command, sequence, body: body.into(), data: Some(decoded.data), tail: vec![].into() })
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Handoff {
    attempt_owner: uuid::Uuid,
    before_sha256: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Ack {
    wire_cursor: u64,
    packet: Value,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Known {
    after: Value,
    battle: Option<Value>,
    native_clock: Value,
}
impl Known {
    fn outcome(&self, before: &Before, ack: &Ack) -> Result<StonedunObservedOutcome, Error> {
        self.outcome_with_before(&before.validated()?, ack)
    }

    fn outcome_with_before(&self, validated: &ValidatedBefore<'_>, ack: &Ack) -> Result<StonedunObservedOutcome, Error> {
        #[cfg(test)]
        KNOWN_VALIDATIONS.with(|count| count.set(count.get() + 1));
        let before = validated.before;
        let codec = Codec::bundled().map_err(|_| Error::Proof)?;
        let proposal = &validated.proposal;
        let rules = StonedunRules::bundled().map_err(|_| Error::Proof)?;
        let after = StonedunState::from_packet(
            codec, &packet(codec, &self.after)?, &rules, None,
        ).map_err(|_| Error::Proof)?;
        let clock = packet(codec, &self.native_clock)?;
        if clock.command != 1199
            || clock.sequence <= after.sequence()
            || crate::spending::server_day(i64::from(number(
                clock.data.as_ref().unwrap(), "time",
            )?)).map_err(|_| Error::Proof)? != before.day
        { return Err(Error::Proof); }
        let ack_packet = StonedunAck::from_packet(codec, &packet(codec, &ack.packet)?)
            .map_err(|_| Error::Proof)?;
        let battle = self.battle.as_ref().map(|fact| {
            StonedunBattle::from_packet(codec, &packet(codec, fact)?).map_err(|_| Error::Proof)
        }).transpose()?;
        proposal.observe_post(ack.wire_cursor, &ack_packet, battle.as_ref(), &after)
            .map(|value| value.outcome()).map_err(|_| Error::Proof)
    }
}

/// Retains actual absolute native updates. Endpoints alone cannot populate this proof.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Resources {
    events: Vec<Value>,
    after_wallet: Value,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Gross {
    gold_debit: u32,
    gold_income: u32,
}
impl Resources {
    fn gross(&self, before: &Before, ack: &Ack) -> Result<Gross, Error> {
        self.gross_with_before(&before.validated()?, ack)
    }

    fn gross_with_before(&self, validated: &ValidatedBefore<'_>, ack: &Ack) -> Result<Gross, Error> {
        #[cfg(test)]
        RESOURCE_VALIDATIONS.with(|count| count.set(count.get() + 1));
        let before = validated.before;
        let codec = Codec::bundled().map_err(|_| Error::Proof)?;
        let baseline = packet(codec, &before.wallet)?;
        let after = packet(codec, &self.after_wallet)?;
        if after.command != 10302
            || baseline.sequence > ack.wire_cursor
            || after.sequence <= number_sequence(&ack.packet)?
            || self.events.len() > 4096
        {
            return Err(Error::Proof);
        }
        let labels: std::collections::BTreeMap<String, String> =
            serde_json::from_str(include_str!("../../../data/asset-labels.json"))
                .map_err(|_| Error::Proof)?;
        let mut values = [
            number(baseline.data.as_ref().unwrap(), "gold")?,
            number(baseline.data.as_ref().unwrap(), "red_gold")?,
            number(baseline.data.as_ref().unwrap(), "coin")?,
        ];
        let mut cursor = baseline.sequence;
        let mut gross = Gross { gold_debit: 0, gold_income: 0 };
        for fact in &self.events {
            let event = packet(codec, fact)?;
            if event.sequence <= cursor || event.sequence > after.sequence {
                return Err(Error::Proof);
            }
            cursor = event.sequence;
            let data = event.data.as_ref().unwrap();
            match event.command {
                10302 => {
                    // A full response corroborates history; it cannot invent the debit/income.
                    let full = [number(data, "gold")?, number(data, "red_gold")?, number(data, "coin")?];
                    if event.sequence>ack.wire_cursor && event.sequence<after.sequence &&
                        full[1]==values[1] && full[2]>=values[2] && full[0]<=values[0] {
                        // A server push before the explicit endpoint is a
                        // separate observation. Never infer a debit from the endpoint.
                        gross.gold_debit=gross.gold_debit.checked_add(values[0]-full[0]).ok_or(Error::Proof)?;
                        values=full;
                    } else if full != values {
                        return Err(Error::Proof);
                    }
                }
                10305 => {
                    let mut seen = BTreeSet::new();
                    for row in data["assets"].as_array().ok_or(Error::Proof)? {
                        let label = number(row, "label")?;
                        if !seen.insert(label) {
                            return Err(Error::Proof);
                        }
                        let next = number(row, "val")?;
                        let index = match labels.get(&label.to_string()).map(String::as_str) {
                            Some("gold") => 0,
                            Some("red_gold") => 1,
                            Some("coin") => 2,
                            _ => continue,
                        };
                        if next != values[index] && event.sequence <= ack.wire_cursor {
                            return Err(Error::Proof);
                        }
                        if index == 0 {
                            if next < values[index] {
                                gross.gold_debit = gross.gold_debit.checked_add(values[index] - next)
                                    .ok_or(Error::Proof)?;
                            } else {
                                gross.gold_income = gross.gold_income.checked_add(next - values[index])
                                    .ok_or(Error::Proof)?;
                            }
                        } else if index == 1 && next != values[index]
                            || index == 2 && next < values[index]
                        {
                            return Err(Error::Proof);
                        }
                        values[index] = next;
                    }
                }
                _ => return Err(Error::Proof),
            }
        }
        let endpoint = [
            number(after.data.as_ref().unwrap(), "gold")?,
            number(after.data.as_ref().unwrap(), "red_gold")?,
            number(after.data.as_ref().unwrap(), "coin")?,
        ];
        if endpoint != values || gross.gold_debit != validated.proposal.required_gold() {
            return Err(Error::Proof);
        }
        Ok(gross)
    }
}
fn number_sequence(fact: &Value) -> Result<u64, Error> {
    fact["sequence"].as_u64().filter(|value| *value > 0).ok_or(Error::Proof)
}

/// An append-only seal over the original resource proof, not a second charge.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct FinalResources {
    cost_sha256: String,
    known_sha256: String,
    packets: Vec<Value>,
    post_state_request_cursor: u64,
    wallet_request_cursor: u64,
    clock_request_cursor: u64,
    wallet_clock: Value,
    after_wallet: Value,
    native_clock: Value,
}
impl FinalResources {
    fn validate(&self, before: &Before, ack: &Ack, known: &Known, cost: &Resources) -> Result<Gross, Error> {
        let validated = before.validated()?;
        known.outcome_with_before(&validated, ack)?;
        let early_gross = cost.gross_with_before(&validated, ack)?;
        self.validate_resources(&validated, ack, known, cost, early_gross)
    }

    // The caller has just checked this same immutable Known and early cost.
    // This only reuses pure derivations, never a previous storage/live check.
    fn validate_resources(
        &self, validated: &ValidatedBefore<'_>, ack: &Ack, known: &Known, cost: &Resources, early_gross: Gross,
    ) -> Result<Gross, Error> {
        let before = validated.before;
        let codec = Codec::bundled().map_err(|_| Error::Proof)?;
        if self.cost_sha256 != hash(raw(cost)?.as_bytes())
            || self.known_sha256 != hash(raw(known)?.as_bytes())
        { return Err(Error::Proof); }
        let baseline = packet(codec, &before.wallet)?;
        let early_wallet = packet(codec, &cost.after_wallet)?;
        let after = packet(codec, &known.after)?;
        let known_clock = packet(codec, &known.native_clock)?;
        let wallet_clock = packet(codec, &self.wallet_clock)?;
        let wallet = packet(codec, &self.after_wallet)?;
        let clock = packet(codec, &self.native_clock)?;
        let result_cursor = if let Some(battle) = &known.battle {
            number_sequence(battle)?
        } else {
            number_sequence(&ack.packet)?
        };
        let native_seconds = i64::from(number(clock.data.as_ref().ok_or(Error::Proof)?, "time")?);
        let known_seconds = i64::from(number(known_clock.data.as_ref().ok_or(Error::Proof)?, "time")?);
        let wallet_seconds = i64::from(number(wallet_clock.data.as_ref().ok_or(Error::Proof)?, "time")?);
        if wallet.command != 10302 || clock.command != 1199 || wallet_clock.command != 1199
            || self.post_state_request_cursor < result_cursor
            || self.post_state_request_cursor >= after.sequence
            || wallet_clock.sequence < known_clock.sequence
            || self.wallet_request_cursor < wallet_clock.sequence
            || self.wallet_request_cursor >= wallet.sequence
            || self.clock_request_cursor < wallet.sequence
            || self.clock_request_cursor >= clock.sequence
            || wallet.sequence < early_wallet.sequence
            || native_seconds < before.native_timestamp
            || wallet_seconds < known_seconds
            || native_seconds < wallet_seconds
            || native_seconds - wallet_seconds > 9
            || crate::spending::server_day(native_seconds).map_err(|_| Error::Proof)? != before.day
            || self.packets.is_empty() || self.packets.len() > FINAL_PACKETS
            || clock.sequence.checked_sub(baseline.sequence) != Some(self.packets.len() as u64)
        { return Err(Error::Proof); }

        // Every original receive is retained. A missing resource push is a gap,
        // even when the later full wallet has returned to the same net balance.
        let mut cursor = baseline.sequence;
        let mut early_events = Vec::new();
        let mut final_events = Vec::new();
        for fact in &self.packets {
            let received = packet(codec, fact)?;
            cursor = cursor.checked_add(1).ok_or(Error::Proof)?;
            if received.sequence != cursor { return Err(Error::Proof); }
            if [10302,10305].contains(&received.command) {
                if received.sequence < early_wallet.sequence {
                    early_events.push(fact.clone());
                }
                if received.sequence < wallet.sequence {
                    final_events.push(fact.clone());
                } else if received.sequence > wallet.sequence {
                    // No unaccounted currency packet may trail the final wallet.
                    return Err(Error::Proof);
                }
            }
        }
        if cursor != clock.sequence { return Err(Error::Proof); }
        let retained = |fact: &Value| -> Result<(), Error> {
            let sequence = number_sequence(fact)?;
            let index = sequence.checked_sub(baseline.sequence)
                .and_then(|value| value.checked_sub(1))
                .and_then(|value| usize::try_from(value).ok()).ok_or(Error::Proof)?;
            if self.packets.get(index) != Some(fact) { return Err(Error::Proof); }
            Ok(())
        };
        for fact in [
            &ack.packet, &known.after, &known.native_clock, &cost.after_wallet,
            &self.wallet_clock, &self.after_wallet, &self.native_clock,
        ] { retained(fact)?; }
        for fact in [
            &before.native_clock, &before.proposal["before"]["native13030"],
            &before.proposal["stats"]["role10301"], &before.proposal["stats"]["power"],
            &before.proposal["combat20030"],
        ] {
            if !fact.is_null() && number_sequence(fact)? > baseline.sequence {
                retained(fact)?;
            }
        }
        if let Some(battle) = &known.battle { retained(battle)?; }
        // The old proof may already have included its own endpoint once.
        if cost.events.last() == Some(&cost.after_wallet) {
            early_events.push(cost.after_wallet.clone());
        }
        if cost.events != early_events { return Err(Error::Proof); }
        let final_gross = Resources {
            events:final_events, after_wallet:self.after_wallet.clone(),
        }.gross_with_before(validated, ack)?;
        if final_gross.gold_debit != early_gross.gold_debit
            || final_gross.gold_income < early_gross.gold_income
        { return Err(Error::Proof); }
        Ok(final_gross)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", deny_unknown_fields)]
enum Terminal {
    RecheckedSweep { before_sha256:String,role:Value,state:Value,wallet:Value,clock:Value,
        #[serde(default,skip_serializing_if="Option::is_none")] second:Option<Value> },
    Complete {
        before_sha256: String,
        outcome: StonedunTerminalKind,
        final_resources: FinalResources,
    },
    ActorBeforeWire { before_sha256: String, attempt_owner: uuid::Uuid },
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) enum StonedunTerminalKind {
    Sweep,
    Win,
    Loss0,
    Loss2,
}
impl StonedunTerminalKind {
    fn observed(value: StonedunObservedOutcome) -> Self {
        match value {
            StonedunObservedOutcome::Sweep => Self::Sweep,
            StonedunObservedOutcome::ChallengeWin => Self::Win,
            StonedunObservedOutcome::ChallengeLoss { result: 0 } => Self::Loss0,
            StonedunObservedOutcome::ChallengeLoss { result: 2 } => Self::Loss2,
            _ => unreachable!("the domain parser accepts only original result0/1/2"),
        }
    }
    pub(crate) fn must_stop_run(self) -> bool {
        matches!(self, Self::Loss0 | Self::Loss2)
    }
}

// These capabilities have no production constructor. Never add a constructor
// taking a Value, sequence, caller closure, Outcome::NotSent or boolean.
struct Owner {
    session: SessionNonce,
    attempt: uuid::Uuid,
    run: uuid::Uuid,
    before_sha256: String,
    native: Option<crate::transport::stonedun_native_read::action::ActionOwner>,
    #[cfg(test)]
    fixture: std::sync::Mutex<bool>,
}
impl Owner {
    #[cfg(test)]
    fn current(&self) -> Result<(), Error> {
        if let Some(native) = &self.native {
            return native.check_current().map_err(|_| Error::Changed);
        }
        #[cfg(test)]
        { return if *self.fixture.lock().map_err(|_| Error::Changed)? { Ok(()) } else { Err(Error::Changed) }; }
        #[cfg(not(test))]
        { Err(Error::Proof) }
    }
    fn original(&self) -> Result<(), Error> {
        if let Some(native) = &self.native {
            return native.check_original().map_err(|_| Error::Proof);
        }
        #[cfg(test)]
        { Ok(()) }
        #[cfg(not(test))]
        { Err(Error::Proof) }
    }
}

pub(crate) struct OriginalAttempt {
    before: Before,
    owner: Arc<Owner>,
}
impl OriginalAttempt {
    #[cfg(test)]
    fn current(&self) -> Result<(), Error> {
        self.owner.current()?;
        self.original()
    }
    fn original(&self) -> Result<(), Error> {
        self.owner.original()?;
        self.before.validate()?;
        if self.owner.attempt != self.before.attempt_owner
            || self.owner.run != self.before.run_owner
            || self.owner.before_sha256 != self.before.digest()?
        {
            return Err(Error::Changed);
        }
        Ok(())
    }
}

pub(crate) struct ActorAck {
    owner: Arc<Owner>,
    ack: Ack,
}
pub(crate) struct ActorKnown {
    owner: Arc<Owner>,
    known: Known,
}
pub(crate) struct ActorResources {
    owner: Arc<Owner>,
    resources: Resources,
}
pub(crate) struct ActorPublication {
    #[cfg(test)]
    owner: Arc<Owner>,
    #[cfg(test)]
    final_resources: FinalResources,
    wallet_sampled_at: Instant,
    sampled_at: Instant,
}
impl ActorPublication {
    fn fresh(&self) -> Result<(), Error> {
        let now = Instant::now();
        if self.sampled_at < self.wallet_sampled_at
            || now.checked_duration_since(self.sampled_at)
                .is_none_or(|elapsed| elapsed >= FINAL_FRESH)
            || now.checked_duration_since(self.wallet_sampled_at)
                .is_none_or(|elapsed| elapsed >= FINAL_FRESH)
        { return Err(Error::Proof); }
        Ok(())
    }
}
#[cfg(test)]
pub(crate) struct ActorUnsent {
    owner: Arc<Owner>,
}
pub(crate) struct StonedunHandoff {
    command: u16,
    body: Vec<u8>,
}
impl StonedunHandoff {
    pub(crate) fn command(&self) -> u16 { self.command }
    pub(crate) fn body(&self) -> &[u8] { &self.body }
}

pub(super) fn schema(db: &Connection) -> Result<(), Error> {
    let kind: Option<String> = db.query_row(
        "SELECT type FROM sqlite_master WHERE name=?", [TABLE], |row| row.get(0),
    ).optional().map_err(|_| Error::Storage)?;
    let Some(kind) = kind else { return Ok(()); };
    if kind != "table" {
        return Err(Error::Storage);
    }
    let mut statement = db.prepare("PRAGMA table_info(stonedun_attempts_v1)").map_err(|_| Error::Storage)?;
    let columns = statement.query_map([], |row| Ok((
        row.get::<_, String>(1)?, row.get::<_, String>(2)?,
        row.get::<_, bool>(3)?, row.get::<_, u32>(5)?,
    ))).map_err(|_| Error::Storage)?.collect::<Result<Vec<_>, _>>().map_err(|_| Error::Storage)?;
    if columns.len() != COLUMNS.len() || columns.iter().enumerate().any(|(index, row)| {
        let integer = ["day", "kind", "attempt_index", "version", "created", "updated"].contains(&row.0.as_str());
        let nullable = ["id", "handoff_json", "ack_json", "known_json", "cost_json", "terminal_json", "debit_id"].contains(&row.0.as_str());
        row.0 != COLUMNS[index] || row.1 != if integer { "INTEGER" } else { "TEXT" }
            || row.2 == nullable || row.3 != u32::from(index == 0)
    }) {
        return Err(Error::Storage);
    }
    Ok(())
}
fn create(db: &Connection) -> Result<(), Error> {
    schema(db)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS entries (
        id TEXT PRIMARY KEY,identity TEXT NOT NULL,day INTEGER NOT NULL,category TEXT NOT NULL,
        reserved INTEGER NOT NULL,spent INTEGER,income INTEGER NOT NULL DEFAULT 0,
        state TEXT NOT NULL,created INTEGER NOT NULL,updated INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS stonedun_attempts_v1 (
        id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,day INTEGER NOT NULL,
        kind INTEGER NOT NULL,attempt_index INTEGER NOT NULL,run_owner TEXT NOT NULL,
        before_json TEXT NOT NULL,state TEXT NOT NULL,handoff_json TEXT,ack_json TEXT,known_json TEXT,
        cost_json TEXT,terminal_json TEXT,debit_id TEXT,version INTEGER NOT NULL,
        created INTEGER NOT NULL,updated INTEGER NOT NULL);"
    ).map_err(|_| Error::Storage)?;
    schema(db)
}

struct Row {
    id: String,
    identity: String,
    role_key: String,
    before: Before,
    before_json: String,
    state: String,
    handoff: Option<Handoff>,
    ack: Option<Ack>,
    known: Option<Known>,
    cost: Option<Resources>,
    terminal: Option<Terminal>,
    debit_id: Option<String>,
    version: u32,
}
impl Row {
    fn pending(&self) -> bool { self.terminal.is_none() }
    fn validate_with_before(&self, db: &Connection, validated: &ValidatedBefore<'_>) -> Result<(), Error> {
        if !std::ptr::eq(validated.before, &self.before) { return Err(Error::Storage); }
        if self.id != self.before.attempt_owner.simple().to_string()
            || self.identity != self.before.origin.identity()?
            || self.role_key != self.before.origin.role_key()?
            || self.debit_id != validated.debit_id()?
        {
            return Err(Error::Storage);
        }
        if let Some(handoff) = &self.handoff {
            if handoff.attempt_owner != self.before.attempt_owner
                || handoff.before_sha256 != validated.fingerprint
            { return Err(Error::Storage); }
        }
        if let Some(ack) = &self.ack {
            if self.handoff.is_none() { return Err(Error::Storage); }
            let codec = Codec::bundled().map_err(|_| Error::Storage)?;
            let original = packet(codec, &ack.packet)?;
            let parsed = StonedunAck::from_packet(codec, &original)
                .map_err(|_| Error::Storage)?;
            let proposal = &validated.proposal;
            if ack.wire_cursor < self.before.cursor()?
                || ack.wire_cursor >= parsed.sequence()
                || original.command != proposal.command().id()
            { return Err(Error::Storage); }
        }
        let known = self.known.as_ref().map(|known| {
            known.outcome_with_before(validated, self.ack.as_ref().ok_or(Error::Storage)?)
                .map(StonedunTerminalKind::observed)
        }).transpose()?;
        let gross = self.cost.as_ref().map(|cost| {
            cost.gross_with_before(validated, self.ack.as_ref().ok_or(Error::Storage)?)
        }).transpose()?;
        let expected_state = match (&self.terminal, known, gross) {
            (Some(Terminal::RecheckedSweep{before_sha256,role,state,wallet,clock,second}),outcome,amounts)
                if *before_sha256==validated.fingerprint && self.version==2+u32::from(self.ack.is_some())+u32::from(outcome.is_some())+u32::from(amounts.is_some())
                    && (validated.proposal.required_gold()==0 || amounts.is_some_and(|g|g.gold_debit==100))=>{
                let codec=Codec::bundled().map_err(|_|Error::Proof)?;
                let (r,s,w,t)=(packet(codec,role)?,packet(codec,state)?,packet(codec,wallet)?,packet(codec,clock)?);
                let at=i64::from(number(&clock["data"],"time")?);
                if let Some(ack)=&self.ack {
                    let reply=&ack.packet["data"];
                    if second.is_some() || ack.packet["command"]!=13032 || reply["code"]!=1 || reply["id"]!=validated.proposal.stage().id() {return Err(Error::Proof);}
                } else {
                    let again=packet(codec,second.as_ref().ok_or(Error::Proof)?)?;
                    if self.handoff.is_none() || self.debit_id.is_some() || validated.proposal.required_gold()!=0
                        || validated.proposal.command().id()!=13032 || again.command!=13030
                        || s.sequence>=again.sequence || again.sequence>=w.sequence || s.data!=again.data
                        || at<self.before.native_timestamp+60 {return Err(Error::Proof);}
                }
                let checked=self.cost.as_ref().map_or(&self.before.wallet,|c|&c.after_wallet);
                let rules=StonedunRules::bundled().map_err(|_|Error::Proof)?;
                let a=StonedunState::from_packet(codec,&s,&rules,None).map_err(|_|Error::Proof)?;
                let mut expected=validated.proposal.before().canonical_values();
                let target=expected["list"].as_array_mut().ok_or(Error::Proof)?.iter_mut()
                    .find(|r|r["type"]==validated.proposal.stage().kind()).ok_or(Error::Proof)?;
                let index=validated.proposal.attempt_index();
                if number(target,"day_num")?.checked_add(1)!=Some(u32::from(index)){return Err(Error::Proof);}
                target["day_num"]=json!(index);
                let since=if let Some(known)=&self.known {
                    if outcome!=Some(StonedunTerminalKind::Sweep) {return Err(Error::Proof);}
                    i64::from(number(&known.native_clock["data"],"time")?)
                } else {self.before.native_timestamp};
                if [r.command,s.command,w.command,t.command]!=[10301,13030,10302,1199] ||
                    !(r.sequence<s.sequence && s.sequence<w.sequence && w.sequence<t.sequence) ||
                    role["data"]["rid"]!=self.before.origin.rid || role["data"]["srv_id"]!=self.before.origin.server ||
                    role["data"]["name"]!=self.before.origin.name || a.canonical_values()!=expected
                    || crate::spending::server_day(at).ok()!=Some(self.before.day)
                    || at<since
                    || wallet["data"]["red_gold"]!=checked["data"]["red_gold"]
                    // Later activity chests can credit gold between a free sweep and recovery.
                    // Require the exact quota delta above and never infer a paid debit from net gold.
                    || if validated.proposal.required_gold()==0 && self.debit_id.is_none() {
                        number(&wallet["data"],"gold")?<number(&checked["data"],"gold")?
                    } else {wallet["data"]["gold"]!=checked["data"]["gold"]}
                    || number(&wallet["data"],"coin")?<number(&checked["data"],"coin")? {return Err(Error::Proof);}
                "checked_sweep"
            },
            (Some(Terminal::Complete { before_sha256, outcome, final_resources }), Some(known), Some(gross))
                if before_sha256 == &validated.fingerprint && *outcome == known => {
                    final_resources.validate_resources(
                        validated, self.ack.as_ref().ok_or(Error::Storage)?,
                        self.known.as_ref().ok_or(Error::Storage)?,
                        self.cost.as_ref().ok_or(Error::Storage)?, gross,
                    ).map_err(|_| Error::Storage)?;
                    "complete"
                },
            (Some(Terminal::ActorBeforeWire { before_sha256, attempt_owner }), None, None)
                if self.handoff.is_some() && self.ack.is_none()
                    && before_sha256 == &validated.fingerprint
                    && *attempt_owner == self.before.attempt_owner => "not_sent",
            (None, Some(_), _) => "known",
            (None, None, _) if self.ack.is_some() => "acknowledged",
            (None, None, None) if self.handoff.is_some() => "handed",
            (None, None, None) => "reserved",
            _ => return Err(Error::Storage),
        };
        if self.state != expected_state { return Err(Error::Storage); }
        let amount = validated.proposal.required_gold();
        if amount == 0 {
            if self.debit_id.is_some() { return Err(Error::Storage); }
        } else {
            let debit = self.debit_id.as_ref().ok_or(Error::Storage)?;
            let (identity, day, category, reserved, spent, income, state):
                (String, i64, String, i64, Option<i64>, i64, String) = db.query_row(
                "SELECT identity,day,category,reserved,spent,income,state FROM entries WHERE id=?",
                [debit], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,
                    row.get(4)?,row.get(5)?,row.get(6)?)),
            ).map_err(|_| Error::Storage)?;
            let expected = match (&self.terminal, gross) {
                (Some(Terminal::ActorBeforeWire { .. }), None) => ("cancelled", None, 0),
                (_, Some(gross)) => ("confirmed", Some(i64::from(gross.gold_debit)), i64::from(gross.gold_income)),
                (_, None) => ("pending", None, 0),
            };
            if identity != self.identity || day != self.before.day || category != "stargod"
                || reserved != i64::from(amount) || (state.as_str(), spent, income) != expected
            { return Err(Error::Storage); }
        }
        Ok(())
    }
}

tokio::task_local! {
    static FREE_SWEEPS: std::cell::RefCell<std::collections::BTreeMap<String,Vec<u8>>>;
}
pub(crate) async fn with_sweep_reads<F:std::future::Future>(work:F)->F::Output {
    FREE_SWEEPS.scope(Default::default(),work).await
}

// Length-delimited SQLite values, including storage classes, keys and version.
// Only previously validated free terminals can be omitted from a pending-only result.
fn sweep_bytes(row:&rusqlite::Row<'_>)->Result<Vec<u8>,Error> {
    use rusqlite::types::ValueRef;
    let mut key=Vec::new();
    for i in 0..COLUMNS.len() {
        match row.get_ref(i).map_err(|_|Error::Storage)? {
            ValueRef::Null=>key.push(0),
            ValueRef::Integer(n)=>{key.push(1);key.extend(n.to_le_bytes());}
            ValueRef::Text(bytes) if bytes.len()<=LIMIT=>{
                key.push(2);key.extend((bytes.len() as u64).to_le_bytes());key.extend_from_slice(bytes);
            }
            _=>return Err(Error::Storage)
        }
    }
    Ok(key)
}
fn rows(db: &Connection) -> Result<Vec<Row>, Error> { scan_rows(db,false) }
fn scan_rows(db: &Connection, pending_only:bool) -> Result<Vec<Row>, Error> {
    #[cfg(test)]
    let mut scan_timer = RowScanTimer { started: std::time::Instant::now(), rows: 0 };
    schema(db)?;
    if !Journal::exists(db, TABLE)? { return Ok(vec![]); }
    let mut statement = db.prepare(
        "SELECT id,identity,role_key,day,kind,attempt_index,run_owner,before_json,state,
        handoff_json,ack_json,known_json,cost_json,terminal_json,debit_id,version,created,updated
        FROM stonedun_attempts_v1 ORDER BY rowid",
    ).map_err(|_| Error::Storage)?;
    let mut query = statement.query([]).map_err(|_| Error::Storage)?;
    let mut output = Vec::new();
    let mut unresolved_roles = BTreeSet::new();
    let mut consumed = BTreeSet::new();
    let mut debits = BTreeSet::new();
    let cache=pending_only && FREE_SWEEPS.try_with(|_|()).is_ok()
        && !crate::migration_lineage::active()
        && db.path().and_then(|s|std::path::Path::new(s).parent())
            .is_some_and(|p|p.file_name().is_some_and(|v|v!="legacy"));
    let mut scanned=0;
    while let Some(value) = query.next().map_err(|_| Error::Storage)? {
        #[cfg(test)]
        { scan_timer.rows += 1; }
        scanned+=1;
        if scanned > MAX_ROWS { return Err(Error::Storage); }
        let candidate=if cache && value.get_ref(14).map_err(|_|Error::Storage)?==rusqlite::types::ValueRef::Null
            && matches!(value.get::<_,String>(8).map_err(|_|Error::Storage)?.as_str(),"complete"|"checked_sweep") {
            let id:String=value.get(0).map_err(|_|Error::Storage)?;
            let bytes=sweep_bytes(value)?;
            if FREE_SWEEPS.with(|held|held.borrow().get(&id)==Some(&bytes)) {
                let slot:(String,i64,u8,u8)=(value.get(2).map_err(|_|Error::Storage)?,value.get(3).map_err(|_|Error::Storage)?,
                    value.get(4).map_err(|_|Error::Storage)?,value.get(5).map_err(|_|Error::Storage)?);
                if !consumed.insert(slot) {return Err(Error::Storage);}
                continue;
            }
            Some((id,bytes))
        }else{None};
        let before_json: String = value.get(7).map_err(|_| Error::Storage)?;
        let before: Before = parse(&before_json)?;
        let created: i64 = value.get(16).map_err(|_| Error::Storage)?;
        let updated: i64 = value.get(17).map_err(|_| Error::Storage)?;
        if value.get::<_, i64>(3).map_err(|_| Error::Storage)? != before.day {
            return Err(Error::Storage);
        }
        let optional = |index| -> Result<Option<String>, Error> {
            value.get(index).map_err(|_| Error::Storage)
        };
        let row = Row {
            id: value.get(0).map_err(|_| Error::Storage)?,
            identity: value.get(1).map_err(|_| Error::Storage)?,
            role_key: value.get(2).map_err(|_| Error::Storage)?,
            before, before_json, state: value.get(8).map_err(|_| Error::Storage)?,
            handoff: optional(9)?.map(|value| parse(&value)).transpose()?,
            ack: optional(10)?.map(|value| parse(&value)).transpose()?,
            known: optional(11)?.map(|value| parse(&value)).transpose()?,
            cost: optional(12)?.map(|value| parse(&value)).transpose()?,
            terminal: optional(13)?.map(|value| parse(&value)).transpose()?,
            debit_id: optional(14)?,
            version: value.get(15).map_err(|_| Error::Storage)?,
        };
        let validated = crate::migration_lineage::with_record(db,&row.before_json,||row.before.validated(),|_|Error::Storage)?;
        if value.get::<_, u8>(4).map_err(|_| Error::Storage)? != validated.proposal.stage().kind()
            || value.get::<_, u8>(5).map_err(|_| Error::Storage)? != validated.proposal.attempt_index()
            || value.get::<_, String>(6).map_err(|_| Error::Storage)? != row.before.run_owner.to_string()
            || created <= 0 || updated < created
        { return Err(Error::Storage); }
        crate::migration_lineage::with_record(db,&row.before_json,||{
            // Free rows have no database-dependent debit. Preserve the live
            // SQL keys, uniqueness checks and all paid validations on each scan.
            if pending_only && validated.proposal.required_gold()==0 && row.debit_id.is_none() && !row.pending() {
                let key=serde_json::to_string(&(&row.id,&row.identity,&row.role_key,&row.before,
                    &row.state,&row.handoff,&row.ack,&row.known,&row.cost,&row.terminal,row.version))
                    .map_err(|_|Error::Storage)?;
                super::pure_proof_cache::validate(super::pure_proof_cache::Family::FreeDungeon,
                    &key,||row.validate_with_before(db,&validated))
            } else {
                row.validate_with_before(db,&validated)
            }
        },|_|Error::Storage)?;
        if row.pending() && !unresolved_roles.insert(row.role_key.clone()) {
            return Err(Error::Storage);
        }
        if !matches!(row.terminal, Some(Terminal::ActorBeforeWire { .. }))
            && !consumed.insert((row.role_key.clone(), row.before.day,
                validated.proposal.stage().kind(), validated.proposal.attempt_index()))
        { return Err(Error::Storage); }
        if let Some(debit) = &row.debit_id {
            if !debits.insert(debit.clone()) { return Err(Error::Storage); }
        }
        if let Some((id,bytes))=candidate {
            FREE_SWEEPS.with(|held|{
                let mut entries=held.borrow_mut();
                if entries.len()<1024 && entries.values().map(Vec::len).sum::<usize>()+bytes.len()<=24*1024*1024 {
                    entries.insert(id,bytes);
                }
            });
        }
        if !pending_only || row.pending() {output.push(row);}
    }
    Ok(output)
}

pub(super) fn validate_storage(db: &Connection, identity: &str) -> Result<bool, Error> {
    Ok(scan_rows(db,true)?.iter().any(|row| row.identity == identity && row.pending()))
}

fn pending_for_journal(row: &Row, journal: &Journal) -> Result<bool, Error> {
    if let Some(owner) = &journal.role_owner {
        if owner.identity() != journal.identity { return Err(Error::Changed); }
        return Ok(row.pending() && owner.includes(&row.identity,&row.role_key));
    }
    #[cfg(test)]
    { Ok(row.pending() && row.identity == journal.identity) }
    #[cfg(not(test))]
    { Err(Error::Proof) }
}

pub(crate) fn check_journal_reservation(db: &Connection, journal: &Journal) -> Result<(), Error> {
    super::recruit::check_pending_in(db, journal)?;
    // Validate EVERY row before filtering; another role never hides corruption.
    let stored = scan_rows(db,true)?;
    if journal.role_owner.is_none() {
        #[cfg(not(test))]
        { return Err(Error::Proof); }
    }
    for row in &stored {
        if pending_for_journal(row,journal)? { return Err(Error::Pending); }
    }
    Ok(())
}

pub(crate) fn check_role_reservation(
    db: &Connection, owner: &super::role_owner::RoleOwner,
) -> Result<(), Error> {
    super::recruit::check_role_reservation(db, owner)?;
    check_native_role_reservation(db,owner)
}
pub(crate) fn check_native_role_reservation(
    db:&Connection,owner:&super::role_owner::RoleOwner,
)->Result<(),Error> {
    if scan_rows(db,true)?.iter().any(|row| row.pending() && owner.includes(&row.identity,&row.role_key)) {
        return Err(Error::Pending);
    }
    Ok(())
}

pub(crate) fn check_gate_reservation(db: &Connection, gate: &crate::spending::Gate) -> Result<(), Error> {
    let owner = gate.stonedun_role_owner().map_err(|_|Error::Changed)?;
    check_role_reservation(db,owner)
}

fn foreign_in(db: &Connection, identity: &str) -> Result<(), Error> {
    if !crate::spending::is_full_approval_active() {
    super::battlepass::check_foreign_reservation(db, identity)?;
    if Journal::records_in(db, identity)?.iter().any(|row| row.state.pending())
        || super::tower::validate_storage(db, identity)?
        || super::quickbattle::validate_storage(db, identity)?
        || super::equipment_daily_selected::validate_storage(db, identity)?
    {
        return Err(Error::Pending);
    }
    }
    if Journal::exists(db, "entries")? {
        let mut statement = db.prepare(
            "SELECT day,category,reserved,spent,income,state,created,updated
            FROM entries WHERE identity=? ORDER BY rowid",
        ).map_err(|_| Error::Storage)?;
        let mut query = statement.query([identity]).map_err(|_| Error::Storage)?;
        let mut count = 0;
        while let Some(row) = query.next().map_err(|_| Error::Storage)? {
            count += 1;
            if count > MAX_ROWS { return Err(Error::Storage); }
            let day: i64 = row.get(0).map_err(|_| Error::Storage)?;
            let category: String = row.get(1).map_err(|_| Error::Storage)?;
            let reserved: i64 = row.get(2).map_err(|_| Error::Storage)?;
            let spent: Option<i64> = row.get(3).map_err(|_| Error::Storage)?;
            let income: i64 = row.get(4).map_err(|_| Error::Storage)?;
            let state: String = row.get(5).map_err(|_| Error::Storage)?;
            let created: i64 = row.get(6).map_err(|_| Error::Storage)?;
            let updated: i64 = row.get(7).map_err(|_| Error::Storage)?;
            if day <= 0 || reserved < 0 || spent.is_some_and(|value| value < 0) || income < 0
                || !crate::spending::CATEGORIES.contains(&category.as_str())
                || !["pending","confirmed","accounted","cancelled"].contains(&state.as_str())
                || ["confirmed","accounted"].contains(&state.as_str()) && spent.is_none()
                || state == "pending" && spent.is_some()
                || created <= 0 || updated < created
            { return Err(Error::Storage); }
            if !crate::spending::is_full_approval_active() && (state == "pending" || state == "accounted") {
                return Err(Error::Pending);
            }
        }
    }
    Ok(())
}

pub(crate) struct ReservationQuote<'a> {
    before: &'a Before,
}
impl ReservationQuote<'_> {
    pub(crate) fn identity(&self) -> Result<String, Error> { self.before.origin.identity() }
    pub(crate) fn rid(&self) -> u32 { self.before.origin.rid }
    pub(crate) fn server(&self) -> &str { &self.before.origin.server }
    pub(crate) fn amount(&self) -> Result<u32, Error> { self.before.amount() }
    pub(crate) fn day(&self) -> i64 { self.before.day }
    pub(crate) fn timestamp(&self) -> i64 { self.before.native_timestamp }
    pub(crate) fn policy_hash(&self) -> &str { &self.before.origin.policy_sha256 }
    pub(crate) fn balance(&self) -> Result<u32, Error> { number(&self.before.wallet["data"], "gold") }
    pub(crate) fn validate(&self) -> Result<(), Error> {
        self.before.validate()?;
        if self.before.amount()? == 0 { return Err(Error::Invalid); }
        Ok(())
    }
}

impl Journal {
    pub(crate) fn stonedun_pending(&self) -> Result<Vec<Value>, Error> {
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_| Error::Storage)? { return Ok(vec![]); }
        let db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_| Error::Storage)?;
        Journal::schema(&db)?;
        let mut output = Vec::new();
        for row in scan_rows(&db,true)? {
            if !pending_for_journal(&row,self)? { continue; }
            output.push(json!({
                "id":row.id,"day":row.before.day,"state":row.state,"known":row.known,
                "ack":row.ack,"resources":row.cost,"before":row.before,
                "replayAuthorized":false,"resumableOwnerEstablished":false,
            }));
        }
        Ok(output)
    }
    #[cfg(test)]
    pub(crate) fn reserve_stonedun(&self, original: OriginalAttempt) -> Result<StonedunPermit, Error> {
        if original.owner.native.is_some() { return Err(Error::Proof); }
        original.current()?;
        if self.identity != original.before.origin.identity()?
            || self.path != original.before.journal
        { return Err(Error::Changed); }
        self.check_bound_role(original.before.origin.rid,&original.before.origin.server)?;
        let before_json = raw(&original.before)?;
        let id = original.before.attempt_owner.simple().to_string();
        let role_key = original.before.origin.role_key()?;
        let debit_id = original.before.debit_id()?;
        self.database(|db| {
            original.current()?;
            super::recruit::check_pending_in(db, self)?;
            foreign_in(db, &self.identity)?;
            create(db)?;
            let existing = rows(db)?;
            if existing.iter().any(|row| row.role_key == role_key && row.pending()) {
                return Err(Error::Pending);
            }
            if existing.iter().any(|row| row.role_key == role_key && (
                row.before.day == original.before.day && row.before.kind().ok() == original.before.kind().ok()
                    && row.before.attempt().ok() == original.before.attempt().ok()
                    && !matches!(row.terminal, Some(Terminal::ActorBeforeWire { .. }))
                || row.before.run_owner == original.before.run_owner && row.known.as_ref().is_some_and(|known| {
                    row.ack.as_ref().and_then(|ack| known.outcome(&row.before, ack).ok())
                        .is_some_and(|outcome| StonedunTerminalKind::observed(outcome).must_stop_run())
                })
            )) { return Err(Error::Confirmed); }
            if let Some(debit_id) = &debit_id {
                let policy = serde_json::from_value(original.before.origin.saved_policy.clone())
                    .map_err(|_| Error::Invalid)?;
                let gate = crate::spending::Gate::new(
                    &self.path, &original.before.origin.account, &original.before.origin.channel,
                    original.before.origin.rid, &original.before.origin.server, policy,
                ).map_err(|_| Error::Invalid)?;
                gate.reserve_original_stonedun_in(
                    db, &self.path, debit_id, &ReservationQuote { before: &original.before },
                ).map_err(|error| match error {
                    crate::spending::Error::Pending => Error::Pending,
                    crate::spending::Error::Limit | crate::spending::Error::Reserve => Error::Invalid,
                    _ => Error::Storage,
                })?;
            }
            let now = chrono::Utc::now().timestamp();
            db.execute(
                "INSERT INTO stonedun_attempts_v1 VALUES (?,?,?,?,?,?,?,?,'reserved',
                NULL,NULL,NULL,NULL,NULL,?,0,?,?)",
                params![id,self.identity,role_key,original.before.day,original.before.kind()?,
                    original.before.attempt()?,original.before.run_owner.to_string(),before_json,
                    debit_id,now,now],
            ).map_err(|_| Error::Storage)?;
            scan_rows(db,true)?;
            original.current()?;
            Ok(())
        })?;
        Ok(StonedunPermit { journal:self.clone(),id,original,before_json,version:0 })
    }
}

pub(crate) struct StonedunPermit {
    journal: Journal,
    id: String,
    original: OriginalAttempt,
    before_json: String,
    version: u32,
}
impl StonedunPermit {
    fn owner(&self, owner: &Arc<Owner>) -> Result<(), Error> {
        if !Arc::ptr_eq(owner, &self.original.owner) || owner.session != self.original.owner.session {
            return Err(Error::Proof);
        }
        self.original.original()
    }
    fn row(&self, db: &Connection) -> Result<Row, Error> {
        let row = scan_rows(db,true)?.into_iter().find(|row| row.id == self.id).ok_or(Error::Changed)?;
        if row.identity != self.journal.identity || row.before_json != self.before_json
            || row.version != self.version || !row.pending()
        { return Err(Error::Changed); }
        Ok(row)
    }
    fn update(
        &mut self, change: impl FnOnce(&mut Row, &Transaction<'_>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.update_with_publication(None, change)
    }
    fn update_with_publication(
        &mut self, publication: Option<&ActorPublication>,
        change: impl FnOnce(&mut Row, &Transaction<'_>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.original.original()?;
        if let Some(publication) = publication { publication.fresh()?; }
        self.journal.database(|db| {
            if let Some(publication) = publication { publication.fresh()?; }
            let mut row = self.row(db)?;
            change(&mut row, db)?;
            self.original.original()?;
            if let Some(publication) = publication { publication.fresh()?; }
            let changed = db.execute(
                "UPDATE stonedun_attempts_v1 SET state=?,handoff_json=?,ack_json=?,known_json=?,
                cost_json=?,terminal_json=?,version=version+1,updated=MAX(updated,?)
                WHERE id=? AND identity=? AND before_json=? AND version=? AND terminal_json IS NULL",
                params![row.state,row.handoff.as_ref().map(raw).transpose()?,
                    row.ack.as_ref().map(raw).transpose()?,row.known.as_ref().map(raw).transpose()?,
                    row.cost.as_ref().map(raw).transpose()?,row.terminal.as_ref().map(raw).transpose()?,
                    chrono::Utc::now().timestamp(),self.id,self.journal.identity,self.before_json,self.version],
            ).map_err(|_| Error::Storage)?;
            if changed != 1 { return Err(Error::Changed); }
            scan_rows(db,true)?;
            self.original.original()?;
            if let Some(publication) = publication { publication.fresh()?; }
            Ok(())
        })?;
        self.version = self.version.checked_add(1).ok_or(Error::Changed)?;
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn handoff(&mut self) -> Result<StonedunHandoff, Error> {
        if self.original.owner.native.is_some() { return Err(Error::Proof); }
        self.original.current()?;
        let before_sha256 = self.original.before.digest()?;
        let handoff = Handoff { attempt_owner:self.original.before.attempt_owner, before_sha256 };
        let owner = Arc::clone(&self.original.owner);
        self.update(|row, _| {
            owner.current()?;
            if row.state != "reserved" { return Err(Error::Changed); }
            row.handoff = Some(handoff);
            row.state = "handed".into();
            Ok(())
        })?;
        self.original.current()?;
        // Handoff ownership, not actual transmission. Only ActorUnsent can release it.
        Ok(StonedunHandoff {
            command:self.original.before.proposal()?.command().id(),
            body:self.original.before.request_body.clone(),
        })
    }
    pub(crate) fn record_ack(&mut self, fact: &ActorAck) -> Result<(), Error> {
        self.owner(&fact.owner)?;
        self.update(|row, _| {
            if row.state != "handed" || row.ack.is_some() { return Err(Error::Changed); }
            row.ack = Some(fact.ack.clone());
            row.state = "acknowledged".into();
            Ok(())
        })
    }
    pub(crate) fn record_known(&mut self, fact: &ActorKnown) -> Result<(), Error> {
        self.owner(&fact.owner)?;
        self.update(|row, _| {
            if row.state != "acknowledged" || row.known.is_some() { return Err(Error::Changed); }
            fact.known.outcome(&row.before, row.ack.as_ref().ok_or(Error::Proof)?)?;
            row.known = Some(fact.known.clone());
            row.state = "known".into();
            Ok(())
        })
    }
    pub(crate) fn record_resources(&mut self, fact: &ActorResources) -> Result<(), Error> {
        self.owner(&fact.owner)?;
        self.update(|row, db| {
            if !["acknowledged","known"].contains(&row.state.as_str()) || row.cost.is_some() {
                return Err(Error::Changed);
            }
            let gross = fact.resources.gross(&row.before, row.ack.as_ref().ok_or(Error::Proof)?)?;
            if let Some(debit_id) = &row.debit_id {
                let changed = db.execute(
                    "UPDATE entries SET state='confirmed',spent=?,income=?,updated=MAX(updated,?)
                    WHERE id=? AND identity=? AND day=? AND category='stargod' AND state='pending'
                    AND reserved=? AND spent IS NULL AND income=0",
                    params![gross.gold_debit,gross.gold_income,chrono::Utc::now().timestamp(),
                        debit_id,row.identity,row.before.day,row.before.amount()?],
                ).map_err(|_| Error::Storage)?;
                if changed != 1 { return Err(Error::Changed); }
            }
            row.cost = Some(fact.resources.clone());
            Ok(())
        })
    }
    #[cfg(test)]
    pub(crate) fn finish_known(&mut self, publication: &ActorPublication) -> Result<StonedunTerminalKind, Error> {
        if self.original.owner.native.is_some() { return Err(Error::Proof); }
        self.owner(&publication.owner)?;
        publication.fresh()?;
        let mut outcome = None;
        self.update_with_publication(Some(publication), |row, _| {
            if row.state != "known" || row.cost.is_none() { return Err(Error::Proof); }
            let kind = StonedunTerminalKind::observed(row.known.as_ref().ok_or(Error::Proof)?
                .outcome(&row.before, row.ack.as_ref().ok_or(Error::Proof)?)?);
            publication.final_resources.validate(
                &row.before, row.ack.as_ref().ok_or(Error::Proof)?,
                row.known.as_ref().ok_or(Error::Proof)?,
                row.cost.as_ref().ok_or(Error::Proof)?,
            )?;
            row.terminal = Some(Terminal::Complete {
                before_sha256:row.before.digest()?,outcome:kind,
                final_resources:publication.final_resources.clone(),
            });
            row.state = "complete".into();
            outcome = Some(kind);
            Ok(())
        })?;
        outcome.ok_or(Error::Proof)
    }
    #[cfg(test)]
    pub(crate) fn finish_actor_unsent(&mut self, unsent: &ActorUnsent) -> Result<(), Error> {
        self.owner(&unsent.owner)?;
        self.update(|row, db| {
            if row.state != "handed" || row.ack.is_some() || row.known.is_some() || row.cost.is_some() {
                return Err(Error::Proof);
            }
            if let Some(debit_id) = &row.debit_id {
                let changed = db.execute(
                    "UPDATE entries SET state='cancelled',updated=MAX(updated,?)
                    WHERE id=? AND identity=? AND day=? AND category='stargod' AND state='pending'
                    AND reserved=? AND spent IS NULL AND income=0",
                    params![chrono::Utc::now().timestamp(),debit_id,row.identity,row.before.day,row.before.amount()?],
                ).map_err(|_| Error::Storage)?;
                if changed != 1 { return Err(Error::Changed); }
            }
            row.terminal = Some(Terminal::ActorBeforeWire {
                before_sha256:row.before.digest()?,attempt_owner:row.before.attempt_owner,
            });
            row.state = "not_sent".into();
            Ok(())
        })
    }
}

#[path = "economic_stonedun_native.rs"]
mod native;

#[cfg(test)]
#[path = "economic_stonedun_tests.rs"]
mod tests;

pub(super) fn validate_transfer(db:&Connection)->Result<(),Error>{rows(db).map(|_|())}
