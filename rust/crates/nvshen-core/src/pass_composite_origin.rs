//! Versioned persisted selection data. No constructor here returns live authority.
use super::{encode, hash, invalid, option_value, Frame, Intent, StoredTarget};
use crate::{battlepass, codec::Codec, festivalclaim::{Catalog, Options, Phase, Route, Stage},
    login::{gateway::Role, service::festivalclaim_scope::StageScope}, transport::Packet};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub(crate) const KIND: &str = "festivalclaim-pass-origin-v1";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct PhaseSelection {
    phase: u8,
    selected_at: Option<u32>,
    catalog: Option<Frame>,
    overview: Option<Frame>,
}
impl PhaseSelection {
    pub(crate) fn skipped(phase: u8) -> Self {
        Self { phase, selected_at: None, catalog: None, overview: None }
    }
    pub(crate) fn capture(phase: u8, at: u32, catalog: Option<&Packet>, overview: Option<&Packet>)
        -> Result<Self, String>
    {
        let codec = Codec::bundled().map_err(|_| invalid())?;
        Ok(Self { phase, selected_at: Some(at),
            catalog: catalog.map(|p| Frame::capture(codec, p)).transpose()?,
            overview: overview.map(|p| Frame::capture(codec, p)).transpose()?,
        })
    }
    fn replay(&self, options: &Options) -> Result<Vec<Stage>, String> {
        let enabled = match self.phase { 0 => options.festival, 1 => options.holiday,
            2 => options.hook, _ => return Err(invalid()) };
        let Some(at) = self.selected_at else {
            return if !enabled && self.catalog.is_none() && self.overview.is_none() {
                Ok(Vec::new())
            } else { Err(invalid()) };
        };
        if !enabled { return Err(invalid()); }
        crate::spending::server_day(i64::from(at)).map_err(|_| invalid())?;
        let codec = Codec::bundled().map_err(|_| invalid())?;
        let catalog = self.catalog.as_ref().map(|frame| {
            frame.validate(codec)?;
            if frame.command != 16601 { return Err(invalid()); }
            Catalog::parse(&frame.data)
        }).transpose()?;
        if let Some(frame) = &self.overview {
            frame.validate(codec)?;
            if frame.command != 16602 || self.catalog.as_ref()
                .is_none_or(|catalog| catalog.sequence >= frame.sequence)
            { return Err(invalid()); }
        }
        crate::festivalclaim::Rules::bundled()?.stages(
            &options.phase(self.phase)?, catalog.as_ref(), self.overview.as_ref().map(|p| &p.data),
        )
    }
    fn last_sequence(&self) -> u64 {
        self.catalog.iter().chain(self.overview.iter()).map(|p| p.sequence).max().unwrap_or(0)
    }
}

