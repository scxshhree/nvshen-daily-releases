//! Private coin/material actions. This module never reserves a diamond debit.
#[cfg(test)]
use crate::transport::{Effect, RequestSpec};
use crate::{
    codec::Codec,
    login::gateway::Role,
    run_scope::SendGuard,
    transport::{Outcome, Packet, Session},
};
use rusqlite::{params, Connection, OpenFlags, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use thiserror::Error;
use tokio_util::sync::CancellationToken;

const MAX_PROOF: usize = 1024 * 1024;
const MAX_QUOTE: usize = 2 * MAX_PROOF;
const MAX_RESOLUTIONS: usize = 16;
#[path="economic_daily_reset.rs"]
mod daily_reset;

#[path = "economic_equipment_daily_selected.rs"]
pub(crate) mod equipment_daily_selected;
#[path = "economic_recruit.rs"]
pub(crate) mod recruit;
#[path="arena235_journal.rs"]
pub(crate) mod arena235;
#[path="guildboss_journal.rs"]
pub(crate) mod guildboss;
#[path="usegift_journal.rs"]
pub(crate) mod usegift;
#[path="helper_journal.rs"]
pub(crate) mod helper;
#[path="heaven_journal.rs"]
pub(crate) mod heaven;
#[path="bossrealm_journal.rs"]
pub(crate) mod bossrealm;
#[path="endless2_journal.rs"]
pub(crate) mod endless2;
#[path="guildbox_journal.rs"]
pub(crate) mod guildbox;
#[path="element_journal.rs"]
pub(crate) mod element;
#[path="story_sweep_journal.rs"]
pub(crate) mod story_sweep;
#[path="pyramid_journal.rs"]
pub(crate) mod pyramid;
#[path="blackshop_journal.rs"]
pub(crate) mod blackshop;

fn equipment_daily_selected_foreign_in(db: &Connection, journal: &Journal) -> Result<(), Error> {
    if crate::spending::is_full_approval_active() {
        return Ok(());
    }
    crossarena::check_journal_pending(db,journal)?;crossladder::check_journal_pending(db,journal)?;elitematch::check_journal_pending(db,journal)?;gemrealm::check_journal_pending(db,journal)?;arena_team::check_journal_pending(db,journal)?;shop_purchase::check_journal_pending(db,journal)?;guild_modes::check_journal_pending(db,journal)?;home_progression::check_journal_pending(db,journal)?;stargod_draw::check_journal_pending(db,journal)?;
    let identity = journal.identity.as_str();
    stonedun::check_journal_reservation(db, journal)?;
    battlepass::check_foreign_reservation(db, identity)?;
    if Journal::records_in(db, identity)?
        .iter()
        .any(|row| row.state.pending())
        || tower::validate_storage(db, identity)?
        || quickbattle::validate_storage(db, identity)?
    {
        return Err(Error::Pending);
    }
    Ok(())
}
const COLUMNS: &str = "id,identity,domain,canonical,action_json,target_json,cost_json,day,\
quote_json,before_json,contract_revision,settings_revision,policy_revision,state,\
after_json,resolution_json,created,updated";

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub(crate) enum Error {
    #[error("invalid economic action or quote")]
    Invalid,
    #[error("economic journal unavailable; original records retained")]
    Storage,
    #[error("overlapping economic action is unresolved")]
    Pending,
    #[error("canonical economic action is already confirmed")]
    Confirmed,
    #[error("economic permit, native day or original evidence changed")]
    Changed,
    #[error("independent economic proof does not match the original action")]
    Proof,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) enum Domain {
    Donation,
    EquipmentDaily,
    TowerDaily,
}
impl Domain {
    fn key(self) -> &'static str {
        match self {
            Self::Donation => "donation",
            Self::EquipmentDaily => "equipment-daily",
            Self::TowerDaily => "tower-daily",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Guild {
    id: u32,
    server: String,
}
impl Guild {
    pub(crate) fn new(id: u32, server: &str) -> Result<Self, Error> {
        let guild = Self {
            id,
            server: server.into(),
        };
        guild.validate()?;
        Ok(guild)
    }
    fn validate(&self) -> Result<(), Error> {
        if self.id == 0 || !crate::login::directory::valid_server_id(&self.server) {
            return Err(Error::Invalid);
        }
        Ok(())
    }
    pub(crate) fn id(&self) -> u32 {
        self.id
    }
    pub(crate) fn server(&self) -> &str {
        &self.server
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) enum EquipmentRoot {
    Root40102,
    Root40202,
    Root40302,
    Root40402,
}
impl EquipmentRoot {
    #[cfg(test)]
    pub(crate) fn from_product(product: u32) -> Result<Self, Error> {
        match product {
            40102 => Ok(Self::Root40102),
            40202 => Ok(Self::Root40202),
            40302 => Ok(Self::Root40302),
            40402 => Ok(Self::Root40402),
            _ => Err(Error::Invalid),
        }
    }
    pub(crate) fn product(self) -> u32 {
        match self {
            Self::Root40102 => 40102,
            Self::Root40202 => 40202,
            Self::Root40302 => 40302,
            Self::Root40402 => 40402,
        }
    }
    pub(crate) fn material(self) -> u32 {
        self.product() - 1
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) enum Action {
    DonateCoin { guild: Guild },
    DonationBox { guild: Guild, box_id: u8 },
    EquipDaily { root: EquipmentRoot },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) enum Cost {
    Coin(u32),
    EquipmentMaterial { base_id: u32, quantity: u32 },
}
impl Action {
    fn validate(&self) -> Result<(), Error> {
        match self {
            Self::DonateCoin { guild } => guild.validate(),
            Self::DonationBox { guild, box_id } => {
                guild.validate()?;
                if !(1..=3).contains(box_id) {
                    return Err(Error::Invalid);
                }
                Ok(())
            }
            Self::EquipDaily { .. } => Ok(()),
        }
    }
    pub(crate) fn domain(&self) -> Domain {
        match self {
            Self::DonateCoin { .. } | Self::DonationBox { .. } => Domain::Donation,
            Self::EquipDaily { .. } => Domain::EquipmentDaily,
        }
    }
    pub(crate) fn command(&self) -> u16 {
        match self {
            Self::DonateCoin { .. } => 13524,
            Self::DonationBox { .. } => 13574,
            Self::EquipDaily { .. } => 11080,
        }
    }
    pub(crate) fn values(&self) -> Value {
        match self {
            Self::DonateCoin { .. } => json!({"type":1}),
            Self::DonationBox { box_id, .. } => json!({"box_id":box_id}),
            Self::EquipDaily { root } => json!({"base_id":root.product(),"num":1}),
        }
    }
    pub(crate) fn costs(&self) -> Vec<Cost> {
        match self {
            Self::DonateCoin { .. } => vec![Cost::Coin(20000)],
            Self::DonationBox { .. } => vec![],
            Self::EquipDaily { root } => vec![
                Cost::Coin(1056),
                Cost::EquipmentMaterial {
                    base_id: root.material(),
                    quantity: 3,
                },
            ],
        }
    }
    fn guild(&self) -> Option<&Guild> {
        match self {
            Self::DonateCoin { guild } | Self::DonationBox { guild, .. } => Some(guild),
            Self::EquipDaily { .. } => None,
        }
    }
    fn canonical(&self, day: i64) -> Result<String, Error> {
        encode(
            &match self {
                Self::DonateCoin { .. } => json!(["donation", day]),
                Self::DonationBox { guild, box_id } => {
                    json!(["donation-box", day, guild.id, guild.server, box_id])
                }
                Self::EquipDaily { .. } => json!(["equipment-daily", day, 90024]),
            },
            MAX_PROOF,
        )
    }
    fn target(&self) -> Value {
        match self {
            Self::DonateCoin { guild } => json!({"guild":guild,"type":1}),
            Self::DonationBox { guild, box_id } => json!({"guild":guild,"boxId":box_id}),
            Self::EquipDaily { root } => {
                json!({"questId":90024,"product":root.product(),"quantity":1})
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct RoleKey {
    rid: u32,
    server: String,
    name: String,
}
impl RoleKey {
    fn new(role: &Role) -> Result<Self, Error> {
        let key = Self {
            rid: role.rid,
            server: role.server_id.clone(),
            name: role.name.clone(),
        };
        key.validate()?;
        Ok(key)
    }
    fn validate(&self) -> Result<(), Error> {
        if self.rid == 0
            || !crate::login::directory::valid_server_id(&self.server)
            || self.name.trim().is_empty()
            || self.name.len() > 512
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
    fn matches_guard(&self, guard: &SendGuard) -> bool {
        let evidence = guard.evidence();
        evidence["rid"] == self.rid
            && evidence["server"] == self.server
            && evidence["name"] == self.name
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Revisions {
    contract: String,
    settings: Option<String>,
    policy: Option<String>,
}
impl Revisions {
    pub(crate) fn new(
        contract: &str,
        settings: Option<&str>,
        policy: Option<&str>,
    ) -> Result<Self, Error> {
        let revisions = Self {
            contract: contract.into(),
            settings: settings.map(str::to_owned),
            policy: policy.map(str::to_owned),
        };
        revisions.validate()?;
        Ok(revisions)
    }
    fn validate(&self) -> Result<(), Error> {
        if !digest_valid(&self.contract)
            || self
                .settings
                .as_ref()
                .is_some_and(|value| !digest_valid(value))
            || self
                .policy
                .as_ref()
                .is_some_and(|value| !digest_valid(value))
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct Quote {
    action: Action,
    role: RoleKey,
    server_time: i64,
    day: i64,
    revisions: Revisions,
    before: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredQuote {
    action: Action,
    role: RoleKey,
    server_time: i64,
    day: i64,
    revisions: Revisions,
    before: Value,
}
impl Quote {
    pub(crate) fn donation(
        role: &Role,
        guild: Guild,
        server_time: i64,
        revisions: Revisions,
        before: &Value,
    ) -> Result<Self, Error> {
        Self::new(
            Action::DonateCoin { guild },
            role,
            server_time,
            revisions,
            before,
        )
    }
    pub(crate) fn donation_box(
        role: &Role,
        guild: Guild,
        box_id: u8,
        server_time: i64,
        revisions: Revisions,
        before: &Value,
    ) -> Result<Self, Error> {
        Self::new(
            Action::DonationBox { guild, box_id },
            role,
            server_time,
            revisions,
            before,
        )
    }
    fn new(
        action: Action,
        role: &Role,
        server_time: i64,
        revisions: Revisions,
        before: &Value,
    ) -> Result<Self, Error> {
        let quote = Self {
            action,
            role: RoleKey::new(role)?,
            server_time,
            day: crate::spending::server_day(server_time).map_err(|_| Error::Invalid)?,
            revisions,
            before: before.clone(),
        };
        quote.validate()?;
        Ok(quote)
    }
    fn validate(&self) -> Result<(), Error> {
        self.action.validate()?;
        self.role.validate()?;
        self.revisions.validate()?;
        if crate::spending::server_day(self.server_time).ok() != Some(self.day) {
            return Err(Error::Invalid);
        }
        evidence(&self.before)?;
        self.encoded()?;
        Ok(())
    }
    fn decoded(raw: &str) -> Result<Self, Error> {
        if raw.len() > MAX_QUOTE {
            return Err(Error::Storage);
        }
        let stored: StoredQuote = serde_json::from_str(raw).map_err(|_| Error::Storage)?;
        let quote = Self {
            action: stored.action,
            role: stored.role,
            server_time: stored.server_time,
            day: stored.day,
            revisions: stored.revisions,
            before: stored.before,
        };
        quote.validate().map_err(|_| Error::Storage)?;
        if quote.encoded()? != raw {
            return Err(Error::Storage);
        }
        Ok(quote)
    }
    fn encoded(&self) -> Result<String, Error> {
        encode(self, MAX_QUOTE)
    }
    fn digest(&self) -> Result<String, Error> {
        Ok(hash(self.encoded()?.as_bytes()))
    }
    pub(crate) fn action(&self) -> &Action {
        &self.action
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AckFact {
    sequence: u64,
    command: u16,
    body_sha256: String,
    body: Vec<u8>,
    data: Value,
}
impl AckFact {
    fn for_action(&self, action: &Action, positive: bool) -> Result<(), Error> {
        if self.sequence == 0
            || self.command != action.command()
            || !digest_valid(&self.body_sha256)
            || hash(&self.body) != self.body_sha256
        {
            return Err(Error::Proof);
        }
        let codec = Codec::bundled().map_err(|_| Error::Proof)?;
        let decoded = codec
            .decode(self.command, &self.body)
            .map_err(|_| Error::Proof)?;
        if !decoded.tail.is_empty() || decoded.data != self.data {
            return Err(Error::Proof);
        }
        let fields = self.data.as_object().ok_or(Error::Proof)?;
        let (key, size) = match action {
            Action::EquipDaily { .. } => ("result", 2),
            Action::DonationBox { box_id, .. } => {
                if fields.get("box_id").and_then(Value::as_u64) != Some(u64::from(*box_id)) {
                    return Err(Error::Proof);
                }
                ("code", 3)
            }
            Action::DonateCoin { .. } => ("code", 2),
        };
        if fields.len() != size
            || fields.get(key).and_then(Value::as_u64) != Some(u64::from(positive))
            || fields.get("msg").and_then(Value::as_str).is_none()
        {
            return Err(Error::Proof);
        }
        Ok(())
    }
}
#[derive(Debug, PartialEq, Eq)]
struct AckStamp {
    nonce: crate::assets::SessionNonce,
    sequence: u64,
    command: u16,
    body_sha256: String,
}
#[derive(Debug, Serialize)]
pub(crate) struct NativeProof {
    #[serde(skip_serializing)]
    nonce: crate::assets::SessionNonce,
    session_nonce_sha256: String,
    role: RoleKey,
    guild: Option<Guild>,
    server_time: i64,
    day: i64,
    before_sequence: u64,
    ack: AckFact,
    after_sequence: u64,
    evidence: Value,
}
impl NativeProof {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        session: &Session,
        role: &Role,
        guild: Option<Guild>,
        server_time: i64,
        before_sequence: u64,
        ack: &Packet,
        after_sequence: u64,
        independent: &Value,
    ) -> Result<Self, Error> {
        if !session.is_connected()
            || before_sequence == 0
            || before_sequence >= ack.sequence
            || ack.sequence >= after_sequence
            || !ack.tail.is_empty()
        {
            return Err(Error::Proof);
        }
        let codec = Codec::bundled().map_err(|_| Error::Proof)?;
        let decoded = codec
            .decode(ack.command, &ack.body)
            .map_err(|_| Error::Proof)?;
        let data = ack.data.as_ref().ok_or(Error::Proof)?;
        if !decoded.tail.is_empty() || decoded.data != *data {
            return Err(Error::Proof);
        }
        evidence(independent)?;
        evidence(independent.get("business").ok_or(Error::Proof)?)?;
        evidence(independent.get("resources").ok_or(Error::Proof)?)?;
        if let Some(guild) = &guild {
            guild.validate()?;
        }
        let nonce = session.scope_nonce();
        Ok(Self {
            nonce,
            session_nonce_sha256: hash(format!("{nonce:?}").as_bytes()),
            role: RoleKey::new(role)?,
            guild,
            server_time,
            day: crate::spending::server_day(server_time).map_err(|_| Error::Proof)?,
            before_sequence,
            ack: AckFact {
                sequence: ack.sequence,
                command: ack.command,
                body_sha256: hash(&ack.body),
                body: ack.body.to_vec(),
                data: data.clone(),
            },
            after_sequence,
            evidence: independent.clone(),
        })
    }
    fn stamp(&self) -> AckStamp {
        AckStamp {
            nonce: self.nonce,
            sequence: self.ack.sequence,
            command: self.ack.command,
            body_sha256: self.ack.body_sha256.clone(),
        }
    }
    fn for_quote(&self, quote: &Quote, positive: bool) -> Result<(), Error> {
        if self.role != quote.role
            || self.guild.as_ref() != quote.action.guild()
            || self.day != quote.day
            || self.server_time < quote.server_time
            || self.ack.command != quote.action.command()
        {
            return Err(Error::Proof);
        }
        self.ack.for_action(&quote.action, positive)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct ProofBinding {
    quote_sha256: String,
    action: Action,
    costs: Vec<Cost>,
}
impl ProofBinding {
    fn new(quote: &Quote) -> Result<Self, Error> {
        Ok(Self {
            quote_sha256: quote.digest()?,
            action: quote.action.clone(),
            costs: quote.action.costs(),
        })
    }
    fn for_quote(&self, quote: &Quote) -> Result<(), Error> {
        if self != &Self::new(quote)? {
            return Err(Error::Proof);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct StoredAckStamp {
    session_nonce_sha256: String,
    sequence: u64,
    command: u16,
    body_sha256: String,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredNativeProof {
    session_nonce_sha256: String,
    role: RoleKey,
    guild: Option<Guild>,
    server_time: i64,
    day: i64,
    before_sequence: u64,
    ack: AckFact,
    after_sequence: u64,
    evidence: Value,
}
impl StoredNativeProof {
    fn new(native: &NativeProof) -> Self {
        Self {
            session_nonce_sha256: native.session_nonce_sha256.clone(),
            role: native.role.clone(),
            guild: native.guild.clone(),
            server_time: native.server_time,
            day: native.day,
            before_sequence: native.before_sequence,
            ack: native.ack.clone(),
            after_sequence: native.after_sequence,
            evidence: native.evidence.clone(),
        }
    }
    fn stamp(&self) -> StoredAckStamp {
        StoredAckStamp {
            session_nonce_sha256: self.session_nonce_sha256.clone(),
            sequence: self.ack.sequence,
            command: self.ack.command,
            body_sha256: self.ack.body_sha256.clone(),
        }
    }
    fn for_quote(&self, quote: &Quote, positive: bool) -> Result<(), Error> {
        if !digest_valid(&self.session_nonce_sha256)
            || self.role != quote.role
            || self.guild.as_ref() != quote.action.guild()
            || self.day != quote.day
            || self.server_time < quote.server_time
            || crate::spending::server_day(self.server_time).ok() != Some(self.day)
            || self.before_sequence == 0
            || self.before_sequence >= self.ack.sequence
            || self.ack.sequence >= self.after_sequence
        {
            return Err(Error::Proof);
        }
        self.role.validate().map_err(|_| Error::Proof)?;
        if let Some(guild) = &self.guild {
            guild.validate().map_err(|_| Error::Proof)?;
        }
        independent_facts(&self.evidence)?;
        self.ack.for_action(&quote.action, positive)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DonationBenefit {
    own_before: u32,
    own_after: u32,
    type1_before: u32,
    type1_after: u32,
    coin_before: u32,
    coin_after: u32,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BoxBenefit {
    claimed_before: Vec<u8>,
    claimed_after: Vec<u8>,
    box_id: u8,
    own_before: u32,
    own_after: u32,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct EquipmentBenefit {
    coin_before: u32,
    coin_after: u32,
    material_before: u32,
    material_after: u32,
    product_before: u32,
    product_after: u32,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum Benefit {
    Donation(DonationBenefit),
    Box(BoxBenefit),
    Equipment(EquipmentBenefit),
}
impl Benefit {
    fn for_action(&self, action: &Action) -> Result<(), Error> {
        let valid = match (self, action) {
            (Self::Donation(value), Action::DonateCoin { .. }) => {
                value.own_before == 0
                    && value.own_after == 1
                    && value.type1_before == 0
                    && value.type1_after == 1
                    && value.coin_before.checked_sub(value.coin_after) == Some(20000)
            }
            (Self::Box(value), Action::DonationBox { box_id, .. }) => {
                let old: std::collections::BTreeSet<_> =
                    value.claimed_before.iter().copied().collect();
                let fresh: std::collections::BTreeSet<_> =
                    value.claimed_after.iter().copied().collect();
                let mut expected = old.clone();
                value.box_id == *box_id
                    && old.len() == value.claimed_before.len()
                    && fresh.len() == value.claimed_after.len()
                    && old
                        .iter()
                        .chain(fresh.iter())
                        .all(|id| (1..=3).contains(id))
                    && expected.insert(*box_id)
                    && expected == fresh
                    && value.own_before == value.own_after
            }
            (Self::Equipment(value), Action::EquipDaily { .. }) => {
                value.coin_before.checked_sub(value.coin_after) == Some(1056)
                    && value.material_before.checked_sub(value.material_after) == Some(3)
                    && value.product_after.checked_sub(value.product_before) == Some(1)
            }
            _ => false,
        };
        if !valid {
            return Err(Error::Proof);
        }
        Ok(())
    }
}

#[derive(Debug, Serialize, Deserialize)]
enum ScopeKind {
    #[serde(rename = "native-send-scope")]
    Native,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredWireScope {
    kind: ScopeKind,
    rid: u32,
    server: String,
    name: String,
    started_server_time: i64,
    service_day: i64,
    role_sequence: u64,
    role_body_sha256: String,
    clock_sequence: u64,
    server_time: i64,
    activity_epoch: u64,
    checked_elapsed_millis: u64,
    remaining_millis: Option<u64>,
    session_pinned: bool,
}
impl StoredWireScope {
    fn for_quote(&self, quote: &Quote) -> Result<(), Error> {
        if self.rid != quote.role.rid
            || self.server != quote.role.server
            || self.name != quote.role.name
            || self.service_day != quote.day
            || crate::spending::server_day(self.started_server_time).ok() != Some(quote.day)
            || crate::spending::server_day(self.server_time).ok() != Some(quote.day)
            || self.server_time < self.started_server_time
            || self.server_time < quote.server_time
            || self.role_sequence == 0
            || self.clock_sequence == 0
            || !digest_valid(&self.role_body_sha256)
            || !self.session_pinned
        {
            return Err(Error::Proof);
        }
        Ok(())
    }
}
#[derive(Debug, Serialize, Deserialize)]
enum NotSentOutcome {
    NotSent,
}
#[derive(Debug, Serialize, Deserialize)]
enum TransportCause {
    Disconnected,
    Timeout,
    Cancelled,
    InvalidPacket,
    ScopeChanged,
}
impl From<crate::transport::Cause> for TransportCause {
    fn from(cause: crate::transport::Cause) -> Self {
        match cause {
            crate::transport::Cause::Disconnected => Self::Disconnected,
            crate::transport::Cause::Timeout => Self::Timeout,
            crate::transport::Cause::Cancelled => Self::Cancelled,
            crate::transport::Cause::InvalidPacket => Self::InvalidPacket,
            crate::transport::Cause::ScopeChanged => Self::ScopeChanged,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
enum TerminalProof {
    DonationReadback { binding: ProofBinding, after: Value, at:i64 },
    #[serde(rename = "independent-benefit-and-exact-cost")]
    Confirmed {
        binding: ProofBinding,
        native: StoredNativeProof,
        benefit: Benefit,
    },
    #[serde(rename = "matched-negative-and-unchanged-state")]
    Rejected {
        binding: ProofBinding,
        native: StoredNativeProof,
        protected: Value,
        unchanged: Value,
    },
    #[serde(rename = "same-live-proven-unsent")]
    LiveNotSent {
        binding: ProofBinding,
        reason: PrewireReason,
        evidence: Value,
    },
    #[serde(rename = "actor-confirmed-not-sent")]
    TransportNotSent {
        binding: ProofBinding,
        outcome: NotSentOutcome,
        cause: TransportCause,
        wire_scope: StoredWireScope,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "resolution", deny_unknown_fields)]
enum Resolution {
    DonationReadback { binding: ProofBinding, at:i64 },
    #[serde(rename = "unknown")]
    Unknown {
        binding: ProofBinding,
        benefit_observed: u8,
        #[serde(rename = "businessConfirmed")]
        business_confirmed: bool,
        evidence: Value,
    },
    #[serde(rename = "independent-benefit-and-exact-cost")]
    Confirmed {
        binding: ProofBinding,
        ack: StoredAckStamp,
    },
    #[serde(rename = "matched-negative-and-unchanged-state")]
    Rejected {
        binding: ProofBinding,
        ack: StoredAckStamp,
    },
    #[serde(rename = "live-not-sent")]
    LiveNotSent {
        binding: ProofBinding,
        reason: PrewireReason,
    },
    #[serde(rename = "transport-not-sent")]
    TransportNotSent { binding: ProofBinding },
}
impl Resolution {
    fn validate(&self, quote: &Quote) -> Result<(), Error> {
        let binding = match self {
            Self::Unknown {
                binding,
                benefit_observed,
                business_confirmed,
                evidence: facts,
            } => {
                if *benefit_observed > 1 || *business_confirmed {
                    return Err(Error::Proof);
                }
                evidence(facts)?;
                binding
            }
            Self::DonationReadback { binding, .. } | Self::Confirmed { binding, .. }
            | Self::Rejected { binding, .. }
            | Self::LiveNotSent { binding, .. }
            | Self::TransportNotSent { binding } => binding,
        };
        binding.for_quote(quote)?;
        evidence(&serde_json::to_value(self).map_err(|_| Error::Proof)?)?;
        Ok(())
    }
}
impl TerminalProof {
    fn state(&self) -> State {
        match self {
            Self::DonationReadback { .. } | Self::Confirmed { .. } => State::Confirmed,
            Self::Rejected { .. } => State::Rejected,
            Self::LiveNotSent { .. } | Self::TransportNotSent { .. } => State::NotSent,
        }
    }
    fn resolution(&self) -> Resolution {
        match self {
            Self::DonationReadback {binding,at,..} => Resolution::DonationReadback {binding:binding.clone(),at:*at},
            Self::Confirmed {
                binding, native, ..
            } => Resolution::Confirmed {
                binding: binding.clone(),
                ack: native.stamp(),
            },
            Self::Rejected {
                binding, native, ..
            } => Resolution::Rejected {
                binding: binding.clone(),
                ack: native.stamp(),
            },
            Self::LiveNotSent {
                binding, reason, ..
            } => Resolution::LiveNotSent {
                binding: binding.clone(),
                reason: *reason,
            },
            Self::TransportNotSent { binding, .. } => Resolution::TransportNotSent {
                binding: binding.clone(),
            },
        }
    }
    fn validate(&self, quote: &Quote) -> Result<(), Error> {
        let binding = match self {
            Self::DonationReadback {binding,after,at} => {
                donation_readback::validate(quote,after,*at)?;
                binding
            }
            Self::Confirmed {
                binding,
                native,
                benefit,
            } => {
                native.for_quote(quote, true)?;
                benefit.for_action(&quote.action)?;
                binding
            }
            Self::Rejected {
                binding,
                native,
                protected,
                unchanged,
            } => {
                native.for_quote(quote, false)?;
                independent_facts(protected)?;
                independent_facts(unchanged)?;
                if protected != unchanged {
                    return Err(Error::Proof);
                }
                binding
            }
            Self::LiveNotSent {
                binding,
                evidence: facts,
                ..
            } => {
                evidence(facts)?;
                binding
            }
            Self::TransportNotSent {
                binding,
                wire_scope,
                ..
            } => {
                wire_scope.for_quote(quote)?;
                binding
            }
        };
        binding.for_quote(quote)?;
        evidence(&serde_json::to_value(self).map_err(|_| Error::Proof)?)?;
        Ok(())
    }
}

fn independent_facts(value: &Value) -> Result<(), Error> {
    evidence(value)?;
    evidence(value.get("business").ok_or(Error::Proof)?)?;
    evidence(value.get("resources").ok_or(Error::Proof)?)?;
    Ok(())
}
fn history(
    quote: &Quote,
    state: State,
    proof: Option<&TerminalProof>,
    events: &[Resolution],
) -> Result<(), Error> {
    if events.len() > MAX_RESOLUTIONS {
        return Err(Error::Proof);
    }
    for event in events {
        event.validate(quote)?;
    }
    let unknown = |event: &Resolution| matches!(event, Resolution::Unknown { .. });
    if state.pending() {
        if proof.is_some()
            || events.iter().any(|event| !unknown(event))
            || state == State::Reserved && !events.is_empty()
        {
            return Err(Error::Proof);
        }
    } else {
        let proof = proof.ok_or(Error::Proof)?;
        if matches!(proof,TerminalProof::DonationReadback{..}) && (events.len()<2 || !donation_readback::acknowledged(&events[events.len()-2])) { return Err(Error::Proof); }
        proof.validate(quote)?;
        if state != proof.state()
            || events.last() != Some(&proof.resolution())
            || events[..events.len().saturating_sub(1)]
                .iter()
                .any(|event| !unknown(event))
        {
            return Err(Error::Proof);
        }
    }
    Ok(())
}

#[derive(Debug)]
pub(crate) struct Confirmation {
    quote_digest: String,
    ack: AckStamp,
    proof: TerminalProof,
}
impl Confirmation {
    fn checked(quote: &Quote, native: NativeProof, benefit: Value) -> Result<Self, Error> {
        native.for_quote(quote, true)?;
        let ack = native.stamp();
        let proof = TerminalProof::Confirmed {
            binding: ProofBinding::new(quote)?,
            native: StoredNativeProof::new(&native),
            benefit: serde_json::from_value(benefit).map_err(|_| Error::Proof)?,
        };
        proof.validate(quote)?;
        Ok(Self {
            quote_digest: quote.digest()?,
            ack,
            proof,
        })
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn donation(
        quote: &Quote,
        native: NativeProof,
        own_before: u32,
        own_after: u32,
        type1_before: u32,
        type1_after: u32,
        coin_before: u32,
        coin_after: u32,
    ) -> Result<Self, Error> {
        if !matches!(quote.action, Action::DonateCoin { .. })
            || own_before != 0
            || type1_before != 0
            || own_after != 1
            || type1_after != 1
            || coin_before.checked_sub(coin_after) != Some(20000)
        {
            return Err(Error::Proof);
        }
        Self::checked(
            quote,
            native,
            json!({
                "ownBefore":own_before,"ownAfter":own_after,"type1Before":type1_before,
                "type1After":type1_after,"coinBefore":coin_before,"coinAfter":coin_after,
            }),
        )
    }
    pub(crate) fn donation_box(
        quote: &Quote,
        native: NativeProof,
        previous_claimed: &[u8],
        current_claimed: &[u8],
        own_before: u32,
        own_after: u32,
    ) -> Result<Self, Error> {
        let Action::DonationBox { box_id, .. } = quote.action else {
            return Err(Error::Proof);
        };
        let set = |rows: &[u8]| -> Result<std::collections::BTreeSet<u8>, Error> {
            let values: std::collections::BTreeSet<_> = rows.iter().copied().collect();
            if values.len() != rows.len() || rows.iter().any(|id| !(1..=3).contains(id)) {
                return Err(Error::Proof);
            }
            Ok(values)
        };
        let old = set(previous_claimed)?;
        let fresh = set(current_claimed)?;
        let mut expected = old.clone();
        if !expected.insert(box_id) || fresh != expected || own_before != own_after {
            return Err(Error::Proof);
        }
        Self::checked(
            quote,
            native,
            json!({
                "claimedBefore":old,"claimedAfter":fresh,"boxId":box_id,
                "ownBefore":own_before,"ownAfter":own_after,
            }),
        )
    }
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn equipment(
        quote: &Quote,
        native: NativeProof,
        coin_before: u32,
        coin_after: u32,
        material_before: u32,
        material_after: u32,
        product_before: u32,
        product_after: u32,
    ) -> Result<Self, Error> {
        if !matches!(quote.action, Action::EquipDaily { .. })
            || coin_before.checked_sub(coin_after) != Some(1056)
            || material_before.checked_sub(material_after) != Some(3)
            || product_after.checked_sub(product_before) != Some(1)
        {
            return Err(Error::Proof);
        }
        Self::checked(
            quote,
            native,
            json!({
                "coinBefore":coin_before,"coinAfter":coin_after,
                "materialBefore":material_before,"materialAfter":material_after,
                "productBefore":product_before,"productAfter":product_after,
            }),
        )
    }
}

#[derive(Debug)]
pub(crate) struct Rejection {
    quote_digest: String,
    ack: AckStamp,
    proof: TerminalProof,
}
impl Rejection {
    pub(crate) fn unchanged(
        quote: &Quote,
        native: NativeProof,
        protected: &Value,
        unchanged: &Value,
    ) -> Result<Self, Error> {
        native.for_quote(quote, false)?;
        let ack = native.stamp();
        evidence(protected)?;
        evidence(unchanged)?;
        evidence(protected.get("business").ok_or(Error::Proof)?)?;
        evidence(protected.get("resources").ok_or(Error::Proof)?)?;
        if protected != unchanged {
            return Err(Error::Proof);
        }
        let proof = TerminalProof::Rejected {
            binding: ProofBinding::new(quote)?,
            native: StoredNativeProof::new(&native),
            protected: protected.clone(),
            unchanged: unchanged.clone(),
        };
        proof.validate(quote)?;
        Ok(Self {
            quote_digest: quote.digest()?,
            ack,
            proof,
        })
    }
}

fn digest_valid(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
fn hash(raw: &[u8]) -> String {
    format!("{:x}", Sha256::digest(raw))
}
fn encode(value: &impl Serialize, maximum: usize) -> Result<String, Error> {
    let encoded = serde_json::to_string(value).map_err(|_| Error::Invalid)?;
    if encoded.len() > maximum {
        return Err(Error::Invalid);
    }
    Ok(encoded)
}
fn private_tree(value: &Value, depth: usize) -> bool {
    if depth > 64 {
        return false;
    }
    match value {
        Value::Object(map) => map.iter().all(|(key, value)| {
            let key = key.to_ascii_lowercase().replace(['-', '_'], "");
            ![
                "password",
                "passwd",
                "token",
                "accesstoken",
                "refreshtoken",
                "cookie",
                "authorization",
                "ticket",
                "credential",
                "credentials",
                "secret",
            ]
            .contains(&key.as_str())
                && private_tree(value, depth + 1)
        }),
        Value::Array(rows) => rows.iter().all(|value| private_tree(value, depth + 1)),
        _ => true,
    }
}
fn evidence(value: &Value) -> Result<String, Error> {
    if !value.as_object().is_some_and(|object| !object.is_empty()) || !private_tree(value, 0) {
        return Err(Error::Proof);
    }
    encode(value, MAX_PROOF).map_err(|_| Error::Proof)
}
fn stored<T: serde::de::DeserializeOwned + Serialize>(
    raw: &str,
    maximum: usize,
) -> Result<T, Error> {
    if raw.len() > maximum {
        return Err(Error::Storage);
    }
    let decoded: T = serde_json::from_str(raw).map_err(|_| Error::Storage)?;
    let original: Value = serde_json::from_str(raw).map_err(|_| Error::Storage)?;
    if serde_json::to_value(&decoded).map_err(|_| Error::Storage)? != original {
        return Err(Error::Storage);
    }
    Ok(decoded)
}

#[cfg(test)]
struct BusyObservation {
    reached: std::sync::mpsc::Sender<()>,
    first_busy: Option<std::time::Instant>,
}
#[cfg(test)]
thread_local! {
    static BUSY_OBSERVATION: std::cell::RefCell<Option<BusyObservation>> =
        const { std::cell::RefCell::new(None) };
}
#[cfg(test)]
fn observed_busy(_previous_retries: i32) -> bool {
    let retry = BUSY_OBSERVATION.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(observation) = slot.as_mut() else {
            return false;
        };
        let first = match observation.first_busy {
            Some(first) => first,
            None => {
                let first = std::time::Instant::now();
                observation.first_busy = Some(first);
                if observation.reached.send(()).is_err() {
                    return false;
                }
                first
            }
        };
        first.elapsed() < Duration::from_secs(5)
    });
    if retry {
        std::thread::sleep(Duration::from_millis(10));
    }
    retry
}
#[cfg(test)]
fn observe_transaction_contention(connection: &Connection) -> Result<(), Error> {
    if BUSY_OBSERVATION.with(|slot| slot.borrow().is_some()) {
        connection
            .busy_handler(Some(observed_busy))
            .map_err(|_| Error::Storage)?;
    }
    Ok(())
}

#[path = "economic_role_owner.rs"]
pub(crate) mod role_owner;

#[derive(Clone)]
pub(crate) struct Journal {
    path: PathBuf,
    identity: String,
    role_owner: Option<role_owner::RoleOwner>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Reserved,
    Attempted,
    Confirmed,
    NotSent,
    Rejected,
}
impl State {
    fn key(self) -> &'static str {
        match self {
            Self::Reserved => "reserved",
            Self::Attempted => "attempted",
            Self::Confirmed => "confirmed",
            Self::NotSent => "not_sent",
            Self::Rejected => "rejected",
        }
    }
    fn parse(value: &str) -> Result<Self, Error> {
        match value {
            "reserved" => Ok(Self::Reserved),
            "attempted" => Ok(Self::Attempted),
            "confirmed" => Ok(Self::Confirmed),
            "not_sent" => Ok(Self::NotSent),
            "rejected" => Ok(Self::Rejected),
            _ => Err(Error::Storage),
        }
    }
    fn pending(self) -> bool {
        matches!(self, Self::Reserved | Self::Attempted)
    }
}
#[cfg(test)]
#[derive(Debug, Serialize)]
pub(crate) struct PendingAction {
    pub(crate) id: String,
    pub(crate) action: Action,
    pub(crate) day: i64,
    pub(crate) state: String,
}
struct Record {
    id: String,
    quote_json: String,
    quote: Quote,
    state: State,
    resolutions: Vec<Resolution>,
}
impl Journal {
    #[cfg(test)]
    pub(crate) fn new(path: &Path, identity: &str) -> Result<Self, Error> {
        if path.file_name().and_then(|name| name.to_str()) != Some("diamond_spending.sqlite3")
            || !digest_valid(identity)
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            path: path.into(),
            identity: identity.into(),
            role_owner: None,
        })
    }
    fn checked_paths(&self) -> Result<(), Error> {
        crate::accounts::no_redirect(&self.path).map_err(|_| Error::Storage)?;
        for suffix in ["-journal", "-wal", "-shm"] {
            let mut sibling = self.path.as_os_str().to_owned();
            sibling.push(suffix);
            crate::accounts::no_redirect(Path::new(&sibling)).map_err(|_| Error::Storage)?;
        }
        Ok(())
    }
    fn exists(db: &Connection, name: &str) -> Result<bool, Error> {
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)",
            [name],
            |row| row.get(0),
        )
        .map_err(|_| Error::Storage)
    }
    fn columns(db: &Connection, table: &str) -> Result<Vec<String>, Error> {
        let sql = match table {
            "entries" => "PRAGMA table_info(entries)",
            "economic_actions" => "PRAGMA table_info(economic_actions)",
            _ => return Err(Error::Storage),
        };
        let mut statement = db.prepare(sql).map_err(|_| Error::Storage)?;
        let rows = statement
            .query_map([], |row| row.get(1))
            .map_err(|_| Error::Storage)?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|_| Error::Storage)
    }
    fn schema(db: &Connection) -> Result<(), Error> {
        recruit::schema(db)?;
        stonedun::schema(db)?;
        tower::schema(db)?;
        quickbattle::schema(db)?;
        battlepass::schema(db)?;
        let impostors:u32=db.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name IN ('entries','economic_actions') AND type<>'table'",
            [],|row|row.get(0),
        ).map_err(|_| Error::Storage)?;
        if impostors != 0 {
            return Err(Error::Storage);
        }
        if !Self::exists(db, "entries")? && !Self::exists(db, "economic_actions")? {
            let tables: u32 = db.query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
                [], |row| row.get(0),
            ).map_err(|_| Error::Storage)?;
            if tables != 0 {
                return Err(Error::Storage);
            }
        }
        if Self::exists(db, "entries")?
            && Self::columns(db, "entries")?
                != [
                    "id", "identity", "day", "category", "reserved", "spent", "income", "state",
                    "created", "updated",
                ]
        {
            return Err(Error::Storage);
        }
        if Self::exists(db, "economic_actions")?
            && Self::columns(db, "economic_actions")? != COLUMNS.split(',').collect::<Vec<_>>()
        {
            return Err(Error::Storage);
        }
        Ok(())
    }
    fn database<T>(
        &self,
        operation: impl FnOnce(&Transaction<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.checked_paths()?;
        if let Some(parent) = self
            .path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
        {
            crate::accounts::no_redirect(parent).map_err(|_| Error::Storage)?;
            std::fs::create_dir_all(parent).map_err(|_| Error::Storage)?;
        }
        self.checked_paths()?;
        let mut connection = Connection::open(&self.path).map_err(|_| Error::Storage)?;
        connection
            .busy_timeout(crate::run_scope::live_window(5, 30))
            .map_err(|_| Error::Storage)?;
        connection
            .pragma_update(None, "synchronous", "FULL")
            .map_err(|_| Error::Storage)?;
        Self::schema(&connection)?;
        #[cfg(test)]
        observe_transaction_contention(&connection)?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| Error::Storage)?;
        transaction
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS economic_actions (
            id TEXT PRIMARY KEY,identity TEXT NOT NULL,domain TEXT NOT NULL,
            canonical TEXT NOT NULL,action_json TEXT NOT NULL,target_json TEXT NOT NULL,
            cost_json TEXT NOT NULL,day INTEGER NOT NULL,quote_json TEXT NOT NULL,
            before_json TEXT NOT NULL,contract_revision TEXT NOT NULL,
            settings_revision TEXT,policy_revision TEXT,state TEXT NOT NULL,
            after_json TEXT,resolution_json TEXT NOT NULL,
            created INTEGER NOT NULL,updated INTEGER NOT NULL);
            CREATE INDEX IF NOT EXISTS economic_identity_state
            ON economic_actions(identity,state);
            CREATE INDEX IF NOT EXISTS economic_identity_canonical
            ON economic_actions(identity,canonical);",
            )
            .map_err(|_| Error::Storage)?;
        Self::schema(&transaction)?;
        let output = operation(&transaction)?;
        transaction.commit().map_err(|_| Error::Storage)?;
        Ok(output)
    }
    fn bound_action_records(&self, db:&Connection)->Result<Vec<Record>, Error> {
        if let Some(owner)=self.role_owner.as_ref().filter(|_|crate::spending::is_full_approval_active() && !crate::migration_lineage::active()) {
            if owner.identity()!=self.identity { return Err(Error::Changed); }
            Self::schema(db)?;
            recruit::validate_bound_history(db,owner)?;
            stonedun::validate_storage(db,&self.identity)?;
            return Self::records_after_shared_history(db,&self.identity);
        }
        self.records(db)
    }
    fn records(&self, db: &Connection) -> Result<Vec<Record>, Error> {
        Self::records_in(db, &self.identity)
    }
    fn records_in(db: &Connection, expected_identity: &str) -> Result<Vec<Record>, Error> {
        Self::validate_shared_history(db, expected_identity)?;
        Self::records_after_shared_history(db, expected_identity)
    }
    // Both scans validate every row. Their return flags are identity-specific,
    // but this path consumes only validation errors, not the pending flags.
    fn validate_shared_history(db: &Connection, expected_identity: &str) -> Result<(), Error> {
        if !digest_valid(expected_identity) {
            return Err(Error::Invalid);
        }
        Self::schema(db)?;
        recruit::validate_storage(db, expected_identity)?;
        stonedun::validate_storage(db, expected_identity)?;
        Ok(())
    }
    fn records_after_shared_history(db: &Connection, expected_identity: &str) -> Result<Vec<Record>, Error> {
        equipment_daily_selected::validate_storage(db, expected_identity)?;
        quickbattle::validate_storage(db, expected_identity)?;
        tower::validate_storage(db, expected_identity)?;
        battlepass::validate_storage(db, expected_identity)?;
        Self::economic_records_only(db,expected_identity)
    }
    fn economic_records_only(db:&Connection,expected_identity:&str)->Result<Vec<Record>,Error>{
        if !digest_valid(expected_identity) {return Err(Error::Invalid);}
        if !Self::exists(db, "economic_actions")? {
            return Ok(vec![]);
        }
        let mut statement = db
            .prepare(&format!(
                "SELECT {COLUMNS} FROM economic_actions WHERE identity=? ORDER BY rowid"
            ))
            .map_err(|_| Error::Storage)?;
        let mut rows = statement
            .query([expected_identity])
            .map_err(|_| Error::Storage)?;
        let mut records = Vec::new();
        while let Some(row) = rows.next().map_err(|_| Error::Storage)? {
            if records.len() >= 100_000 {
                return Err(Error::Storage);
            }
            let id: String = row.get(0).map_err(|_| Error::Storage)?;
            let identity: String = row.get(1).map_err(|_| Error::Storage)?;
            let domain: String = row.get(2).map_err(|_| Error::Storage)?;
            let canonical: String = row.get(3).map_err(|_| Error::Storage)?;
            let action: String = row.get(4).map_err(|_| Error::Storage)?;
            let target: String = row.get(5).map_err(|_| Error::Storage)?;
            let cost: String = row.get(6).map_err(|_| Error::Storage)?;
            let day: i64 = row.get(7).map_err(|_| Error::Storage)?;
            let quote_json: String = row.get(8).map_err(|_| Error::Storage)?;
            let before: String = row.get(9).map_err(|_| Error::Storage)?;
            let contract: String = row.get(10).map_err(|_| Error::Storage)?;
            let settings: Option<String> = row.get(11).map_err(|_| Error::Storage)?;
            let policy: Option<String> = row.get(12).map_err(|_| Error::Storage)?;
            let state = State::parse(&row.get::<_, String>(13).map_err(|_| Error::Storage)?)?;
            let after: Option<String> = row.get(14).map_err(|_| Error::Storage)?;
            let resolution: String = row.get(15).map_err(|_| Error::Storage)?;
            let created: i64 = row.get(16).map_err(|_| Error::Storage)?;
            let updated: i64 = row.get(17).map_err(|_| Error::Storage)?;
            let quote = Quote::decoded(&quote_json)?;
            if id.len() != 32
                || !id
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
                || identity != expected_identity
                || domain != quote.action.domain().key()
                || canonical != quote.action.canonical(quote.day)?
                || action != encode(&quote.action, MAX_PROOF)?
                || target != encode(&quote.action.target(), MAX_PROOF)?
                || cost != encode(&quote.action.costs(), MAX_PROOF)?
                || day != quote.day
                || before != evidence(&quote.before)?
                || contract != quote.revisions.contract
                || settings != quote.revisions.settings
                || policy != quote.revisions.policy
                || created <= 0
                || updated < created
                || state.pending() == after.is_some()
                || resolution.len() > MAX_QUOTE
            {
                return Err(Error::Storage);
            }
            let proof: Option<TerminalProof> = after
                .as_deref()
                .map(|raw| stored(raw, MAX_PROOF))
                .transpose()?;
            let resolutions: Vec<Resolution> = stored(&resolution, MAX_QUOTE)?;
            history(&quote, state, proof.as_ref(), &resolutions).map_err(|_| Error::Storage)?;
            records.push(Record {
                id,
                quote_json,
                quote,
                state,
                resolutions,
            });
        }
        equipment_daily_selected::validate_legacy_links(db, expected_identity, &records)?;
        Ok(records)
    }
    pub(crate) fn check_foreign_role_reservation297(
        db: &Connection,
        owner: &role_owner::RoleOwner,
    ) -> Result<(), Error> {
        if crate::spending::is_full_approval_active() {
            return Ok(());
        }
        Self::check_economic_role_pending(db, owner, false)
    }
    fn check_other_economic_role_pending(&self, db: &Connection) -> Result<(), Error> {
        if crate::spending::is_full_approval_active() {
            return Ok(());
        }
        match &self.role_owner {
            Some(owner) => Self::check_economic_role_pending(db, owner, true),
            None => Ok(()),
        }
    }
    fn check_economic_role_pending(
        db: &Connection,
        owner: &role_owner::RoleOwner,
        skip_current_identity: bool,
    ) -> Result<(), Error> {
        Self::schema(db)?;
        if !Self::exists(db, "economic_actions")? {
            return Ok(());
        }
        let mut statement = db
            .prepare("SELECT DISTINCT identity FROM economic_actions ORDER BY identity")
            .map_err(|_| Error::Storage)?;
        let mut query = statement.query([]).map_err(|_| Error::Storage)?;
        let mut identities = Vec::new();
        while let Some(row) = query.next().map_err(|_| Error::Storage)? {
            let identity: String = row.get(0).map_err(|_| Error::Storage)?;
            if identities.len() >= 100_000 || !digest_valid(&identity) {
                return Err(Error::Storage);
            }
            identities.push(identity);
        }
        let mut pending = false;
        for identity in identities {
            if skip_current_identity && identity == owner.identity() { continue; }
            // Decode every complete original record before using its role association.
            let records = Self::records_in(db, &identity)?;
            pending |= records.iter().any(|record| {
                record.state.pending()
                    && (identity == owner.identity()
                        || owner.matches_role(record.quote.role.rid, &record.quote.role.server))
            });
        }
        if pending { Err(Error::Pending) } else { Ok(()) }
    }
    fn readonly_records(&self, check: impl FnOnce(&Connection) -> Result<(), Error>) -> Result<Vec<Record>, Error> {
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_| Error::Storage)? {
            return Ok(vec![]);
        }
        let connection = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        connection
            .busy_timeout(crate::run_scope::live_window(5, 30))
            .map_err(|_| Error::Storage)?;
        check(&connection)?;
        self.bound_action_records(&connection)
    }
    #[cfg(test)]
    fn readonly(&self) -> Result<Vec<Record>, Error> {
        self.readonly_records(|_| Ok(()))
    }
    pub(crate) fn check_admission_with_approval(
        &self,
        _domain: Domain,
        full_approval: bool,
    ) -> Result<(), Error> {
        if full_approval || crate::spending::is_full_approval_active() {
            self.checked_paths()?;
            if self.path.try_exists().map_err(|_| Error::Storage)? {
                let _ = self.readonly_records(|_| Ok(()))?;
            }
            return Ok(());
        }
        if self.crossarena_pending()? {return Err(Error::Pending);}
        if self.helper_pending()? {return Err(Error::Pending);}
        if self.story_sweep_pending()? {return Err(Error::Pending);}
        if self.bossrealm_pending()? {return Err(Error::Pending);}
        if self.guildsecret_pending()? {return Err(Error::Pending);}
        if self.pyramid_pending()? {return Err(Error::Pending);}
        if self.usegift_pending()?||self.endless2_pending()?||self.heaven_pending()?||self.guildbox_pending()?||self.element_pending()? {return Err(Error::Pending);}
        self.check_selected_equipment_legacy_admission()?;
        if self.readonly_records(|db| self.check_other_economic_role_pending(db))?.iter().any(|record| record.state.pending())
            || tower::pending(self)?
            || self.quickbattle_pending()?
            || self.pass_pending()?
            || !self.stonedun_pending()?.is_empty()
            || !self.recruit_pending()?.is_empty()
        {
            return Err(Error::Pending);
        }
        Ok(())
    }
    pub(crate) fn check_admission(&self, domain: Domain) -> Result<(), Error> {
        self.check_admission_with_approval(domain, crate::spending::is_full_approval_active())
    }
    #[cfg(test)]
    pub(crate) fn pending(&self) -> Result<Vec<PendingAction>, Error> {
        Ok(self
            .readonly()?
            .into_iter()
            .filter(|record| record.state.pending())
            .map(|record| PendingAction {
                id: record.id,
                action: record.quote.action,
                day: record.quote.day,
                state: record.state.key().into(),
            })
            .collect())
    }
    pub(crate) fn reserve(&self, quote: Quote) -> Result<Permit, Error> {
        quote.validate()?;
        self.check_bound_role(quote.role.rid, &quote.role.server)?;
        let quote_json = quote.encoded()?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        let canonical = quote.action.canonical(quote.day)?;
        self.database(|db| {
            let full_approval = crate::spending::is_full_approval_active();
            if !full_approval {
                stonedun::check_journal_reservation(db, self)?;
                battlepass::check_foreign_reservation(db, &self.identity)?;
                self.check_other_economic_role_pending(db)?;
                equipment_daily_selected::check_other_equipment_role_pending(db, self)?;
                equipment_daily_selected::check_legacy_reserve(db, &self.identity, &quote)?;
                if tower::validate_storage(db, &self.identity)?
                    || quickbattle::validate_storage(db, &self.identity)?
                {
                    return Err(Error::Pending);
                }
            }
            let records = self.bound_action_records(db)?;
            // All three supported actions alter coin or its independent observation.
            if !full_approval && records.iter().any(|record| record.state.pending()) {
                return Err(Error::Pending);
            }
            for record in records {
                if record.state == State::Confirmed
                    && record.quote.action.canonical(record.quote.day)? == canonical
                {
                    return Err(Error::Confirmed);
                }
            }
            let now = chrono::Utc::now().timestamp();
            db.execute(
                "INSERT INTO economic_actions VALUES (
                ?,?,?,?,?,?,?,?,?,?,?,?,?, 'reserved',NULL,'[]',?,?)",
                params![
                    id,
                    self.identity,
                    quote.action.domain().key(),
                    canonical,
                    encode(&quote.action, MAX_PROOF)?,
                    encode(&quote.action.target(), MAX_PROOF)?,
                    encode(&quote.action.costs(), MAX_PROOF)?,
                    quote.day,
                    quote_json,
                    evidence(&quote.before)?,
                    quote.revisions.contract,
                    quote.revisions.settings,
                    quote.revisions.policy,
                    now,
                    now,
                ],
            )
            .map_err(|_| Error::Storage)?;
            Ok(())
        })?;
        Ok(Permit {
            journal: self.clone(),
            id,
            quote,
            quote_json,
            local: Local::Reserved,
            received_ack: None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Local {
    Reserved,
    Prepared,
    Handed,
    Finished,
    Failed,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) enum PrewireReason {
    Cancelled,
    ScopeChanged,
    ResourcesChanged,
    BusinessChanged,
    RevisionChanged,
    EncodingFailed,
}
pub(crate) struct Permit {
    journal: Journal,
    id: String,
    quote: Quote,
    quote_json: String,
    local: Local,
    received_ack: Option<AckStamp>,
}
#[derive(Debug)]
pub(crate) struct SendError {
    pub(crate) detail: String,
    pub(crate) not_sent: bool,
    pub(crate) receipt_settled: bool,
}
impl Permit {
    pub(crate) fn id(&self) -> &str {
        &self.id
    }
    pub(crate) fn quote(&self) -> &Quote {
        &self.quote
    }
    fn original(&self, db: &Connection, state: State) -> Result<Record, Error> {
        self.journal.check_bound_role(self.quote.role.rid, &self.quote.role.server)?;
        if !crate::spending::is_full_approval_active() {
            stonedun::check_journal_reservation(db, &self.journal)?;
            battlepass::check_foreign_reservation(db, &self.journal.identity)?;
            if tower::validate_storage(db, &self.journal.identity)?
                || quickbattle::validate_storage(db, &self.journal.identity)?
            {
                return Err(Error::Pending);
            }
        }
        let record = self
            .journal
            .bound_action_records(db)?
            .into_iter()
            .find(|record| record.id == self.id)
            .ok_or(Error::Changed)?;
        if record.state != state || record.quote_json != self.quote_json {
            return Err(Error::Changed);
        }
        Ok(record)
    }
    pub(crate) fn prepare_send(&mut self, server_time: i64) -> Result<(), Error> {
        if self.local != Local::Reserved
            || server_time < self.quote.server_time
            || crate::spending::server_day(server_time).ok() != Some(self.quote.day)
        {
            return Err(Error::Changed);
        }
        self.journal.database(|db| {
            self.original(db, State::Reserved)?;
            let changed = db
                .execute(
                    "UPDATE economic_actions SET state='attempted',updated=MAX(updated,?)
                WHERE id=? AND identity=? AND state='reserved' AND quote_json=?",
                    params![
                        chrono::Utc::now().timestamp(),
                        self.id,
                        self.journal.identity,
                        self.quote_json
                    ],
                )
                .map_err(|_| Error::Storage)?;
            if changed != 1 {
                return Err(Error::Changed);
            }
            Ok(())
        })?;
        self.local = Local::Prepared;
        Ok(())
    }
    fn settle(&mut self, from: State, proof: TerminalProof) -> Result<(), Error> {
        proof.validate(&self.quote)?;
        let to = proof.state();
        let event = proof.resolution();
        let after = evidence(&serde_json::to_value(&proof).map_err(|_| Error::Proof)?)?;
        let result = self.journal.database(|db| {
            let mut record = self.original(db, from)?;
            if record.resolutions.len() >= MAX_RESOLUTIONS {
                return Err(Error::Storage);
            }
            record.resolutions.push(event);
            history(&record.quote, to, Some(&proof), &record.resolutions)
                .map_err(|_| Error::Storage)?;
            let resolution = encode(&record.resolutions, MAX_QUOTE)?;
            let changed = db
                .execute(
                    "UPDATE economic_actions SET state=?,after_json=?,resolution_json=?,
                updated=MAX(updated,?) WHERE id=? AND identity=? AND state=? AND quote_json=?",
                    params![
                        to.key(),
                        after,
                        resolution,
                        chrono::Utc::now().timestamp(),
                        self.id,
                        self.journal.identity,
                        from.key(),
                        self.quote_json
                    ],
                )
                .map_err(|_| Error::Storage)?;
            if changed != 1 {
                return Err(Error::Changed);
            }
            Ok(())
        });
        self.local = if result.is_ok() {
            Local::Finished
        } else {
            Local::Failed
        };
        result
    }
    pub(crate) fn cancel_live_unsent(
        &mut self,
        reason: PrewireReason,
        independent: &Value,
    ) -> Result<(), Error> {
        let from = match self.local {
            Local::Reserved => State::Reserved,
            Local::Prepared => State::Attempted,
            _ => return Err(Error::Changed),
        };
        evidence(independent)?;
        let proof = TerminalProof::LiveNotSent {
            binding: ProofBinding::new(&self.quote)?,
            reason,
            evidence: independent.clone(),
        };
        self.settle(from, proof)
    }
    fn unsent_error(&mut self, reason: PrewireReason, detail: String) -> SendError {
        let saved = self.cancel_live_unsent(reason, &json!({"prewire":true}));
        SendError {
            detail: match saved {
                Ok(()) => detail,
                Err(error) => format!("{detail}; not-sent save failed: {error}"),
            },
            not_sent: true,
            receipt_settled: saved.is_ok(),
        }
    }
    #[cfg(test)]
    pub(crate) async fn send_prepared_guarded(
        &mut self,
        session: &Session,
        guard: &SendGuard,
        cancel: &CancellationToken,
    ) -> Result<Packet, SendError> {
        if self.local != Local::Prepared {
            return Err(SendError {
                detail: Error::Changed.to_string(),
                not_sent: false,
                receipt_settled: false,
            });
        }
        if guard.service_day() != self.quote.day
            || guard.server_time() < self.quote.server_time
            || !self.quote.role.matches_guard(guard)
        {
            return Err(self.unsent_error(PrewireReason::ScopeChanged, Error::Changed.to_string()));
        }
        let codec = match Codec::new(crate::PROTOCOL) {
            Ok(codec) => codec,
            Err(_) => {
                return Err(
                    self.unsent_error(PrewireReason::EncodingFailed, Error::Invalid.to_string())
                )
            }
        };
        self.local = Local::Handed;
        let result = session
            .request_guarded(
                &codec,
                RequestSpec {
                    command: self.quote.action.command(),
                    expected: self.quote.action.command(),
                    effect: Effect::Mutation,
                    timeout: Duration::from_secs(6),
                },
                &self.quote.action.values(),
                guard,
                cancel,
            )
            .await;
        match result {
            Ok(packet) => {
                self.received_ack = Some(AckStamp {
                    nonce: session.scope_nonce(),
                    sequence: packet.sequence,
                    command: packet.command,
                    body_sha256: hash(&packet.body),
                });
                Ok(packet)
            }
            Err(error) => {
                let not_sent = error.outcome == Outcome::NotSent;
                let mut detail = error.to_string();
                let mut receipt_settled = false;
                if not_sent {
                    let saved = (|| {
                        let proof = TerminalProof::TransportNotSent {
                            binding: ProofBinding::new(&self.quote)?,
                            outcome: NotSentOutcome::NotSent,
                            cause: error.cause.into(),
                            wire_scope: serde_json::from_value(guard.evidence())
                                .map_err(|_| Error::Proof)?,
                        };
                        self.settle(State::Attempted, proof)
                    })();
                    receipt_settled = saved.is_ok();
                    if let Err(saved) = saved {
                        detail.push_str(&format!("; not-sent save failed: {saved}"));
                    }
                }
                Err(SendError {
                    detail,
                    not_sent,
                    receipt_settled,
                })
            }
        }
    }
    pub(crate) fn confirm(&mut self, proof: Confirmation) -> Result<(), Error> {
        if self.local != Local::Handed
            || self.received_ack.as_ref() != Some(&proof.ack)
            || self.quote.digest()? != proof.quote_digest
        {
            return Err(Error::Changed);
        }
        self.settle(State::Attempted, proof.proof)
    }
    pub(crate) fn reject(&mut self, proof: Rejection) -> Result<(), Error> {
        if self.local != Local::Handed
            || self.received_ack.as_ref() != Some(&proof.ack)
            || self.quote.digest()? != proof.quote_digest
        {
            return Err(Error::Changed);
        }
        self.settle(State::Attempted, proof.proof)
    }
    pub(crate) fn record_unknown(
        &mut self,
        benefit_observed: bool,
        independent: &Value,
    ) -> Result<(), Error> {
        if self.local != Local::Handed {
            return Err(Error::Changed);
        }
        evidence(independent)?;
        let event = Resolution::Unknown {
            binding: ProofBinding::new(&self.quote)?,
            benefit_observed: u8::from(benefit_observed),
            business_confirmed: false,
            evidence: independent.clone(),
        };
        event.validate(&self.quote)?;
        let result = self.journal.database(|db| {
            let mut record = self.original(db, State::Attempted)?;
            if record.resolutions.len() >= MAX_RESOLUTIONS {
                return Err(Error::Storage);
            }
            record.resolutions.push(event);
            history(&record.quote, State::Attempted, None, &record.resolutions)
                .map_err(|_| Error::Storage)?;
            let changed = db
                .execute(
                    "UPDATE economic_actions SET resolution_json=?,updated=MAX(updated,?)
                WHERE id=? AND identity=? AND state='attempted' AND quote_json=?",
                    params![
                        encode(&record.resolutions, MAX_QUOTE)?,
                        chrono::Utc::now().timestamp(),
                        self.id,
                        self.journal.identity,
                        self.quote_json
                    ],
                )
                .map_err(|_| Error::Storage)?;
            if changed != 1 {
                return Err(Error::Changed);
            }
            Ok(())
        });
        if result.is_err() {
            self.local = Local::Failed;
        }
        result
    }
}
// No Drop cleanup and no API that recreates a live Permit from persisted data.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        assets::SessionNonce,
        codec,
        run_scope::{Constraints, RunScope},
    };
    use std::sync::{mpsc, Arc, Barrier};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    const NOW: i64 = 1793621877;
    fn role() -> Role {
        Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 90,
        }
    }
    fn identity() -> String {
        crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
    }
    fn revisions() -> Revisions {
        Revisions::new(&"a".repeat(64), Some(&"b".repeat(64)), None).unwrap()
    }
    fn guild(id: u32) -> Guild {
        Guild::new(id, "ns_300").unwrap()
    }
    fn facts() -> Value {
        json!({"business":{"original":true},"resources":{"coin":20000,"material":3}})
    }
    fn quote(action: Action, time: i64, caller: &str) -> Quote {
        Quote::new(
            action,
            &role(),
            time,
            revisions(),
            &json!({"business":{"caller":caller},"resources":{"coin":20000,"material":3}}),
        )
        .unwrap()
    }
    fn donate(time: i64, caller: &str) -> Quote {
        quote(Action::DonateCoin { guild: guild(9) }, time, caller)
    }
    fn journal(folder: &tempfile::TempDir) -> Journal {
        Journal::new(&folder.path().join("diamond_spending.sqlite3"), &identity()).unwrap()
    }
    fn packet(command: u16, sequence: u64, value: Value) -> Packet {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let body =
            codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
        let decoded = codec.decode(command, &body).unwrap();
        Packet {
            sequence,
            command,
            body: body.into(),
            data: Some(decoded.data),
            tail: decoded.tail.into(),
        }
    }
    fn ack(action: &Action, positive: bool, sequence: u64) -> Packet {
        packet(
            action.command(),
            sequence,
            match action {
                Action::DonateCoin { .. } => json!({"code":u8::from(positive),"msg":""}),
                Action::DonationBox { box_id, .. } => {
                    json!({"code":u8::from(positive),"msg":"","box_id":box_id})
                }
                Action::EquipDaily { .. } => json!({"result":u8::from(positive),"msg":""}),
            },
        )
    }
    // Unit-only settlement fixtures; TCP tests below exercise the real handoff.
    fn native(permit: &mut Permit, positive: bool) -> NativeProof {
        assert_eq!(permit.local, Local::Prepared);
        let response = ack(&permit.quote.action, positive, 20);
        let nonce = SessionNonce::generate();
        let proof = NativeProof {
            nonce,
            session_nonce_sha256: hash(format!("{nonce:?}").as_bytes()),
            role: permit.quote.role.clone(),
            guild: permit.quote.action.guild().cloned(),
            server_time: permit.quote.server_time + 1,
            day: permit.quote.day,
            before_sequence: 10,
            ack: AckFact {
                sequence: response.sequence,
                command: response.command,
                body_sha256: hash(&response.body),
                body: response.body.to_vec(),
                data: response.data.unwrap(),
            },
            after_sequence: 30,
            evidence: facts(),
        };
        permit.local = Local::Handed;
        permit.received_ack = Some(proof.stamp());
        proof
    }
    fn confirmation(permit: &mut Permit) -> Confirmation {
        let native = native(permit, true);
        match permit.quote.action {
            Action::DonateCoin { .. } => {
                Confirmation::donation(&permit.quote, native, 0, 1, 0, 1, 20000, 0).unwrap()
            }
            Action::DonationBox { box_id, .. } => {
                Confirmation::donation_box(&permit.quote, native, &[], &[box_id], 1, 1).unwrap()
            }
            Action::EquipDaily { .. } => {
                Confirmation::equipment(&permit.quote, native, 1056, 0, 3, 0, 0, 1).unwrap()
            }
        }
    }
    fn state(journal: &Journal) -> String {
        let db = Connection::open(&journal.path).unwrap();
        db.query_row(
            "SELECT state FROM economic_actions WHERE identity=? ORDER BY rowid LIMIT 1",
            [&journal.identity],
            |row| row.get(0),
        )
        .unwrap()
    }
    fn trigger(journal: &Journal, target: &str) {
        let db = Connection::open(&journal.path).unwrap();
        let sql = match target {
            "attempted" => "CREATE TRIGGER fail_prepare BEFORE UPDATE OF state ON economic_actions WHEN NEW.state='attempted' BEGIN SELECT RAISE(ABORT,'prepare-fault'); END;",
            "not_sent" => "CREATE TRIGGER fail_unsent BEFORE UPDATE OF state ON economic_actions WHEN NEW.state='not_sent' BEGIN SELECT RAISE(ABORT,'unsent-fault'); END;",
            "confirmed" => "CREATE TRIGGER fail_confirm BEFORE UPDATE OF state ON economic_actions WHEN NEW.state='confirmed' BEGIN SELECT RAISE(ABORT,'confirm-fault'); END;",
            "rejected" => "CREATE TRIGGER fail_reject BEFORE UPDATE OF state ON economic_actions WHEN NEW.state='rejected' BEGIN SELECT RAISE(ABORT,'reject-fault'); END;",
            _ => panic!("unknown failure trigger"),
        };
        db.execute_batch(sql).unwrap();
    }

    #[test]
    fn actions_encode_only_the_fixed_coin_box_and_single_root_contracts() {
        let donation = Action::DonateCoin { guild: guild(9) };
        assert_eq!(donation.command(), 13524);
        assert_eq!(donation.values(), json!({"type":1}));
        assert_eq!(donation.costs(), vec![Cost::Coin(20000)]);
        for box_id in 1..=3 {
            let action = Action::DonationBox {
                guild: guild(9),
                box_id,
            };
            assert_eq!(action.command(), 13574);
            assert_eq!(action.values(), json!({"box_id":box_id}));
            assert!(action.costs().is_empty());
        }
        for product in [40102, 40202, 40302, 40402] {
            let root = EquipmentRoot::from_product(product).unwrap();
            let action = Action::EquipDaily { root };
            assert_eq!(action.command(), 11080);
            assert_eq!(action.values(), json!({"base_id":product,"num":1}));
            assert_eq!(
                action.costs(),
                vec![
                    Cost::Coin(1056),
                    Cost::EquipmentMaterial {
                        base_id: product - 1,
                        quantity: 3
                    },
                ]
            );
            assert_eq!(action.target()["questId"], 90024);
        }
        for product in [0, 40101, 40103, 40417, u32::MAX] {
            assert_eq!(
                EquipmentRoot::from_product(product).err(),
                Some(Error::Invalid)
            );
        }
        for box_id in [0, 4, 255] {
            assert_eq!(
                Quote::donation_box(&role(), guild(9), box_id, NOW, revisions(), &facts()).err(),
                Some(Error::Invalid)
            );
        }
        assert!(serde_json::from_value::<Action>(json!({"DonateDiamond":{"type":2}})).is_err());
        assert!(Guild::new(0, "ns_300").is_err());
        assert!(Guild::new(9, "").is_err());
    }
    #[test]
    fn quote_is_bounded_private_revisioned_and_not_an_arbitrary_price() {
        assert!(Revisions::new("unstamped", None, None).is_err());
        assert!(Revisions::new(&"a".repeat(64), Some(""), None).is_err());
        assert!(Quote::donation(&role(), guild(9), NOW, revisions(), &json!({})).is_err());
        for before in [
            json!({"nested":{"access_token":"not-allowed"}}),
            json!({"password":"not-allowed"}),
            json!({"original":"x".repeat(MAX_PROOF)}),
        ] {
            assert!(Quote::donation(&role(), guild(9), NOW, revisions(), &before).is_err());
        }
        let original = donate(NOW, "daily");
        let encoded = original.encoded().unwrap();
        let decoded = Quote::decoded(&encoded).unwrap();
        assert_eq!(decoded.encoded().unwrap(), encoded);
        let mut substituted: Value = serde_json::from_str(&encoded).unwrap();
        substituted["costs"] = json!([{"Diamonds":1}]);
        assert!(Quote::decoded(&substituted.to_string()).is_err());
    }
    #[test]
    fn read_only_admission_on_missing_ledger_never_creates_a_store() {
        let folder = tempfile::tempdir().unwrap();
        let journal = journal(&folder);
        assert!(journal.check_admission(Domain::Donation).is_ok());
        assert!(journal.pending().unwrap().is_empty());
        assert!(!journal.path.exists());
        assert!(Journal::new(
            &folder.path().join("free_reward_receipts.sqlite3"),
            &identity()
        )
        .is_err());
        assert!(Journal::new(&journal.path, &"A".repeat(64)).is_err());
    }
    #[test]
    fn unresolved_coin_observations_fence_all_callers_days_guilds_and_roots() {
        let folder = tempfile::tempdir().unwrap();
        let journal = journal(&folder);
        let first = journal.reserve(donate(NOW, "standalone")).unwrap();
        drop(first);
        for time in [NOW, NOW + 86400] {
            for action in [
                Action::DonateCoin { guild: guild(99) },
                Action::DonationBox {
                    guild: guild(99),
                    box_id: 1,
                },
                Action::EquipDaily {
                    root: EquipmentRoot::Root40102,
                },
                Action::EquipDaily {
                    root: EquipmentRoot::Root40402,
                },
            ] {
                let reopened = Journal::new(&journal.path, &identity()).unwrap();
                assert_eq!(
                    reopened.reserve(quote(action, time, "fx-alias")).err(),
                    Some(Error::Pending)
                );
                assert_eq!(
                    reopened.check_admission(Domain::EquipmentDaily),
                    Err(Error::Pending)
                );
            }
        }
        assert_eq!(journal.pending().unwrap()[0].state, "reserved");
    }
    #[test]
    fn confirmed_canonical_donation_and_equipment_ignore_guild_root_and_caller() {
        for equipment in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let journal = journal(&folder);
            let first = if equipment {
                quote(
                    Action::EquipDaily {
                        root: EquipmentRoot::Root40102,
                    },
                    NOW,
                    "daily",
                )
            } else {
                donate(NOW, "daily")
            };
            let mut permit = journal.reserve(first).unwrap();
            permit.prepare_send(NOW).unwrap();
            let proof = confirmation(&mut permit);
            permit.confirm(proof).unwrap();
            let alternative = if equipment {
                quote(
                    Action::EquipDaily {
                        root: EquipmentRoot::Root40402,
                    },
                    NOW,
                    "fx-equip",
                )
            } else {
                quote(
                    Action::DonateCoin { guild: guild(100) },
                    NOW,
                    "fx-guilddonate",
                )
            };
            assert_eq!(journal.reserve(alternative).err(), Some(Error::Confirmed));
            assert!(journal
                .reserve(if equipment {
                    quote(
                        Action::EquipDaily {
                            root: EquipmentRoot::Root40402,
                        },
                        NOW + 86400,
                        "next-day",
                    )
                } else {
                    donate(NOW + 86400, "next-day")
                })
                .is_ok());
        }
    }
    #[test]
    fn box_confirmation_is_exact_to_its_original_guild_day_and_box() {
        let folder = tempfile::tempdir().unwrap();
        let journal = journal(&folder);
        let action = Action::DonationBox {
            guild: guild(9),
            box_id: 1,
        };
        let mut permit = journal.reserve(quote(action.clone(), NOW, "box")).unwrap();
        permit.prepare_send(NOW).unwrap();
        let proof = confirmation(&mut permit);
        permit.confirm(proof).unwrap();
        assert_eq!(
            journal.reserve(quote(action, NOW, "alias")).err(),
            Some(Error::Confirmed)
        );
        let mut different = journal
            .reserve(quote(
                Action::DonationBox {
                    guild: guild(9),
                    box_id: 2,
                },
                NOW,
                "next-box",
            ))
            .unwrap();
        different
            .cancel_live_unsent(PrewireReason::Cancelled, &json!({"cancelled":true}))
            .unwrap();
        assert!(journal
            .reserve(quote(
                Action::DonationBox {
                    guild: guild(10),
                    box_id: 1
                },
                NOW,
                "other-guild"
            ))
            .is_ok());
    }
    #[test]
    fn concurrent_immediate_reservations_cannot_issue_two_overlapping_permits() {
        let folder = tempfile::tempdir().unwrap();
        let journal = journal(&folder);
        let barrier = Arc::new(Barrier::new(2));
        let workers = (0..2)
            .map(|index| {
                let journal = journal.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    journal
                        .reserve(if index == 0 {
                            donate(NOW, "standalone")
                        } else {
                            quote(
                                Action::EquipDaily {
                                    root: EquipmentRoot::Root40202,
                                },
                                NOW,
                                "daily",
                            )
                        })
                        .is_ok()
                })
            })
            .collect::<Vec<_>>();
        assert_eq!(
            workers
                .into_iter()
                .map(|worker| usize::from(worker.join().unwrap()))
                .sum::<usize>(),
            1
        );
        assert_eq!(journal.pending().unwrap().len(), 1);
    }
    #[test]
    fn every_durable_crash_retains_the_original_capability_fence_after_reopen() {
        for boundary in ["reserved", "attempted", "handed", "unknown"] {
            let folder = tempfile::tempdir().unwrap();
            let journal = journal(&folder);
            let mut permit = journal.reserve(donate(NOW, "original")).unwrap();
            if boundary != "reserved" {
                permit.prepare_send(NOW).unwrap();
            }
            if matches!(boundary, "handed" | "unknown") {
                permit.local = Local::Handed;
            }
            if boundary == "unknown" {
                permit.record_unknown(true, &facts()).unwrap();
            }
            let original = permit.quote_json.clone();
            drop(permit);
            let reopened = Journal::new(&journal.path, &identity()).unwrap();
            assert_eq!(
                reopened.check_admission(Domain::Donation),
                Err(Error::Pending)
            );
            assert_eq!(
                reopened.reserve(donate(NOW + 86400, "new-caller")).err(),
                Some(Error::Pending)
            );
            let records = reopened.readonly().unwrap();
            assert_eq!(records[0].quote_json, original);
            assert_eq!(
                records[0].state.key(),
                if boundary == "reserved" {
                    "reserved"
                } else {
                    "attempted"
                }
            );
        }
    }
    #[test]
    fn failed_prepare_and_all_failed_terminal_saves_leave_original_pending_rows() {
        for terminal in ["attempted", "not_sent", "confirmed", "rejected"] {
            let folder = tempfile::tempdir().unwrap();
            let journal = journal(&folder);
            let mut permit = journal.reserve(donate(NOW, "original")).unwrap();
            let original = permit.quote_json.clone();
            if terminal == "attempted" {
                trigger(&journal, terminal);
                assert_eq!(permit.prepare_send(NOW), Err(Error::Storage));
                assert_eq!(state(&journal), "reserved");
            } else {
                permit.prepare_send(NOW).unwrap();
                trigger(&journal, terminal);
                let result = match terminal {
                    "not_sent" => {
                        permit.cancel_live_unsent(PrewireReason::ResourcesChanged, &facts())
                    }
                    "confirmed" => {
                        let proof = confirmation(&mut permit);
                        permit.confirm(proof)
                    }
                    "rejected" => {
                        let native = native(&mut permit, false);
                        let proof =
                            Rejection::unchanged(permit.quote(), native, &facts(), &facts())
                                .unwrap();
                        permit.reject(proof)
                    }
                    _ => unreachable!(),
                };
                assert_eq!(result, Err(Error::Storage));
                assert_eq!(state(&journal), "attempted");
            }
            assert_eq!(journal.readonly().unwrap()[0].quote_json, original);
            assert_eq!(
                journal.check_admission(Domain::EquipmentDaily),
                Err(Error::Pending)
            );
        }
    }
    #[test]
    fn failed_reservation_never_issues_a_permit_and_rolls_back_its_insert() {
        let folder = tempfile::tempdir().unwrap();
        let journal = journal(&folder);
        journal.database(|_| Ok(())).unwrap();
        let db = Connection::open(&journal.path).unwrap();
        db.execute_batch(
            "CREATE TRIGGER refuse_reserve BEFORE INSERT ON economic_actions
            BEGIN SELECT RAISE(ABORT,'reserve-fault'); END;",
        )
        .unwrap();
        assert_eq!(
            journal.reserve(donate(NOW, "daily")).err(),
            Some(Error::Storage)
        );
        assert!(journal.pending().unwrap().is_empty());
        let count: u32 = db
            .query_row("SELECT COUNT(*) FROM economic_actions", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 0);
    }
    #[test]
    fn live_unsent_and_confirmation_cannot_be_reused_or_recreated_from_a_stored_row() {
        let folder = tempfile::tempdir().unwrap();
        let journal = journal(&folder);
        let mut permit = journal.reserve(donate(NOW, "daily")).unwrap();
        permit.prepare_send(NOW).unwrap();
        permit
            .cancel_live_unsent(PrewireReason::BusinessChanged, &facts())
            .unwrap();
        assert_eq!(permit.prepare_send(NOW), Err(Error::Changed));
        assert_eq!(
            permit.cancel_live_unsent(PrewireReason::Cancelled, &facts()),
            Err(Error::Changed)
        );
        let reopened = Journal::new(&journal.path, &identity()).unwrap();
        assert!(reopened.pending().unwrap().is_empty());
        let mut permitted = reopened.reserve(donate(NOW, "new-explicit-run")).unwrap();
        permitted.prepare_send(NOW).unwrap();
        let proof = confirmation(&mut permitted);
        permitted.confirm(proof).unwrap();
        assert_eq!(permitted.prepare_send(NOW), Err(Error::Changed));
        assert_eq!(
            permitted.record_unknown(false, &facts()),
            Err(Error::Changed)
        );
        assert_eq!(
            reopened.reserve(donate(NOW, "third-run")).err(),
            Some(Error::Confirmed)
        );
    }
    #[test]
    fn negative_ack_alone_or_changed_protected_resources_cannot_reject() {
        for wrong in ["business", "resources", "ack", "scope"] {
            let folder = tempfile::tempdir().unwrap();
            let journal = journal(&folder);
            let mut permit = journal.reserve(donate(NOW, "daily")).unwrap();
            permit.prepare_send(NOW).unwrap();
            let mut native = native(&mut permit, wrong == "ack");
            if wrong == "scope" {
                native.guild = Some(guild(10));
            }
            let protected = facts();
            let mut current = protected.clone();
            if wrong == "business" {
                current["business"]["original"] = json!(false);
            }
            if wrong == "resources" {
                current["resources"]["coin"] = json!(19999);
            }
            assert!(Rejection::unchanged(permit.quote(), native, &protected, &current).is_err());
            assert_eq!(state(&journal), "attempted");
        }
    }
    #[test]
    fn unknown_benefit_is_audit_only_and_cannot_settle_cost_or_create_a_diamond_entry() {
        let folder = tempfile::tempdir().unwrap();
        let journal = journal(&folder);
        let mut permit = journal
            .reserve(quote(
                Action::EquipDaily {
                    root: EquipmentRoot::Root40302,
                },
                NOW,
                "daily",
            ))
            .unwrap();
        permit.prepare_send(NOW).unwrap();
        permit.local = Local::Handed;
        permit
            .record_unknown(true, &json!({"product":1,"cost":"unconfirmed"}))
            .unwrap();
        assert_eq!(state(&journal), "attempted");
        assert_eq!(
            serde_json::to_value(&journal.readonly().unwrap()[0].resolutions[0]).unwrap()
                ["benefit_observed"],
            1
        );
        assert_eq!(
            journal.check_admission(Domain::Donation),
            Err(Error::Pending)
        );
        let db = Connection::open(&journal.path).unwrap();
        assert!(!Journal::exists(&db, "entries").unwrap());
    }
    #[test]
    fn proof_requires_exact_gross_cost_benefit_scope_ack_and_original_quote() {
        for (coin_before, coin_after) in [(19999, 0), (20000, 1), (20001, 0), (20000, 20000)] {
            let folder = tempfile::tempdir().unwrap();
            let journal = journal(&folder);
            let mut permit = journal.reserve(donate(NOW, "daily")).unwrap();
            permit.prepare_send(NOW).unwrap();
            let native = native(&mut permit, true);
            assert!(Confirmation::donation(
                permit.quote(),
                native,
                0,
                1,
                0,
                1,
                coin_before,
                coin_after
            )
            .is_err());
            assert_eq!(state(&journal), "attempted");
        }
        {
            let folder = tempfile::tempdir().unwrap();
            let journal = journal(&folder);
            let mut permit = journal.reserve(donate(NOW, "daily")).unwrap();
            permit.prepare_send(NOW).unwrap();
            let mut native = native(&mut permit, true);
            native.nonce = SessionNonce::generate();
            let foreign =
                Confirmation::donation(permit.quote(), native, 0, 1, 0, 1, 20000, 0).unwrap();
            assert_eq!(permit.confirm(foreign), Err(Error::Changed));
            assert_eq!(state(&journal), "attempted");
        }
        for changed in ["role", "guild", "day", "command", "quote"] {
            let folder = tempfile::tempdir().unwrap();
            let journal = journal(&folder);
            let mut permit = journal.reserve(donate(NOW, "original")).unwrap();
            permit.prepare_send(NOW).unwrap();
            let mut observed = native(&mut permit, true);
            match changed {
                "role" => observed.role.rid = 8,
                "guild" => observed.guild = Some(guild(10)),
                "day" => {
                    observed.day += 1;
                    observed.server_time += 86400;
                }
                "command" => observed.ack.command = 11080,
                _ => {}
            }
            let alternate = donate(NOW, "different-original-before");
            let supplied = if changed == "quote" {
                &alternate
            } else {
                permit.quote()
            };
            let proof = Confirmation::donation(supplied, observed, 0, 1, 0, 1, 20000, 0);
            if changed == "quote" {
                assert_eq!(permit.confirm(proof.unwrap()), Err(Error::Changed));
            } else {
                assert!(proof.is_err());
            }
            assert_eq!(state(&journal), "attempted");
        }
    }
    #[test]
    fn box_and_equipment_proofs_refuse_extra_claims_drift_and_partial_benefit() {
        for extra in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let journal = journal(&folder);
            let mut permit = journal
                .reserve(quote(
                    Action::DonationBox {
                        guild: guild(9),
                        box_id: 2,
                    },
                    NOW,
                    "boxes",
                ))
                .unwrap();
            permit.prepare_send(NOW).unwrap();
            let native = native(&mut permit, true);
            assert!(Confirmation::donation_box(
                permit.quote(),
                native,
                &[1],
                if extra { &[1, 2, 3] } else { &[2] },
                1,
                1
            )
            .is_err());
        }
        for amounts in [
            (1056, 0, 3, 0, 0, 0),
            (1056, 1, 3, 0, 0, 1),
            (1056, 0, 3, 1, 0, 1),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let journal = journal(&folder);
            let mut permit = journal
                .reserve(quote(
                    Action::EquipDaily {
                        root: EquipmentRoot::Root40102,
                    },
                    NOW,
                    "equip",
                ))
                .unwrap();
            permit.prepare_send(NOW).unwrap();
            let native = native(&mut permit, true);
            assert!(Confirmation::equipment(
                permit.quote(),
                native,
                amounts.0,
                amounts.1,
                amounts.2,
                amounts.3,
                amounts.4,
                amounts.5
            )
            .is_err());
        }
    }
    #[test]
    fn corrupt_or_substituted_economic_evidence_is_never_reset() {
        for changed in ["state", "before", "quote"] {
            let folder = tempfile::tempdir().unwrap();
            let journal = journal(&folder);
            drop(journal.reserve(donate(NOW, "original")).unwrap());
            let db = Connection::open(&journal.path).unwrap();
            let sql = match changed {
                "state" => "UPDATE economic_actions SET state='corrupt'",
                "before" => "UPDATE economic_actions SET before_json='{}'",
                _ => "UPDATE economic_actions SET quote_json='{}'",
            };
            db.execute(sql, []).unwrap();
            let before = std::fs::read(&journal.path).unwrap();
            assert!(journal.check_admission(Domain::Donation).is_err());
            assert!(journal.reserve(donate(NOW + 86400, "retry")).is_err());
            assert_eq!(std::fs::read(&journal.path).unwrap(), before);
        }
        let folder = tempfile::tempdir().unwrap();
        let journal = journal(&folder);
        std::fs::write(&journal.path, b"not a sqlite ledger").unwrap();
        let before = std::fs::read(&journal.path).unwrap();
        assert!(journal.reserve(donate(NOW, "daily")).is_err());
        assert_eq!(std::fs::read(&journal.path).unwrap(), before);
    }
    fn raw_rows(db: &Connection, table: &str) -> Vec<Vec<rusqlite::types::Value>> {
        let (sql, count): (&str, usize) = match table {
            "entries" => ("SELECT * FROM entries ORDER BY rowid", 10),
            "foreign" => (
                "SELECT * FROM economic_actions WHERE identity<>? ORDER BY rowid",
                18,
            ),
            "economic" => ("SELECT * FROM economic_actions ORDER BY rowid", 18),
            _ => panic!("raw fixture table"),
        };
        let mut statement = db.prepare(sql).unwrap();
        let mut rows = if table == "foreign" {
            statement.query([identity()]).unwrap()
        } else {
            statement.query([]).unwrap()
        };
        let mut values = vec![];
        while let Some(row) = rows.next().unwrap() {
            values.push((0..count).map(|index| row.get(index).unwrap()).collect());
        }
        values
    }
    fn corrupt_refused_without_rewriting(journal: &Journal) {
        let db = Connection::open(&journal.path).unwrap();
        let rows = raw_rows(&db, "economic");
        assert_eq!(rows.len(), 1);
        let original = std::fs::read(&journal.path).unwrap();
        assert_eq!(journal.records(&db).err(), Some(Error::Storage));
        assert_eq!(journal.readonly().err(), Some(Error::Storage));
        assert_eq!(journal.pending().err(), Some(Error::Storage));
        for domain in [Domain::Donation, Domain::EquipmentDaily] {
            assert_eq!(journal.check_admission(domain), Err(Error::Storage));
        }
        for next in [
            donate(NOW, "same-day-alias"),
            donate(NOW + 86400, "next-day-alias"),
            quote(
                Action::EquipDaily {
                    root: EquipmentRoot::Root40402,
                },
                NOW,
                "other-root",
            ),
        ] {
            assert_eq!(journal.reserve(next).err(), Some(Error::Storage));
            assert_eq!(raw_rows(&db, "economic"), rows);
            assert_eq!(std::fs::read(&journal.path).unwrap(), original);
        }
    }
    fn stored_evidence(journal: &Journal) -> (Value, Value) {
        let db = Connection::open(&journal.path).unwrap();
        let (proof, events): (String, String) = db
            .query_row(
                "SELECT after_json,resolution_json FROM economic_actions",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        (
            serde_json::from_str(&proof).unwrap(),
            serde_json::from_str(&events).unwrap(),
        )
    }
    fn replace_evidence(journal: &Journal, proof: &Value, events: &Value) {
        let db = Connection::open(&journal.path).unwrap();
        db.execute(
            "UPDATE economic_actions SET after_json=?,resolution_json=?",
            params![
                serde_json::to_string(proof).unwrap(),
                serde_json::to_string(events).unwrap()
            ],
        )
        .unwrap();
    }
    #[test]
    fn terminal_state_proof_resolution_and_quote_corruption_preserve_every_row_value() {
        for changed in [
            "not-sent-state",
            "rejected-state",
            "unknown-kind",
            "arbitrary-proof",
            "missing-proof",
            "missing-final",
            "wrong-final",
            "extra-final",
            "trailing-unknown",
            "action",
            "cost",
            "quote-binding",
            "role",
            "server",
            "guild",
            "day",
            "server-time",
            "sequence",
            "session",
            "ack-command",
            "ack-body",
            "ack-hash",
            "ack-data",
            "final-ack",
            "final-session",
            "final-binding",
            "benefit",
            "unknown-proof-field",
            "missing-native-guild",
            "unknown-event-schema",
        ] {
            let folder = tempfile::tempdir().unwrap();
            let journal = journal(&folder);
            let mut permit = journal.reserve(donate(NOW, "original")).unwrap();
            permit.prepare_send(NOW).unwrap();
            let proof = confirmation(&mut permit);
            permit.confirm(proof).unwrap();
            assert_eq!(journal.readonly().unwrap().len(), 1);
            assert_eq!(
                journal.reserve(donate(NOW, "positive-control")).err(),
                Some(Error::Confirmed)
            );
            let (mut proof, mut events) = stored_evidence(&journal);
            match changed {
                "not-sent-state" | "rejected-state" => {
                    let db = Connection::open(&journal.path).unwrap();
                    db.execute(
                        "UPDATE economic_actions SET state=?",
                        [if changed == "not-sent-state" {
                            "not_sent"
                        } else {
                            "rejected"
                        }],
                    )
                    .unwrap();
                }
                "missing-proof" => {
                    Connection::open(&journal.path)
                        .unwrap()
                        .execute("UPDATE economic_actions SET after_json=NULL", [])
                        .unwrap();
                }
                "unknown-kind" => proof["kind"] = json!("unrecognized-proof"),
                "arbitrary-proof" => proof = json!({"anything":true}),
                "missing-final" => events = json!([]),
                "wrong-final" => {
                    events[0]["resolution"] = json!("matched-negative-and-unchanged-state")
                }
                "extra-final" => {
                    let duplicate = events[0].clone();
                    events.as_array_mut().unwrap().push(duplicate);
                }
                "trailing-unknown" => events.as_array_mut().unwrap().push(json!({
                    "resolution":"unknown","binding":proof["binding"],"benefit_observed":1,
                    "businessConfirmed":false,"evidence":{"cost":"unknown"},
                })),
                "action" => proof["binding"]["action"] = json!({"EquipDaily":{"root":"Root40102"}}),
                "cost" => proof["binding"]["costs"] = json!([{"Coin":19999}]),
                "quote-binding" => proof["binding"]["quote_sha256"] = json!("c".repeat(64)),
                "role" => proof["native"]["role"]["rid"] = json!(8),
                "server" => proof["native"]["role"]["server"] = json!("ns_301"),
                "guild" => proof["native"]["guild"]["id"] = json!(10),
                "day" => proof["native"]["day"] = json!(permit.quote.day + 1),
                "server-time" => proof["native"]["server_time"] = json!(NOW - 1),
                "sequence" => {
                    proof["native"]["before_sequence"] = proof["native"]["ack"]["sequence"].clone()
                }
                "session" => proof["native"]["session_nonce_sha256"] = json!("invalid"),
                "ack-command" => proof["native"]["ack"]["command"] = json!(11080),
                "ack-body" => proof["native"]["ack"]["body"] = json!([]),
                "ack-hash" => proof["native"]["ack"]["body_sha256"] = json!("d".repeat(64)),
                "ack-data" => proof["native"]["ack"]["data"]["code"] = json!(0),
                "final-ack" => events[0]["ack"]["sequence"] = json!(21),
                "final-session" => events[0]["ack"]["session_nonce_sha256"] = json!("d".repeat(64)),
                "final-binding" => events[0]["binding"]["quote_sha256"] = json!("d".repeat(64)),
                "benefit" => proof["benefit"]["coinAfter"] = json!(1),
                "unknown-proof-field" => proof["injected"] = json!(true),
                "missing-native-guild" => {
                    proof["native"].as_object_mut().unwrap().remove("guild");
                }
                "unknown-event-schema" => events[0] = json!({"unexpected":true}),
                _ => unreachable!(),
            }
            if !matches!(
                changed,
                "not-sent-state" | "rejected-state" | "missing-proof"
            ) {
                replace_evidence(&journal, &proof, &events);
            }
            corrupt_refused_without_rewriting(&journal);
        }
    }
    #[test]
    fn rejection_live_unsent_and_equipment_proofs_are_validated_on_reopen() {
        for changed in [
            "rejected-state",
            "rejected-positive-ack",
            "rejected-drift",
            "live-reason",
            "live-final-reason",
            "live-binding",
            "equipment-material",
            "equipment-product",
            "equipment-root",
            "box-extra-claim",
            "box-wrong-id",
        ] {
            let folder = tempfile::tempdir().unwrap();
            let journal = journal(&folder);
            let action = if changed.starts_with("equipment") {
                Action::EquipDaily {
                    root: EquipmentRoot::Root40202,
                }
            } else if changed.starts_with("box") {
                Action::DonationBox {
                    guild: guild(9),
                    box_id: 2,
                }
            } else {
                Action::DonateCoin { guild: guild(9) }
            };
            let mut permit = journal.reserve(quote(action, NOW, "original")).unwrap();
            permit.prepare_send(NOW).unwrap();
            if changed.starts_with("rejected") {
                let native = native(&mut permit, false);
                let proof =
                    Rejection::unchanged(permit.quote(), native, &facts(), &facts()).unwrap();
                permit.reject(proof).unwrap();
            } else if changed.starts_with("live") {
                permit
                    .cancel_live_unsent(PrewireReason::ScopeChanged, &facts())
                    .unwrap();
            } else {
                let proof = confirmation(&mut permit);
                permit.confirm(proof).unwrap();
            }
            assert_eq!(journal.readonly().unwrap().len(), 1);
            let (mut proof, mut events) = stored_evidence(&journal);
            match changed {
                "rejected-state" => {
                    Connection::open(&journal.path)
                        .unwrap()
                        .execute("UPDATE economic_actions SET state='not_sent'", [])
                        .unwrap();
                }
                "rejected-positive-ack" => {
                    let reply = ack(&permit.quote.action, true, 20);
                    proof["native"]["ack"]["data"] = reply.data.unwrap();
                    proof["native"]["ack"]["body"] = json!(reply.body.as_ref());
                    proof["native"]["ack"]["body_sha256"] = json!(hash(&reply.body));
                    events[0]["ack"]["body_sha256"] = proof["native"]["ack"]["body_sha256"].clone();
                }
                "rejected-drift" => proof["unchanged"]["resources"]["coin"] = json!(1),
                "live-reason" => proof["reason"] = json!("UnknownReason"),
                "live-final-reason" => events[0]["reason"] = json!("Cancelled"),
                "live-binding" => proof["binding"]["costs"] = json!([]),
                "equipment-material" => proof["benefit"]["materialAfter"] = json!(1),
                "equipment-product" => proof["benefit"]["productAfter"] = json!(0),
                "equipment-root" => {
                    proof["binding"]["action"]["EquipDaily"]["root"] = json!("Root40302")
                }
                "box-extra-claim" => proof["benefit"]["claimedAfter"] = json!([1, 2]),
                "box-wrong-id" => proof["benefit"]["boxId"] = json!(3),
                _ => unreachable!(),
            }
            if changed != "rejected-state" {
                replace_evidence(&journal, &proof, &events);
            }
            corrupt_refused_without_rewriting(&journal);
        }
    }
    #[test]
    fn pending_unknown_audits_refuse_unknown_shapes_claims_and_quote_substitution() {
        for changed in [
            "variant",
            "arbitrary",
            "missing-binding",
            "binding",
            "benefit",
            "business-confirmed",
            "missing-evidence",
            "extra-field",
            "reserved-audit",
        ] {
            let folder = tempfile::tempdir().unwrap();
            let journal = journal(&folder);
            let mut permit = journal.reserve(donate(NOW, "original")).unwrap();
            permit.prepare_send(NOW).unwrap();
            permit.local = Local::Handed;
            permit
                .record_unknown(true, &json!({"cost":"unconfirmed"}))
                .unwrap();
            assert_eq!(
                journal.check_admission(Domain::Donation),
                Err(Error::Pending)
            );
            let db = Connection::open(&journal.path).unwrap();
            let raw: String = db
                .query_row("SELECT resolution_json FROM economic_actions", [], |row| {
                    row.get(0)
                })
                .unwrap();
            let mut events: Value = serde_json::from_str(&raw).unwrap();
            match changed {
                "variant" => events[0]["resolution"] = json!("unrecognized"),
                "arbitrary" => events[0] = json!({"arbitrary":true}),
                "missing-binding" => {
                    events[0].as_object_mut().unwrap().remove("binding");
                }
                "binding" => events[0]["binding"]["quote_sha256"] = json!("c".repeat(64)),
                "benefit" => events[0]["benefit_observed"] = json!(2),
                "business-confirmed" => events[0]["businessConfirmed"] = json!(true),
                "missing-evidence" => {
                    events[0].as_object_mut().unwrap().remove("evidence");
                }
                "extra-field" => events[0]["injected"] = json!(true),
                "reserved-audit" => {
                    db.execute("UPDATE economic_actions SET state='reserved'", [])
                        .unwrap();
                }
                _ => unreachable!(),
            }
            db.execute(
                "UPDATE economic_actions SET resolution_json=?",
                [serde_json::to_string(&events).unwrap()],
            )
            .unwrap();
            corrupt_refused_without_rewriting(&journal);
        }
    }
    #[test]
    fn typed_transport_not_sent_scope_and_outcome_must_survive_strict_reopen() {
        for changed in [
            "outcome",
            "cause",
            "scope-kind",
            "role",
            "day",
            "time",
            "role-hash",
            "session-pinned",
            "missing-nullable",
            "unknown-field",
            "binding",
            "final-kind",
        ] {
            let folder = tempfile::tempdir().unwrap();
            let journal = journal(&folder);
            let mut permit = journal.reserve(donate(NOW, "original")).unwrap();
            permit.prepare_send(NOW).unwrap();
            // Synthetic unit-only actor NotSent; the retained TCP group uses the real actor.
            permit.local = Local::Handed;
            let proof = TerminalProof::TransportNotSent {
                binding: ProofBinding::new(permit.quote()).unwrap(),
                outcome: NotSentOutcome::NotSent,
                cause: TransportCause::ScopeChanged,
                wire_scope: StoredWireScope {
                    kind: ScopeKind::Native,
                    rid: 7,
                    server: "ns_300".into(),
                    name: "Fixture".into(),
                    started_server_time: NOW,
                    service_day: permit.quote.day,
                    role_sequence: 10,
                    role_body_sha256: "a".repeat(64),
                    clock_sequence: 11,
                    server_time: NOW + 1,
                    activity_epoch: 0,
                    checked_elapsed_millis: 1,
                    remaining_millis: None,
                    session_pinned: true,
                },
            };
            permit.settle(State::Attempted, proof).unwrap();
            assert_eq!(journal.readonly().unwrap()[0].state, State::NotSent);
            assert_eq!(journal.check_admission(Domain::Donation), Ok(()));
            let (mut proof, mut events) = stored_evidence(&journal);
            match changed {
                "outcome" => proof["outcome"] = json!("UnknownWrite"),
                "cause" => proof["cause"] = json!("UnknownCause"),
                "scope-kind" => proof["wire_scope"]["kind"] = json!("frontend-scope"),
                "role" => proof["wire_scope"]["rid"] = json!(8),
                "day" => proof["wire_scope"]["serviceDay"] = json!(permit.quote.day + 1),
                "time" => proof["wire_scope"]["serverTime"] = json!(NOW - 1),
                "role-hash" => proof["wire_scope"]["roleBodySha256"] = json!("invalid"),
                "session-pinned" => proof["wire_scope"]["sessionPinned"] = json!(false),
                "missing-nullable" => {
                    proof["wire_scope"]
                        .as_object_mut()
                        .unwrap()
                        .remove("remainingMillis");
                }
                "unknown-field" => proof["wire_scope"]["injected"] = json!(true),
                "binding" => proof["binding"]["quote_sha256"] = json!("c".repeat(64)),
                "final-kind" => events[0]["resolution"] = json!("live-not-sent"),
                _ => unreachable!(),
            }
            replace_evidence(&journal, &proof, &events);
            corrupt_refused_without_rewriting(&journal);
        }
    }
    #[test]
    fn valid_unknown_prefix_can_settle_but_corrupt_earlier_audit_cannot_be_ignored() {
        let folder = tempfile::tempdir().unwrap();
        let journal = journal(&folder);
        let mut permit = journal.reserve(donate(NOW, "original")).unwrap();
        permit.prepare_send(NOW).unwrap();
        let native = native(&mut permit, true);
        permit
            .record_unknown(true, &json!({"cost":"not-yet-established"}))
            .unwrap();
        assert_eq!(
            journal.check_admission(Domain::Donation),
            Err(Error::Pending)
        );
        let proof = Confirmation::donation(permit.quote(), native, 0, 1, 0, 1, 20000, 0).unwrap();
        permit.confirm(proof).unwrap();
        let records = journal.readonly().unwrap();
        assert_eq!(records[0].state, State::Confirmed);
        assert_eq!(records[0].resolutions.len(), 2);
        assert_eq!(
            journal.reserve(donate(NOW, "alias")).err(),
            Some(Error::Confirmed)
        );
        let (proof, mut events) = stored_evidence(&journal);
        events[0]["binding"]["quote_sha256"] = json!("c".repeat(64));
        replace_evidence(&journal, &proof, &events);
        corrupt_refused_without_rewriting(&journal);
    }
    #[test]
    fn original_ten_column_diamond_entries_and_foreign_economic_bytes_remain_equal() {
        let folder = tempfile::tempdir().unwrap();
        let journal = journal(&folder);
        let db = Connection::open(&journal.path).unwrap();
        db.execute_batch(
            "CREATE TABLE entries (
            id TEXT PRIMARY KEY,identity TEXT NOT NULL,day INTEGER NOT NULL,
            category TEXT NOT NULL,reserved INTEGER NOT NULL,spent INTEGER,
            income INTEGER NOT NULL DEFAULT 0,state TEXT NOT NULL,
            created INTEGER NOT NULL,updated INTEGER NOT NULL);",
        )
        .unwrap();
        for (id, owner, state, spent) in [
            ("old-pending", identity(), "pending", None),
            ("old-accounted", identity(), "accounted", Some(50)),
            (
                "foreign",
                crate::spending::identity("other", "gjx", 8, "ns_301").unwrap(),
                "confirmed",
                Some(30),
            ),
        ] {
            db.execute(
                "INSERT INTO entries VALUES (?,?,?,?,?,?,?,?,?,?)",
                params![id, owner, 20999, "dispatch", 50, spent, 0, state, 12345, 12346],
            )
            .unwrap();
        }
        let legacy = raw_rows(&db, "entries");
        let columns = Journal::columns(&db, "entries").unwrap();
        let foreign = Journal::new(
            &journal.path,
            &crate::spending::identity("other", "gjx", 8, "ns_301").unwrap(),
        )
        .unwrap();
        drop(foreign.reserve(donate(NOW, "foreign-original")).unwrap());
        let original = raw_rows(&db, "foreign");
        let mut permit = journal.reserve(donate(NOW, "daily")).unwrap();
        permit.prepare_send(NOW).unwrap();
        let proof = confirmation(&mut permit);
        permit.confirm(proof).unwrap();
        assert_eq!(raw_rows(&db, "entries"), legacy);
        assert_eq!(Journal::columns(&db, "entries").unwrap(), columns);
        assert_eq!(raw_rows(&db, "foreign"), original);
        assert!(foreign.check_admission(Domain::Donation).is_err());
    }
    #[test]
    fn actual_sqlite_reserve_and_prepare_waits_keep_one_immutable_quote() {
        for prepared in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let journal = journal(&folder);
            let mut staged = if prepared {
                Some(journal.reserve(donate(NOW, "original")).unwrap())
            } else {
                None
            };
            if !prepared {
                journal.database(|_| Ok(())).unwrap();
            }
            let lock = Connection::open(&journal.path).unwrap();
            lock.execute_batch("BEGIN IMMEDIATE").unwrap();
            let (contended, ready) = mpsc::channel();
            let (done, finished) = mpsc::channel();
            let worker_journal = journal.clone();
            let worker = std::thread::spawn(move || {
                BUSY_OBSERVATION.with(|slot| {
                    *slot.borrow_mut() = Some(BusyObservation {
                        reached: contended,
                        first_busy: None,
                    });
                });
                let at = std::time::Instant::now();
                let mut permit = if let Some(permit) = staged.take() {
                    permit
                } else {
                    worker_journal.reserve(donate(NOW, "original")).unwrap()
                };
                if prepared {
                    permit.prepare_send(NOW).unwrap();
                }
                BUSY_OBSERVATION.with(|slot| {
                    slot.borrow_mut().take();
                });
                done.send(at.elapsed()).unwrap();
                permit
            });
            ready
                .recv_timeout(Duration::from_secs(2))
                .expect("SQLite must positively report actual BEGIN IMMEDIATE contention");
            std::thread::sleep(Duration::from_millis(150));
            assert!(matches!(
                finished.try_recv(),
                Err(mpsc::TryRecvError::Empty)
            ));
            let count:i64=lock.query_row(
                "SELECT COUNT(*) FROM economic_actions WHERE identity=? AND state IN ('reserved','attempted')",
                [identity()],|row|row.get(0)).unwrap();
            assert_eq!(count, i64::from(prepared));
            lock.execute_batch("COMMIT").unwrap();
            assert!(finished.recv().unwrap() >= Duration::from_millis(100));
            let mut permit = worker.join().unwrap();
            assert_eq!(
                permit.quote.encoded().unwrap(),
                donate(NOW, "original").encoded().unwrap()
            );
            assert_eq!(
                state(&journal),
                if prepared { "attempted" } else { "reserved" }
            );
            if !prepared {
                let pending = journal.pending().unwrap();
                assert_eq!(pending.len(), 1);
                assert_eq!(pending[0].state, "reserved");
            }
            permit
                .cancel_live_unsent(PrewireReason::ScopeChanged, &facts())
                .unwrap();
            assert!(journal.pending().unwrap().is_empty());
        }
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum WireCase {
        Success,
        Reject,
        ScopeBefore,
        ScopeQueued,
        CancelBefore,
        UnsentSaveFailure,
        Eof,
        CancelAfter,
        Timeout,
    }
    struct TcpRun {
        state: String,
        pending: bool,
        not_sent: bool,
        settled: bool,
        commands: Vec<u16>,
        queue_reached: bool,
    }
    fn role_value(codec: &Codec, rid: u32) -> Value {
        let mut value: Value = codec.schema.recv["10301"]
            .iter()
            .map(|field| {
                let value = match field.kind.as_str() {
                    "string" => json!(""),
                    "array" => json!([]),
                    _ => json!(0),
                };
                (field.name.clone(), value)
            })
            .collect();
        value["rid"] = json!(rid);
        value["srv_id"] = json!("ns_300");
        value["name"] = json!("Fixture");
        value["lev"] = json!(90);
        value
    }
    fn frame(codec: &Codec, command: u16, value: &Value) -> Vec<u8> {
        codec::frame(
            command,
            &codec::encode_fields(&codec.schema.recv[&command.to_string()], value, 0).unwrap(),
        )
        .unwrap()
    }
    async fn clock(session: &Session, codec: &Codec, cancel: &CancellationToken) -> Packet {
        session
            .request(
                codec,
                RequestSpec {
                    command: 1199,
                    expected: 1199,
                    effect: Effect::ReadOnly,
                    timeout: Duration::from_secs(6),
                },
                &json!({}),
                cancel,
            )
            .await
            .unwrap()
    }
    async fn tcp_case(action: Action, case: WireCase) -> TcpRun {
        let folder = tempfile::tempdir().unwrap();
        let journal = journal(&folder);
        let codec = Arc::new(Codec::new(crate::PROTOCOL).unwrap());
        let cancel = CancellationToken::new();
        let remote_cancel = cancel.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let expected = action.clone();
        let (queue_ready, ready) = tokio::sync::oneshot::channel();
        let (release, released) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            let at = std::time::Instant::now();
            let mut initialized = false;
            let mut signature = None;
            let mut index = 0u32;
            let mut commands = vec![];
            let mut queue_reached = false;
            let mut queue_ready = Some(queue_ready);
            let mut released = Some(released);
            while let Ok(size) = stream.read_u32().await {
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                let mut cursor = 0;
                let values = codec::decode_fields(
                    &codec.schema.send[&command.to_string()],
                    &bytes[2..],
                    &mut cursor,
                    0,
                )
                .unwrap();
                assert_eq!(cursor, bytes.len() - 2);
                if command == 1197 {
                    index += 1;
                    assert_eq!(values["idx"], index);
                    assert!(signature.replace(values).is_none());
                    continue;
                }
                let signed = signature
                    .take()
                    .expect("every economic fixture request is signed");
                assert_eq!(
                    signed,
                    crate::transport::signing_fields(
                        command,
                        index,
                        signed["time"].as_u64().unwrap() as u32
                    )
                );
                commands.push(command);
                if !initialized {
                    stream
                        .write_all(&frame(&codec, 10301, &role_value(&codec, 7)))
                        .await
                        .unwrap();
                    initialized = true;
                }
                if command == 1199 {
                    stream
                        .write_all(&frame(
                            &codec,
                            1199,
                            &json!({
                                "time":NOW as u32+at.elapsed().as_secs() as u32,
                            }),
                        ))
                        .await
                        .unwrap();
                } else if command == 10905 {
                    assert!(matches!(
                        case,
                        WireCase::ScopeBefore | WireCase::ScopeQueued
                    ));
                    queue_reached = true;
                    if case == WireCase::ScopeQueued {
                        queue_ready.take().unwrap().send(()).unwrap();
                        released.take().unwrap().await.unwrap();
                    }
                    let mut output = frame(&codec, 10905, &json!({"world_lev":90}));
                    output.extend(frame(&codec, 10301, &role_value(&codec, 8)));
                    stream.write_all(&output).await.unwrap();
                } else {
                    assert_eq!(command, expected.command());
                    assert_eq!(values, expected.values());
                    assert_eq!(
                        commands
                            .iter()
                            .filter(|command| **command == expected.command())
                            .count(),
                        1
                    );
                    if case == WireCase::Eof {
                        break;
                    }
                    if case == WireCase::CancelAfter {
                        remote_cancel.cancel();
                    }
                    if matches!(case, WireCase::CancelAfter | WireCase::Timeout) {
                        assert!(stream.read_u8().await.is_err());
                        break;
                    }
                    let ack = ack(&expected, case != WireCase::Reject, 1);
                    stream
                        .write_all(&codec::frame(command, &ack.body).unwrap())
                        .await
                        .unwrap();
                }
            }
            assert!(signature.is_none(), "no orphan economic gameplay signature");
            (commands, queue_reached)
        });
        let session = Arc::new(
            Session::connect(address, codec.clone(), &cancel)
                .await
                .unwrap(),
        );
        let first = clock(&session, &codec, &cancel).await;
        let scope = RunScope::new(
            &session,
            &role(),
            first.data.as_ref().unwrap()["time"].as_i64().unwrap(),
        )
        .unwrap();
        let mut permit = journal.reserve(quote(action, NOW, "tcp-original")).unwrap();
        let original = permit.quote_json.clone();
        permit.prepare_send(NOW).unwrap();
        if case == WireCase::UnsentSaveFailure {
            trigger(&journal, "not_sent");
        }
        clock(&session, &codec, &cancel).await;
        let guard = scope
            .prepare(&session, &Constraints::role_day(), &cancel)
            .await
            .unwrap();
        let boundary = guard.evidence()["clockSequence"].as_u64().unwrap();
        let mut read = None;
        if matches!(case, WireCase::ScopeBefore | WireCase::ScopeQueued) {
            let connection = session.clone();
            let query_codec = codec.clone();
            let query_cancel = cancel.clone();
            read = Some(tokio::spawn(async move {
                connection
                    .request(
                        &query_codec,
                        RequestSpec {
                            command: 10905,
                            expected: 10905,
                            effect: Effect::ReadOnly,
                            timeout: Duration::from_secs(6),
                        },
                        &json!({}),
                        &query_cancel,
                    )
                    .await
                    .unwrap()
            }));
            if case == WireCase::ScopeBefore {
                read.take().unwrap().await.unwrap();
            } else {
                ready.await.unwrap();
            }
        }
        if matches!(case, WireCase::CancelBefore | WireCase::UnsentSaveFailure) {
            cancel.cancel();
        }
        let result = if case == WireCase::ScopeQueued {
            let sent = permit.send_prepared_guarded(&session, &guard, &cancel);
            tokio::pin!(sent);
            // First poll enqueues the guarded request behind the held real10905.
            tokio::select! {
                biased;
                result=&mut sent=>panic!("held actor completed economic handoff early: {result:?}"),
                _=tokio::task::yield_now()=>{},
            }
            release.send(()).unwrap();
            sent.await
        } else {
            permit
                .send_prepared_guarded(&session, &guard, &cancel)
                .await
        };
        if let Some(read) = read {
            read.await.unwrap();
        }
        let (not_sent, settled) = match result {
            Ok(response) => {
                assert!(matches!(case, WireCase::Success | WireCase::Reject));
                let reused = permit
                    .send_prepared_guarded(&session, &guard, &cancel)
                    .await
                    .unwrap_err();
                assert!(!reused.not_sent);
                let after = clock(&session, &codec, &cancel).await;
                let observed_time = after.data.as_ref().unwrap()["time"].as_i64().unwrap();
                let proof = NativeProof::new(
                    &session,
                    &role(),
                    permit.quote.action.guild().cloned(),
                    observed_time,
                    boundary,
                    &response,
                    after.sequence,
                    &facts(),
                )
                .unwrap();
                let mut forged = response.clone();
                forged.data = Some(json!({"code":1,"msg":"forged"}));
                assert!(NativeProof::new(
                    &session,
                    &role(),
                    permit.quote.action.guild().cloned(),
                    observed_time,
                    boundary,
                    &forged,
                    after.sequence,
                    &facts()
                )
                .is_err());
                if case == WireCase::Reject {
                    let rejection =
                        Rejection::unchanged(permit.quote(), proof, &facts(), &facts()).unwrap();
                    permit.reject(rejection).unwrap();
                } else {
                    let confirmation = match permit.quote.action {
                        Action::DonateCoin { .. } => {
                            Confirmation::donation(permit.quote(), proof, 0, 1, 0, 1, 20000, 0)
                        }
                        Action::DonationBox { box_id, .. } => {
                            Confirmation::donation_box(permit.quote(), proof, &[], &[box_id], 1, 1)
                        }
                        Action::EquipDaily { .. } => {
                            Confirmation::equipment(permit.quote(), proof, 1056, 0, 3, 0, 0, 1)
                        }
                    }
                    .unwrap();
                    permit.confirm(confirmation).unwrap();
                }
                (false, true)
            }
            Err(error) => {
                let prewire = matches!(
                    case,
                    WireCase::ScopeBefore
                        | WireCase::ScopeQueued
                        | WireCase::CancelBefore
                        | WireCase::UnsentSaveFailure
                );
                assert_eq!(error.not_sent, prewire, "{case:?}: {}", error.detail);
                if !prewire {
                    permit
                        .record_unknown(false, &json!({"transport":"unknown"}))
                        .unwrap();
                }
                (error.not_sent, error.receipt_settled)
            }
        };
        session.close().await;
        let (commands, queue_reached) = server.await.unwrap();
        let records = journal.readonly().unwrap();
        assert_eq!(records[0].quote_json, original);
        let pending = Journal::new(&journal.path, &identity())
            .unwrap()
            .check_admission(Domain::EquipmentDaily)
            == Err(Error::Pending);
        TcpRun {
            state: state(&journal),
            pending,
            not_sent,
            settled,
            commands,
            queue_reached,
        }
    }
    #[tokio::test]
    async fn signed_tcp_handoff_uses_only_exact_fixed_bodies_and_one_actual_ack() {
        for action in [
            Action::DonateCoin { guild: guild(9) },
            Action::DonationBox {
                guild: guild(9),
                box_id: 2,
            },
            Action::EquipDaily {
                root: EquipmentRoot::Root40102,
            },
            Action::EquipDaily {
                root: EquipmentRoot::Root40202,
            },
            Action::EquipDaily {
                root: EquipmentRoot::Root40302,
            },
            Action::EquipDaily {
                root: EquipmentRoot::Root40402,
            },
        ] {
            let command = action.command();
            let run = tcp_case(action, WireCase::Success).await;
            assert_eq!(run.state, "confirmed");
            assert!(!run.pending);
            assert!(run.settled);
            assert_eq!(run.commands.iter().filter(|id| **id == command).count(), 1);
            assert!(run
                .commands
                .iter()
                .all(|id| [1199, 13524, 13574, 11080].contains(id)));
        }
    }
    #[tokio::test]
    async fn typed_unsent_at_real_actor_queue_and_cancellation_keeps_exact_save_outcome() {
        for case in [
            WireCase::ScopeBefore,
            WireCase::ScopeQueued,
            WireCase::CancelBefore,
            WireCase::UnsentSaveFailure,
        ] {
            let run = tcp_case(Action::DonateCoin { guild: guild(9) }, case).await;
            assert!(run.not_sent);
            assert!(!run.commands.contains(&13524));
            if matches!(case, WireCase::ScopeBefore | WireCase::ScopeQueued) {
                assert!(run.queue_reached);
            }
            assert_eq!(
                run.state,
                if case == WireCase::UnsentSaveFailure {
                    "attempted"
                } else {
                    "not_sent"
                }
            );
            assert_eq!(run.pending, case == WireCase::UnsentSaveFailure);
            assert_eq!(run.settled, case != WireCase::UnsentSaveFailure);
        }
    }
    #[tokio::test]
    async fn matching_negative_ack_needs_independent_unchanged_proof_before_rejection() {
        let run = tcp_case(Action::DonateCoin { guild: guild(9) }, WireCase::Reject).await;
        assert_eq!(run.state, "rejected");
        assert!(!run.pending);
        assert_eq!(run.commands.iter().filter(|id| **id == 13524).count(), 1);
    }
    #[tokio::test]
    async fn eof_timeout_and_after_wire_cancellation_stay_unknown_without_replay() {
        for case in [WireCase::Eof, WireCase::CancelAfter, WireCase::Timeout] {
            let run = tcp_case(
                Action::EquipDaily {
                    root: EquipmentRoot::Root40102,
                },
                case,
            )
            .await;
            assert_eq!(run.state, "attempted", "{case:?}");
            assert!(run.pending);
            assert!(!run.not_sent);
            assert!(!run.settled);
            assert_eq!(run.commands.iter().filter(|id| **id == 11080).count(), 1);
        }
    }
    #[cfg(windows)]
    #[test]
    fn redirected_ledger_parent_and_sidecars_cannot_touch_original_storage() {
        use std::os::windows::process::CommandExt;
        let folder = tempfile::tempdir().unwrap();
        let original = folder.path().join("original");
        let redirected = folder.path().join("redirected");
        std::fs::create_dir(&original).unwrap();
        let path = original.join("diamond_spending.sqlite3");
        let journal = Journal::new(&path, &identity()).unwrap();
        drop(journal.reserve(donate(NOW, "original")).unwrap());
        let before = std::fs::read(&path).unwrap();
        let output = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/j"])
            .arg(&redirected)
            .arg(&original)
            .creation_flags(0x08000000)
            .output()
            .unwrap();
        assert!(output.status.success(), "temporary junction setup failed");
        let via = Journal::new(&redirected.join("diamond_spending.sqlite3"), &identity()).unwrap();
        assert_eq!(via.check_admission(Domain::Donation), Err(Error::Storage));
        assert!(via.reserve(donate(NOW, "retry")).is_err());
        let missing = Journal::new(
            &redirected.join("missing").join("diamond_spending.sqlite3"),
            &identity(),
        )
        .unwrap();
        assert!(missing.check_admission(Domain::EquipmentDaily).is_err());
        assert!(!original.join("missing").exists());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let target = folder.path().join("sidecar-target");
        std::fs::create_dir(&target).unwrap();
        for suffix in ["-journal", "-wal", "-shm"] {
            let mut name = path.as_os_str().to_owned();
            name.push(suffix);
            let sidecar = PathBuf::from(name);
            let output = std::process::Command::new("cmd.exe")
                .args(["/d", "/c", "mklink", "/j"])
                .arg(&sidecar)
                .arg(&target)
                .creation_flags(0x08000000)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "temporary sidecar junction setup failed"
            );
            assert_eq!(
                journal.check_admission(Domain::Donation),
                Err(Error::Storage)
            );
            assert!(journal.reserve(donate(NOW, "sidecar")).is_err());
            std::fs::remove_dir(&sidecar).unwrap();
        }
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

// Include at economic module scope; the original 28 test groups stay unchanged.

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DonationBinding {
    quote_sha256: String,
    action: Action,
    costs: Vec<Cost>,
    role: RoleKey,
    server_time: i64,
    day: i64,
}

impl DonationBinding {
    fn from_quote(quote: &Quote) -> Result<Self, Error> {
        quote.validate()?;
        if !matches!(
            quote.action,
            Action::DonateCoin { .. } | Action::DonationBox { .. }
        ) {
            return Err(Error::Invalid);
        }
        Ok(Self {
            quote_sha256: quote.digest()?,
            action: quote.action.clone(),
            costs: quote.action.costs(),
            role: quote.role.clone(),
            server_time: quote.server_time,
            day: quote.day,
        })
    }
    pub(crate) fn action(&self) -> &Action {
        &self.action
    }
    pub(crate) fn check_quote(&self, quote: &Quote) -> Result<(), Error> {
        if *self != Self::from_quote(quote)? {
            return Err(Error::Changed);
        }
        Ok(())
    }
    pub(crate) fn check_start(&self, started: i64) -> Result<(), Error> {
        if started > self.server_time || crate::spending::server_day(started).ok() != Some(self.day)
        {
            return Err(Error::Changed);
        }
        Ok(())
    }
    pub(crate) fn check_native(&self, guard: &SendGuard) -> Result<(), Error> {
        if guard.service_day() != self.day
            || guard.server_time() < self.server_time
            || !self.role.matches_guard(guard)
        {
            return Err(Error::Changed);
        }
        Ok(())
    }
}

impl Quote {
    pub(crate) fn donation_binding(
        &self,
        planned: &crate::donation::PlannedAction,
    ) -> Result<DonationBinding, Error> {
        let selected = Role {
            rid: self.role.rid,
            server_id: self.role.server.clone(),
            name: self.role.name.clone(),
            level: 0,
        };
        let original = planned
            .quote(
                &selected,
                self.server_time,
                self.revisions.settings.as_deref(),
                self.revisions.policy.as_deref(),
            )
            .map_err(|_| Error::Changed)?;
        if original.encoded()? != self.encoded()? {
            return Err(Error::Changed);
        }
        DonationBinding::from_quote(self)
    }
}

// This non-cloneable token is constructed only by the same live prepared permit.
pub(crate) struct DonationHandoff {
    guard: crate::donation::send::DonationSendGuard,
}
impl DonationHandoff {
    pub(crate) fn guard(&self) -> &crate::donation::send::DonationSendGuard {
        &self.guard
    }
}

impl Permit {
    pub(crate) async fn send_prepared_donation(
        &mut self,
        session: &Session,
        guard: &crate::donation::send::DonationSendGuard,
        cancel: &CancellationToken,
    ) -> Result<Packet, SendError> {
        if self.local != Local::Prepared {
            return Err(SendError {
                detail: Error::Changed.to_string(),
                not_sent: false,
                receipt_settled: false,
            });
        }
        if guard.check_quote(&self.quote).is_err()
            || guard.native_guard().service_day() != self.quote.day
            || guard.native_guard().server_time() < self.quote.server_time
            || !self.quote.role.matches_guard(guard.native_guard())
        {
            return Err(self.unsent_error(PrewireReason::ScopeChanged, Error::Changed.to_string()));
        }
        if let Err(error) = self
            .journal
            .database(|db| self.original(db, State::Attempted).map(|_| ()))
        {
            return Err(self.unsent_error(PrewireReason::ScopeChanged, error.to_string()));
        }
        self.local = Local::Handed;
        let handoff = DonationHandoff {
            guard: guard.clone(),
        };
        let result = session.request_donation_guarded(handoff, cancel).await;
        match result {
            Ok(packet) => {
                self.received_ack = Some(AckStamp {
                    nonce: session.scope_nonce(),
                    sequence: packet.sequence,
                    command: packet.command,
                    body_sha256: hash(&packet.body),
                });
                Ok(packet)
            }
            Err(error) => {
                let not_sent = error.outcome == Outcome::NotSent;
                let mut detail = error.to_string();
                let mut receipt_settled = false;
                if not_sent {
                    let saved = (|| {
                        let proof = TerminalProof::TransportNotSent {
                            binding: ProofBinding::new(&self.quote)?,
                            outcome: NotSentOutcome::NotSent,
                            cause: error.cause.into(),
                            wire_scope: serde_json::from_value(guard.native_guard().evidence())
                                .map_err(|_| Error::Proof)?,
                        };
                        self.settle(State::Attempted, proof)
                    })();
                    receipt_settled = saved.is_ok();
                    if let Err(saved) = saved {
                        detail.push_str(&format!("; not-sent save failed: {saved}"));
                    }
                }
                Err(SendError {
                    detail,
                    not_sent,
                    receipt_settled,
                })
            }
        }
    }
}

#[cfg(test)]
#[path = "legacy_tower_guard_tests.rs"]
mod legacy_tower_guard_tests;

#[path = "economic_tower.rs"]
pub(crate) mod tower;

#[cfg(test)]
#[path = "economic_spending_path_tests.rs"]
mod spending_path_tests;

#[path = "economic_quickbattle.rs"]
pub(crate) mod quickbattle;

#[path = "economic_pass.rs"]
pub(crate) mod battlepass;

#[path = "economic_stonedun.rs"]
pub(crate) mod stonedun;

#[path="economic_daily_terminal.rs"]
mod daily_complete;
pub(crate) use daily_complete::DailyEconomicTerminal;

/// Test-only read inspection of the real reserve/handed/wire foreign checks.
/// It accepts no DTO proof and grants no sender, permit or state transition.
#[cfg(all(test,windows))]
pub(crate) fn assert_combination_pending_original(path:&std::path::Path,rid:u32,server:&str,blocked:bool){
    let identity=crate::spending::identity("combination-alias","other",rid,server).unwrap();
    let journal=Journal::for_role(path,&identity,rid,server).unwrap();journal.checked_paths().unwrap();
    let mut db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let tx=db.transaction_with_behavior(TransactionBehavior::Deferred).unwrap();let owner=journal.role_owner.as_ref().unwrap();
    let checks=[
        ("arena reserve",arena235::check_role_pending(&tx,owner).and_then(|()|recruit::foreign_arena235(&tx,&journal))),
        ("pyramid reserve",arena235::check_role_pending(&tx,owner).and_then(|()|recruit::foreign_arena235(&tx,&journal))),
        ("story handed",arena235::check_non_story_sweep_role_pending(&tx,owner).and_then(|()|recruit::foreign_arena235(&tx,&journal))),
        ("gift handed",arena235::check_non_usegift_role_pending(&tx,owner).and_then(|()|recruit::foreign_arena235(&tx,&journal))),
        ("guildboss",recruit::foreign_guildboss(&tx,&journal,None,1)),
        ("guildbox",recruit::foreign_guildbox(&tx,&journal,None)),
        ("element",recruit::foreign_element(&tx,&journal,None,1)),
        ("heaven",recruit::foreign_heaven(&tx,&journal,None,1)),
        ("role",arena235::check_role_pending(&tx,owner)),
    ];
    for(name,result)in checks{if blocked{assert_eq!(result,Err(Error::Pending),"{name}");}else{assert!(result.is_ok(),"{name}: {result:?}");}}
    tx.rollback().unwrap();journal.checked_paths().unwrap();
}

#[cfg(all(test,windows))]
#[path="blackshop_helper_sql_observer.rs"]
pub(crate) mod blackshop_helper_sql_observer;
#[path="guildsecret_journal.rs"]
pub(crate) mod guildsecret;

#[cfg(all(test,windows))]
#[path="guildsecret_helper_sql_observer.rs"]
pub(crate) mod guildsecret_helper_sql_observer;

#[path="interstellar_journal.rs"]pub(crate) mod interstellar;
#[cfg(all(test,windows))]
#[path="interstellar_sql_observer.rs"]pub(crate) mod interstellar_sql_observer;

#[path="crossarena_journal.rs"]pub(crate) mod crossarena;
#[path="labyrinth_journal.rs"]pub(crate) mod labyrinth;

#[cfg(all(test,windows))]
#[path="labyrinth_sql_observer.rs"]pub(crate) mod labyrinth_sql_observer;
#[path="crossladder_journal.rs"]pub(crate) mod crossladder;

#[path="trial_training_journal.rs"]pub(crate) mod trial_training;

#[path="stargod_draw_journal.rs"]pub(crate) mod stargod_draw;
#[path="shop_purchase_journal.rs"]pub(crate) mod shop_purchase;

#[path="arena_team_journal.rs"]pub(crate) mod arena_team;
#[path="practise_primus_journal.rs"]pub(crate) mod practise_primus;

#[path="economic_pure_proof_cache.rs"]mod pure_proof_cache;

#[path="gemrealm_journal.rs"]pub(crate) mod gemrealm;
#[path="elitematch_journal.rs"]pub(crate) mod elitematch;

#[path="home_progression_journal.rs"]pub(crate) mod home_progression;
#[path="additional_play_journal.rs"]pub(crate) mod additional_play;

#[path="guild_modes_journal.rs"]pub(crate) mod guild_modes;

pub(crate) fn validate_transfer_database(db:&Connection,identities:&[String])->Result<(),String>{
    (||->Result<(),Error>{recruit::validate_transfer_entries(db)?;arena235::validate_transfer(db)?;guildboss::validate_transfer(db)?;usegift::validate_transfer(db)?;helper::validate_transfer(db)?;heaven::validate_transfer(db)?;bossrealm::validate_transfer(db)?;endless2::validate_transfer(db)?;guildbox::validate_transfer(db)?;element::validate_transfer(db)?;story_sweep::validate_transfer(db)?;pyramid::validate_transfer(db)?;blackshop::validate_transfer(db)?;guildsecret::validate_transfer(db)?;interstellar::validate_transfer(db)?;labyrinth::validate_transfer(db)?;crossarena::validate_transfer(db)?;crossladder::validate_transfer(db)?;elitematch::validate_transfer(db)?;gemrealm::validate_transfer(db)?;trial_training::validate_transfer(db)?;practise_primus::validate_transfer(db)?;stargod_draw::validate_transfer(db)?;shop_purchase::validate_transfer(db)?;arena_team::validate_transfer(db)?;home_progression::validate_transfer(db)?;additional_play::validate_transfer(db)?;guild_modes::validate_transfer(db)?;recruit::validate_transfer(db)?;stonedun::validate_transfer(db)?;
        for identity in identities{
            if Journal::exists(db,"economic_actions")?{Journal::records_in(db,identity)?;}
            for (table,check) in [("tower_first_buys",tower::validate_storage as fn(&Connection,&str)->Result<bool,Error>),("tower_sweeps",tower::validate_storage),("quickbattle_actions",quickbattle::validate_storage),("battlepass_runs",battlepass::validate_storage),("equipment_daily_selected_v1",equipment_daily_selected::validate_storage)]{
                if Journal::exists(db,table)?{check(db,identity)?;}
            }
        }Ok(())
    })().map_err(|e|e.to_string())
}

#[path="economic_donation_readback.rs"] mod donation_readback;