// The login Role consumes srv_id/lev but serializes serverId/level.
// Durable data must replay exactly the existing serialized shape instead of
// asking the native-protocol decoder to read its own different output keys.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredRole {
    rid: u32,
    server_id: String,
    name: String,
    level: u16,
}
impl From<Role> for StoredRole {
    fn from(role: Role) -> Self {
        Self { rid: role.rid, server_id: role.server_id, name: role.name, level: role.level }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Body {
    source: Value,
    account: String,
    channel: String,
    role: StoredRole,
    identity: String,
    nonce_sha256: String,
    stage: Stage,
    ordinal: usize,
    phases: Vec<PhaseSelection>,
    catalog_epoch: u64,
    stage_day: i64,
    stage_expiry: Option<u32>,
    options: Value,
    grants_wire: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Origin {
    kind: String,
    schema: u8,
    body: Body,
    body_sha256: String,
}

fn body_hash(body: &Body) -> Result<String, String> {
    let value = serde_json::to_value(body).map_err(|_| invalid())?;
    Ok(hash(encode(&value)?.as_bytes()))
}

impl Origin {
    fn replay(&self) -> Result<battlepass::Options, String> {
        if self.kind != KIND || self.schema != 1 || self.body_sha256 != body_hash(&self.body)? {
            return Err(invalid());
        }
        let body = &self.body;
        let source = crate::settings::festivalclaim::pass_receipt_source::replay(&body.source)?;
        let options = Options::from_source(&source)?;
        if body.grants_wire || !options.holiday || body.phases.len() != 2
            || body.phases[0].phase != 0 || body.phases[1].phase != 1
            || body.stage.route != Route::BattlePass || body.stage.phase != Phase::Single
            || body.stage.child != json!({"claim":true,"unlock_profitable":false,"max_claim":50,"dry_run":options.dry})
            || crate::spending::identity(&body.account, &body.channel, body.role.rid, &body.role.server_id)
                .map_err(|_| invalid())? != body.identity
            || body.role.name.trim().is_empty() || body.role.name.len() > 512
            || body.role.name.chars().any(char::is_control)
        { return Err(invalid()); }
        let mut stages = Vec::new();
        let mut previous = 0;
        for phase in &body.phases {
            if phase.catalog.as_ref().is_some_and(|p| p.sequence <= previous) { return Err(invalid()); }
            stages.extend(phase.replay(&options)?);
            previous = previous.max(phase.last_sequence());
        }
        if stages.get(body.ordinal) != Some(&body.stage) { return Err(invalid()); }
        let phase = &body.phases[1];
        let at = phase.selected_at.ok_or_else(invalid)?;
        let event = body.stage.event.as_ref().ok_or_else(invalid)?;
        let mut expected_expiry = (event.remain > 0).then(|| at.checked_add(event.remain)
            .ok_or_else(invalid)).transpose()?;
        if let Some(group) = &options.activity_group {
            expected_expiry = expected_expiry.into_iter().chain(group.expiry()?).min();
        }
        if event.bid != 993059 || event.cli != 544
            || expected_expiry != body.stage_expiry
        { return Err(invalid()); }
        let parsed = battlepass::Options::parse(Some(&body.stage.child))?;
        if option_value(&parsed) != body.options { return Err(invalid()); }
        Ok(parsed)
    }
}

#[derive(Clone)]
pub(crate) struct CapturedOrigin {
    scope: StageScope,
    value: Value,
}
impl CapturedOrigin {
    pub(crate) fn evidence(&self) -> Value { self.value.clone() }
    pub(crate) fn require_scope(&self, scope: &StageScope) -> Result<(), String> {
        if !self.scope.same(scope) { return Err(invalid()); }
        Ok(())
    }
}

pub(crate) fn capture(scope: &StageScope) -> Result<CapturedOrigin, String> {
    scope.current_owner()?;
    let (account, channel, role, ordinal) = scope.receipt_origin_identity()?;
    let (source, phases, catalog_epoch, stage_day, stage_expiry) = scope.pass_receipt_inputs()?;
    let parsed = battlepass::Options::parse(Some(&scope.stage().child))?;
    let body = Body { source, account, channel, role: role.into(), ordinal,
        identity: scope.identity()?, nonce_sha256: hash(format!("{:?}", scope.nonce()).as_bytes()),
        stage: scope.stage().clone(), phases,
        catalog_epoch, stage_day, stage_expiry, options: option_value(&parsed), grants_wire: false,
    };
    let value = Origin { kind: KIND.into(), schema: 1,
        body_sha256: body_hash(&body)?, body,
    };
    value.replay()?;
    let value = serde_json::to_value(value).map_err(|_| invalid())?;
    scope.current_owner()?;
    Ok(CapturedOrigin { scope: scope.clone(), value })
}

/// Durable validation never reconstructs StageScope, NativeTarget or a permit.
pub(crate) fn for_target(raw: &Value, target: &StoredTarget) -> Result<battlepass::Options, String> {
    let value: Origin = super::origin_refusal_r3!("composite.decode",serde_json::from_value(raw.clone()).map_err(|_| invalid()))?;
    if encode(&serde_json::to_value(&value).map_err(|_| invalid())?)? != encode(raw)? { return super::origin_refusal_r3!("composite.canonical-roundtrip",Err(invalid())); }
    let options = super::origin_refusal_r3!("composite.replay",value.replay())?;
    let body = &value.body;
    let legacy = &target.origin["original"]["legacy"];
    if super::origin_refusal_r3!("composite.preview" => options.preview()) || super::origin_refusal_r3!("composite.identity" => body.identity != target.identity) || super::origin_refusal_r3!("composite.nonce" => body.nonce_sha256 != target.before.nonce_sha256)
        || super::origin_refusal_r3!("composite.rid" => body.role.rid != target.rid)
        || super::origin_refusal_r3!("composite.server" => body.role.server_id != target.server) || super::origin_refusal_r3!("composite.name" => body.role.name != target.name)
        || super::origin_refusal_r3!("composite.day" => body.stage_day != target.day) || super::origin_refusal_r3!("composite.options" => body.options != target.options)
        || super::origin_refusal_r3!("composite.catalog-epoch" => body.catalog_epoch != target.origin["scope"]["activityEpoch"].as_u64().ok_or_else(invalid)?)
        || super::origin_refusal_r3!("composite.query" => target.query != 29331) || super::origin_refusal_r3!("composite.claim-intent" => !matches!(&target.intent, Intent::Claim(_)))
        || super::origin_refusal_r3!("composite.cost" => target.recipe.cost != 0) || super::origin_refusal_r3!("composite.policy" => target.policy.is_some())
        || super::origin_refusal_r3!("composite.legacy-entry" => legacy["entry"] != "actclaim-native-holiday")
        || super::origin_refusal_r3!("composite.phase-before-state" => body.phases[1].last_sequence() >= target.initial.frame.sequence)
        || super::origin_refusal_r3!("composite.camp-zero" => body.stage.event.as_ref().ok_or_else(invalid)?.camp == 0)
        || super::origin_refusal_r3!("composite.camp-state" => target.initial.frame.data["group_id"] != body.stage.event.as_ref().ok_or_else(invalid)?.camp)
        || super::origin_refusal_r3!("composite.stage-expiry" => body.stage_expiry.is_some_and(|end| target.initial.now < 0 || target.initial.now >= i64::from(end)))
        || super::origin_refusal_r3!("composite.recipe-family" => target.recipe.actions.iter().any(|action| action.query != 29331 || action.command != 29333))
    { return Err(invalid()); }
    Ok(options)
}
