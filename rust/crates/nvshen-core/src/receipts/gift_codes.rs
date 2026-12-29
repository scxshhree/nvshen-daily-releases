//! Lifetime admission for supplied gift codes, never the ordinary day-keyed permit.
use super::*;
use crate::{
    assets::SessionNonce,
    codec::Field,
    giftcode_sources::CanonicalCode,
    legacy_giftcode::{
        self, Guard, MapProof, ReservationContext, Status, VerifiedLegacyTerminal,
        VerifiedMirrorPending,
    },
    login::gateway::Role,
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::OnceLock};

const CYCLE: &str = "giftcode:lifetime:v1";

#[cfg(test)]
std::thread_local! {
    static ATTEMPT_BOUNDARY: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}
#[cfg(test)]
pub(crate) fn set_attempt_boundary(boundary: Option<Box<dyn FnOnce()>>) {
    ATTEMPT_BOUNDARY.with(|slot| *slot.borrow_mut() = boundary);
}
#[cfg(test)]
fn attempt_boundary() {
    ATTEMPT_BOUNDARY.with(|slot| {
        if let Some(boundary) = slot.borrow_mut().take() {
            boundary();
        }
    });
}

#[cfg(test)]
std::thread_local! {
    static POST_PREPARE_BOUNDARY: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}
#[cfg(test)]
pub(crate) fn set_post_prepare_boundary(boundary: Option<Box<dyn FnOnce()>>) {
    POST_PREPARE_BOUNDARY.with(|slot| *slot.borrow_mut() = boundary);
}
#[cfg(test)]
fn post_prepare_boundary() {
    let boundary = POST_PREPARE_BOUNDARY.with(|slot| slot.borrow_mut().take());
    if let Some(boundary) = boundary {
        boundary();
    }
}

pub(crate) struct Scope {
    role: Role,
    role_digest: String,
    account_digest: String,
    started: i64,
    day: i64,
    nonce: SessionNonce,
    scope_id: String,
    role_sequence: u64,
    last_barrier: u64,
    wire_scope: crate::run_scope::RunScope,
}
fn validate_fields(fields: &[Field], value: &Value, depth: usize) -> Result<(), String> {
    let object = value.as_object().ok_or("禮包碼当前角色资料缺失")?;
    if depth > 32
        || object.len() != fields.len()
        || fields.iter().any(|field| !object.contains_key(&field.name))
    {
        return Err("禮包碼当前角色资料字段不完整".into());
    }
    for field in fields {
        let value = &object[&field.name];
        let valid = match field.kind.as_str() {
            "uint8" => value.as_u64().is_some_and(|n| u8::try_from(n).is_ok()),
            "uint16" => value.as_u64().is_some_and(|n| u16::try_from(n).is_ok()),
            "uint32" => value.as_u64().is_some_and(|n| u32::try_from(n).is_ok()),
            "string" => value.as_str().is_some_and(|s| s.len() <= 65535),
            "array" => {
                let rows = value.as_array().ok_or("禮包碼当前角色资料列表缺失")?;
                if rows.len() > 65535 {
                    return Err("禮包碼当前角色资料列表过大".into());
                }
                for row in rows {
                    validate_fields(&field.fields, row, depth + 1)?;
                }
                true
            }
            _ => false,
        };
        if !valid {
            return Err("禮包碼当前角色资料类型或范围无效".into());
        }
    }
    Ok(())
}
impl Scope {
    pub(crate) async fn capture(
        session: &Session,
        role: &Role,
        account_digest: &str,
        wire_scope: crate::run_scope::RunScope,
        cancel: &CancellationToken,
    ) -> Result<Self, String> {
        if role.rid == 0
            || !crate::login::directory::valid_server_id(&role.server_id)
            || role.name.is_empty()
            || role.name.len() > 512
            || !identity_valid(account_digest)
        {
            return Err("禮包碼当前角色或账号身份无效".into());
        }
        let started = wire_scope
            .selected_start(session, role)
            .map_err(|cause| cause.to_string())?;
        let nonce = session
            .wallet_snapshot()
            .await
            .ok_or("禮包碼连接不可用")?
            .session_nonce();
        let mut scope = Self {
            role: role.clone(),
            role_digest: legacy_giftcode::role_digest(role.rid, &role.server_id)?,
            account_digest: account_digest.into(),
            started,
            day: crate::spending::server_day(started).map_err(|e| e.to_string())?,
            nonce,
            scope_id: uuid::Uuid::new_v4().simple().to_string(),
            role_sequence: 0,
            last_barrier: 0,
            wire_scope,
        };
        scope.revalidate(session, cancel).await?;
        scope.last_barrier = session
            .cached()
            .await
            .iter()
            .map(|packet| packet.sequence)
            .max()
            .unwrap_or(0);
        Ok(scope)
    }
    pub(crate) fn role_digest(&self) -> &str {
        &self.role_digest
    }
    pub(crate) async fn revalidate(
        &mut self,
        session: &Session,
        cancel: &CancellationToken,
    ) -> Result<i64, String> {
        crate::login::legacy_process::ensure_absent()?;
        if cancel.is_cancelled() || !session.is_connected() {
            return Err("禮包碼任务已停止或连接已断开".into());
        }
        if session
            .wallet_snapshot()
            .await
            .is_none_or(|snapshot| snapshot.session_nonce() != self.nonce)
        {
            return Err("禮包碼连接身份已变化".into());
        }
        let clock = session
            .observe_clock(cancel)
            .await
            .map_err(|cause| format!("禮包碼服务器时间未确认：{cause}"))?;
        let now = clock
            .server_time(session)
            .map_err(|cause| cause.to_string())?;
        if now < self.started
            || crate::spending::server_day(now).map_err(|e| e.to_string())? != self.day
        {
            return Err("禮包碼执行已跨日或服务器时间回退".into());
        }
        let packet = session
            .latest_role()
            .await
            .ok_or("禮包碼当前完整角色资料缺失")?;
        if packet.command != 10301
            || packet.sequence < self.role_sequence
            || !packet.tail.is_empty()
        {
            return Err("禮包碼当前角色资料结构或顺序已变化".into());
        }
        let value = packet.data.ok_or("禮包碼当前角色资料无效")?;
        let codec = Codec::new(crate::PROTOCOL).map_err(|_| "禮包碼协议目录不可用")?;
        validate_fields(&codec.schema.recv["10301"], &value, 0)?;
        if value["rid"].as_u64() != Some(u64::from(self.role.rid))
            || value["srv_id"].as_str() != Some(&self.role.server_id)
            || value["name"].as_str() != Some(&self.role.name)
        {
            return Err("禮包碼当前角色、区服或名字已变化".into());
        }
        self.role_sequence = packet.sequence;
        if cancel.is_cancelled() || !session.is_connected() {
            return Err("禮包碼任务已停止或连接已断开".into());
        }
        let guard = self
            .wire_scope
            .prepare(session, &crate::run_scope::Constraints::role_day(), cancel)
            .await
            .map_err(|cause| format!("禮包碼末态角色或服务日已变化：{cause}"))?;
        #[cfg(test)]
        post_prepare_boundary();
        guard
            .publication_time(session, &clock, cancel)
            .map_err(|cause| cause.to_string())
    }
    fn same(&self, before: &Before) -> bool {
        self.role_digest == before.role_digest
            && self.account_digest == before.account_digest
            && self.role.rid == before.rid
            && self.role.server_id == before.server
            && self.role.name == before.name
            && self.scope_id == before.scope_id
            && self.day == before.day
            && self.started == before.started
            && self.role_sequence >= before.role_sequence
            && format!("{:?}", self.nonce) == before.session_tag
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Before {
    schema: u8,
    code: CanonicalCode,
    role_digest: String,
    account_digest: String,
    rid: u32,
    server: String,
    name: String,
    started: i64,
    day: i64,
    scope_id: String,
    session_tag: String,
    role_sequence: u64,
    original_map: MapProof,
    lock_nonce: String,
}
impl Before {
    fn new(scope: &Scope, context: &ReservationContext) -> Self {
        Self {
            schema: 1,
            code: context.code().clone(),
            role_digest: scope.role_digest.clone(),
            account_digest: scope.account_digest.clone(),
            rid: scope.role.rid,
            server: scope.role.server_id.clone(),
            name: scope.role.name.clone(),
            started: scope.started,
            day: scope.day,
            scope_id: scope.scope_id.clone(),
            session_tag: format!("{:?}", scope.nonce),
            role_sequence: scope.role_sequence,
            original_map: context.map().clone(),
            lock_nonce: context.nonce().into(),
        }
    }
    fn validate(&self) -> Result<(), String> {
        let entries = self.original_map.validate_role(&self.role_digest)?;
        if self.schema != 1
            || !identity_valid(&self.role_digest)
            || !identity_valid(&self.account_digest)
            || self.role_digest != legacy_giftcode::role_digest(self.rid, &self.server)?
            || self.name.is_empty()
            || self.name.len() > 512
            || self.day != crate::spending::server_day(self.started).map_err(|e| e.to_string())?
            || self.scope_id.len() != 32
            || !self.scope_id.bytes().all(|byte| byte.is_ascii_hexdigit())
            || !self.session_tag.starts_with("SessionNonce(")
            || !self.lock_nonce.starts_with("rust-giftcode-")
            || self.role_sequence == 0
            || entries.len() >= 200
            || entries.contains_key(&self.code)
            || entries.values().any(|status| *status == Status::Pending)
        {
            return Err("禮包碼原始兑换证据无效".into());
        }
        Ok(())
    }
    fn digest(&self) -> Result<String, String> {
        self.validate()?;
        Ok(format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(self).map_err(|_| error())?)
        ))
    }
    fn pending_matches(&self, pending: &MapProof) -> Result<(), String> {
        let mut expected = self.original_map.validate_role(&self.role_digest)?;
        expected.insert(self.code.clone(), Status::Pending);
        if !pending.same_location(&self.original_map)
            || pending.validate_role(&self.role_digest)? != expected
        {
            return Err("禮包碼原版待核实镜像与初始证据不匹配".into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct AckData {
    code: u8,
    msg: String,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Disposition {
    Accepted,
    AlreadyClaimed,
    Rejected,
    NotSent,
}
impl Disposition {
    fn status(self) -> Option<Status> {
        match self {
            Self::Accepted => Some(Status::Accepted),
            Self::AlreadyClaimed => Some(Status::AlreadyClaimed),
            _ => None,
        }
    }
    fn state(self) -> &'static str {
        match self {
            Self::Accepted | Self::AlreadyClaimed => "confirmed",
            Self::Rejected => "rejected",
            Self::NotSent => "not_sent",
        }
    }
}
fn disposition(ack: &AckData) -> Result<Disposition, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Contract {
        already_claimed_messages: Vec<String>,
    }
    #[derive(Deserialize)]
    struct ParseRules {
        whitespace: Vec<u32>,
    }
    static RULES: OnceLock<Result<(Contract, ParseRules), String>> = OnceLock::new();
    let (contract, rules) = RULES
        .get_or_init(|| {
            let contract: Contract =
                serde_json::from_str(include_str!("../../../../data/giftcode-contract.json"))
                    .map_err(|_| "禮包碼应答规则缺失".to_owned())?;
            let rules: ParseRules =
                serde_json::from_str(include_str!("../../../../data/giftcode-source-rules.json"))
                    .map_err(|_| "禮包碼文字规则缺失".to_owned())?;
            if contract.already_claimed_messages.len() != 8 || rules.whitespace.len() != 29 {
                return Err("禮包碼应答规则无效".into());
            }
            Ok((contract, rules))
        })
        .as_ref()
        .map_err(Clone::clone)?;
    match ack.code {
        1 => Ok(Disposition::Accepted),
        0 => {
            let message = ack
                .msg
                .trim_matches(|character| rules.whitespace.contains(&u32::from(character)))
                .trim_end_matches(['。', '.', '!', '！']);
            Ok(
                if contract
                    .already_claimed_messages
                    .iter()
                    .any(|known| known == message)
                {
                    Disposition::AlreadyClaimed
                } else {
                    Disposition::Rejected
                },
            )
        }
        _ => Err("禮包碼返回未知状态，未重发或继续".into()),
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AckProof {
    sequence: u64,
    before_sequence: u64,
    barrier_sequence: u64,
    reply: AckData,
}
impl AckProof {
    fn validate(&self) -> Result<Disposition, String> {
        if self.before_sequence >= self.sequence || self.sequence >= self.barrier_sequence {
            return Err("禮包碼应答窗口证据无效".into());
        }
        disposition(&self.reply)
    }
}
pub(crate) struct ValidatedGiftAck {
    proof: AckProof,
}
impl ValidatedGiftAck {
    pub(crate) fn reply(&self) -> Value {
        json!(self.proof.reply)
    }
    pub(crate) fn outcome(&self) -> &'static str {
        match disposition(&self.proof.reply).expect("validated gift acknowledgement") {
            Disposition::Accepted => "accepted",
            Disposition::AlreadyClaimed => "alreadyClaimed",
            Disposition::Rejected => "rejected",
            Disposition::NotSent => unreachable!(),
        }
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct After {
    schema: u8,
    attempt_id: String,
    role_digest: String,
    code: CanonicalCode,
    before_sha256: String,
    disposition: Disposition,
    ack: Option<AckProof>,
    pending_map: MapProof,
    reason: Option<String>,
    reward_delivery_verified: bool,
}
impl After {
    fn validate(&self, id: &str, before: &Before) -> Result<(), String> {
        before.pending_matches(&self.pending_map)?;
        if self.schema != 1
            || self.attempt_id != id
            || self.role_digest != before.role_digest
            || self.code != before.code
            || self.before_sha256 != before.digest()?
            || self.reward_delivery_verified
        {
            return Err("禮包碼完成证据与原始保留不匹配".into());
        }
        match (&self.ack, self.disposition, &self.reason) {
            (None, Disposition::NotSent, Some(reason))
                if ["cancelled-before-send", "transport-confirmed-not-sent"]
                    .contains(&reason.as_str()) => {}
            (Some(ack), disposition, None)
                if disposition != Disposition::NotSent && ack.validate()? == disposition => {}
            _ => return Err("禮包碼完成证据缺少完整应答或未发送依据".into()),
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "source", rename_all = "camelCase", deny_unknown_fields)]
enum Provenance {
    LegacyReceipt {
        map: MapProof,
    },
    NativeAck {
        attempt_id: String,
        before: Box<Before>,
        after: Box<After>,
    },
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Lifetime {
    schema: u8,
    role_digest: String,
    code: CanonicalCode,
    status: Status,
    provenance: Provenance,
}
impl Lifetime {
    fn validate(&self) -> Result<(), String> {
        if self.schema != 1 || !identity_valid(&self.role_digest) || !self.status.terminal() {
            return Err("禮包碼终身记录身份或结果无效".into());
        }
        match &self.provenance {
            Provenance::LegacyReceipt { map } => {
                if map.validate_role(&self.role_digest)?.get(&self.code) != Some(&self.status) {
                    return Err("禮包碼旧版终身记录缺少原始依据".into());
                }
            }
            Provenance::NativeAck {
                attempt_id,
                before,
                after,
            } => {
                before.validate()?;
                after.validate(attempt_id, before)?;
                if before.code != self.code
                    || before.role_digest != self.role_digest
                    || after.disposition.status() != Some(self.status)
                {
                    return Err("禮包碼终身记录与原始应答不匹配".into());
                }
            }
        }
        Ok(())
    }
    fn source(&self) -> &'static str {
        match self.provenance {
            Provenance::LegacyReceipt { .. } => "legacyReceipt",
            Provenance::NativeAck { .. } => "nativeAck",
        }
    }
}
pub(crate) struct TerminalRecord {
    status: Status,
    source: &'static str,
}
impl TerminalRecord {
    pub(crate) fn evidence(&self) -> Value {
        json!({"outcome":"localReceipt","recordedOutcome":self.status,
            "source":self.source,"serverAcceptanceConfirmed":false,
            "rewardDeliveryVerified":false,"gameplayWrites":0})
    }
}
pub(crate) enum GiftAdmission {
    Terminal(TerminalRecord),
    Reserved(Box<GiftPermit>),
}
pub(crate) struct GiftPermit {
    inner: Permit,
    before: Before,
}
pub(crate) struct MirrorFinalization {
    id: String,
    role: String,
    code: CanonicalCode,
    nonce: String,
    pending: MapProof,
    status: Option<Status>,
}
impl MirrorFinalization {
    pub(crate) fn matches(&self, role: &str, code: &CanonicalCode, id: &str, nonce: &str) -> bool {
        self.role == role && &self.code == code && self.id == id && self.nonce == nonce
    }
    pub(crate) fn pending_proof(&self) -> &MapProof {
        &self.pending
    }
    pub(crate) fn status(&self) -> Option<Status> {
        self.status
    }
}
pub(crate) struct SendFailure {
    pub(crate) detail: String,
    pub(crate) not_sent: Option<Box<MirrorFinalization>>,
}

fn schema(db: &Transaction<'_>) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS giftcode_lifetime_outcomes_v1 (
            role_digest TEXT NOT NULL, canonical_code TEXT NOT NULL, outcome TEXT NOT NULL,
            source TEXT NOT NULL, proof_json TEXT NOT NULL, created INTEGER NOT NULL,
            PRIMARY KEY(role_digest,canonical_code));
         CREATE TABLE IF NOT EXISTS giftcode_attempt_mirrors_v1 (
            attempt_id TEXT PRIMARY KEY, role_digest TEXT NOT NULL,
            canonical_code TEXT NOT NULL, pending_json TEXT NOT NULL);",
    )
    .map_err(|_| error())
}
fn as_json<T: Serialize>(value: &T) -> Result<String, String> {
    proof(&serde_json::to_value(value).map_err(|_| error())?)
}
fn histories(db: &Transaction<'_>, role: &str) -> Result<(), String> {
    let mut statement = db
        .prepare(
            "SELECT id,action,cycle,day,state,before_json,after_json FROM free_reward_receipts
         WHERE identity=? AND task='giftcode'",
        )
        .map_err(|_| error())?;
    let mut rows = statement.query([role]).map_err(|_| error())?;
    while let Some(row) = rows.next().map_err(|_| error())? {
        let id: String = row.get(0).map_err(|_| error())?;
        let action: FreeAction =
            serde_json::from_str(&row.get::<_, String>(1).map_err(|_| error())?)
                .map_err(|_| error())?;
        let cycle: String = row.get(2).map_err(|_| error())?;
        let day: i64 = row.get(3).map_err(|_| error())?;
        let state: String = row.get(4).map_err(|_| error())?;
        let before: Before = serde_json::from_str(&row.get::<_, String>(5).map_err(|_| error())?)
            .map_err(|_| error())?;
        let after: Option<String> = row.get(6).map_err(|_| error())?;
        before.validate()?;
        if id.len() != 32
            || !id.bytes().all(|byte| byte.is_ascii_hexdigit())
            || action != FreeAction::GiftCode(before.code.clone())
            || cycle != CYCLE
            || before.day != day
            || before.role_digest != role
        {
            return Err("禮包碼历史凭据身份或周期无效".into());
        }
        let mirror = db.query_row(
            "SELECT role_digest,canonical_code,pending_json FROM giftcode_attempt_mirrors_v1
             WHERE attempt_id=?",
            [&id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        );
        let mirror = match mirror {
            Ok((stored_role, code, raw)) => {
                let pending: MapProof = serde_json::from_str(&raw).map_err(|_| error())?;
                before.pending_matches(&pending)?;
                if stored_role != role || code != before.code.as_str() {
                    return Err("禮包碼历史原版镜像身份无效".into());
                }
                Some(pending)
            }
            Err(rusqlite::Error::QueryReturnedNoRows) => None,
            Err(_) => return Err(error()),
        };
        match state.as_str() {
            "reserved" if after.is_none() && mirror.is_none() => {}
            "attempted" if after.is_none() && mirror.is_some() => {}
            "confirmed" | "rejected" | "not_sent" => {
                let after: After =
                    serde_json::from_str(&after.ok_or_else(error)?).map_err(|_| error())?;
                after.validate(&id, &before)?;
                if state != after.disposition.state() || mirror.as_ref() != Some(&after.pending_map)
                {
                    return Err("禮包碼历史状态与镜像证据不匹配".into());
                }
                if state == "confirmed" {
                    let raw: String = db
                        .query_row(
                            "SELECT proof_json FROM giftcode_lifetime_outcomes_v1
                         WHERE role_digest=? AND canonical_code=?",
                            params![role, before.code.as_str()],
                            |row| row.get(0),
                        )
                        .map_err(|_| error())?;
                    let terminal: Lifetime = serde_json::from_str(&raw).map_err(|_| error())?;
                    terminal.validate()?;
                    if terminal.provenance
                        != (Provenance::NativeAck {
                            attempt_id: id.clone(),
                            before: Box::new(before.clone()),
                            after: Box::new(after.clone()),
                        })
                    {
                        return Err("禮包碼已确认历史与终身应答证据不一致".into());
                    }
                }
            }
            _ => return Err("禮包碼历史状态不完整，原记录未重置".into()),
        }
    }
    let orphan: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM giftcode_attempt_mirrors_v1 m
         WHERE m.role_digest=? AND NOT EXISTS (
         SELECT 1 FROM free_reward_receipts r WHERE r.id=m.attempt_id
         AND r.identity=m.role_digest AND r.task='giftcode')",
            [role],
            |row| row.get(0),
        )
        .map_err(|_| error())?;
    if orphan != 0 {
        return Err("禮包碼镜像记录缺少原始凭据".into());
    }
    Ok(())
}
fn lifetimes(
    db: &Transaction<'_>,
    role: &str,
) -> Result<BTreeMap<CanonicalCode, Lifetime>, String> {
    let mut statement = db
        .prepare(
            "SELECT canonical_code,outcome,source,proof_json FROM giftcode_lifetime_outcomes_v1
         WHERE role_digest=?",
        )
        .map_err(|_| error())?;
    let mut rows = statement.query([role]).map_err(|_| error())?;
    let mut entries = BTreeMap::new();
    while let Some(row) = rows.next().map_err(|_| error())? {
        let code: String = row.get(0).map_err(|_| error())?;
        let status: String = row.get(1).map_err(|_| error())?;
        let source: String = row.get(2).map_err(|_| error())?;
        let record: Lifetime = serde_json::from_str(&row.get::<_, String>(3).map_err(|_| error())?)
            .map_err(|_| error())?;
        record.validate()?;
        if let Provenance::NativeAck {
            attempt_id,
            before,
            after,
        } = &record.provenance
        {
            let original: (String, String, String) = db
                .query_row(
                    "SELECT state,before_json,after_json FROM free_reward_receipts
                 WHERE id=? AND identity=? AND task='giftcode'",
                    params![attempt_id, role],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .map_err(|_| error())?;
            if original != ("confirmed".into(), as_json(before)?, as_json(after)?) {
                return Err("禮包碼终身应答证据缺少匹配的原始操作".into());
            }
        }
        if record.role_digest != role
            || record.code.as_str() != code
            || serde_json::to_value(record.status).map_err(|_| error())? != json!(status)
            || record.source() != source
            || entries.insert(record.code.clone(), record).is_some()
            || entries.len() > 200
        {
            return Err("禮包碼终身记录与索引不匹配".into());
        }
    }
    Ok(entries)
}
fn insert_lifetime(db: &Transaction<'_>, record: &Lifetime) -> Result<(), String> {
    record.validate()?;
    let outcome = serde_json::to_value(record.status).map_err(|_| error())?;
    db.execute(
        "INSERT INTO giftcode_lifetime_outcomes_v1 VALUES (?,?,?,?,?,?)",
        params![
            record.role_digest,
            record.code.as_str(),
            outcome.as_str().ok_or_else(error)?,
            record.source(),
            as_json(record)?,
            chrono::Utc::now().timestamp()
        ],
    )
    .map_err(|_| error())?;
    Ok(())
}
impl Journal {
    pub(crate) fn import_giftcode_terminals(&self, guard: &Guard) -> Result<(), String> {
        let terminals = guard.terminals()?;
        self.database(|db| {
            schema(db)?;
            Self::check(db, guard.role(), "giftcode")?;
            histories(db, guard.role())?;
            let mut known = lifetimes(db, guard.role())?;
            for terminal in &terminals {
                import_terminal(db, terminal, &mut known)?;
            }
            for (code, record) in &known {
                if guard.status(code) != Some(record.status) {
                    return Err("禮包碼终身记录与完整旧版收据不一致，未重发".into());
                }
            }
            Ok(())
        })
    }
    pub(crate) fn giftcode_local(
        &self,
        role: &str,
        code: &CanonicalCode,
        guard: &Guard,
    ) -> Result<Option<TerminalRecord>, String> {
        if !identity_valid(role) || guard.role() != role {
            return Err("禮包碼角色与终身记录身份不匹配".into());
        }
        self.database(|db| {
            schema(db)?;
            Self::check(db, role, "giftcode")?;
            histories(db, role)?;
            let known = lifetimes(db, role)?;
            if let Some(record) = known.get(code) {
                if guard.status(code) != Some(record.status) {
                    return Err("禮包碼终身记录与旧版收据不一致，未重发".into());
                }
                Ok(Some(TerminalRecord {
                    status: record.status,
                    source: record.source(),
                }))
            } else if guard.status(code).is_some() {
                Err("禮包碼旧版结果尚未导入终身记录".into())
            } else {
                Ok(None)
            }
        })
    }
    pub(crate) fn reserve_giftcode(
        &self,
        scope: &Scope,
        code: &CanonicalCode,
        guard: &mut Guard,
    ) -> Result<GiftAdmission, String> {
        if let Some(terminal) = self.giftcode_local(scope.role_digest(), code, guard)? {
            return Ok(GiftAdmission::Terminal(terminal));
        }
        guard.check(scope.role.rid, &scope.role.server_id)?;
        let context = guard.reserve_context(code)?;
        context.validate()?;
        if context.role() != scope.role_digest {
            return Err("禮包碼保留与当前角色不匹配".into());
        }
        let before = Before::new(scope, &context);
        before.validate()?;
        let action = FreeAction::GiftCode(code.clone());
        let key = action.key()?;
        let raw = as_json(&before)?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        self.database(|db| {
            schema(db)?;
            Self::check(db, scope.role_digest(), "giftcode")?;
            histories(db, scope.role_digest())?;
            if lifetimes(db, scope.role_digest())?.contains_key(code) {
                return Err("禮包碼终身记录已变化，未重复兑换".into());
            }
            let now = chrono::Utc::now().timestamp();
            db.execute(
                "INSERT INTO free_reward_receipts VALUES
                 (?,?,?,?,?,?,'reserved',?,NULL,?,?)",
                params![
                    id,
                    scope.role_digest,
                    "giftcode",
                    key,
                    CYCLE,
                    scope.day,
                    raw,
                    now,
                    now
                ],
            )
            .map_err(|_| error())?;
            Ok(())
        })?;
        let permit = GiftPermit {
            inner: Permit {
                journal: self.clone(),
                id,
                identity: scope.role_digest.clone(),
                action,
                day: scope.day,cycle:CYCLE.into(),before:raw,
                attempted: false,
                handed_to_transport: false,
                idle_result_custody: None,
                finished: false,
            },
            before,
        };
        guard.bind(&permit)?;
        Ok(GiftAdmission::Reserved(Box::new(permit)))
    }
}
fn import_terminal(
    db: &Transaction<'_>,
    terminal: &VerifiedLegacyTerminal,
    known: &mut BTreeMap<CanonicalCode, Lifetime>,
) -> Result<(), String> {
    let record = Lifetime {
        schema: 1,
        role_digest: terminal.role().into(),
        code: terminal.code().clone(),
        status: terminal.status(),
        provenance: Provenance::LegacyReceipt {
            map: terminal.map().clone(),
        },
    };
    record.validate()?;
    if let Some(existing) = known.get(terminal.code()) {
        if existing.status != terminal.status() {
            return Err("禮包碼旧版与终身记录的结果冲突，原记录未覆盖".into());
        }
    } else {
        if known.len() >= 200 {
            return Err("禮包碼终身记录超过200个，未继续".into());
        }
        insert_lifetime(db, &record)?;
        known.insert(record.code.clone(), record);
    }
    Ok(())
}
impl GiftPermit {
    pub(crate) fn id(&self) -> &str {
        &self.inner.id
    }
    pub(crate) fn code(&self) -> &CanonicalCode {
        &self.before.code
    }
    pub(crate) fn attempted(&self) -> bool {
        self.inner.attempted
    }
    pub(crate) fn matches_context(&self, role: &str, nonce: &str, proof: &MapProof) -> bool {
        role == self.before.role_digest
            && nonce == self.before.lock_nonce
            && proof == &self.before.original_map
            && !self.inner.finished
            && !self.inner.attempted
    }
    fn pending(&self, pending: &VerifiedMirrorPending, guard: &Guard) -> Result<(), String> {
        if !pending.matches(
            &self.before.role_digest,
            &self.before.code,
            self.id(),
            &self.before.lock_nonce,
        ) {
            return Err("禮包碼凭据与原版待核实镜像不匹配".into());
        }
        self.before.pending_matches(pending.proof())?;
        guard.check_pending(pending, self)
    }
    fn transition(
        &mut self,
        from: &str,
        to: &str,
        pending: &VerifiedMirrorPending,
        after: Option<&After>,
    ) -> Result<(), String> {
        if self.inner.finished {
            return Err("禮包碼凭据已经结束".into());
        }
        if let Some(after) = after {
            after.validate(self.id(), &self.before)?;
        }
        self.inner.journal.database(|db| {
            schema(db)?;
            histories(db, &self.before.role_digest)?;
            let known = lifetimes(db, &self.before.role_digest)?;
            if known.contains_key(self.code()) {
                return Err("禮包碼终身记录在本次操作期间已变化".into());
            }
            let exact: (String, String, String, i64, String) = db.query_row(
                "SELECT state,before_json,action,day,cycle FROM free_reward_receipts
                 WHERE id=? AND identity=? AND task='giftcode'",
                params![self.id(), self.before.role_digest],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            ).map_err(|_| error())?;
            if exact != (
                from.into(), as_json(&self.before)?, self.inner.action.key()?,
                self.before.day, CYCLE.into(),
            ) {
                return Err("禮包碼原始凭据已变化，未继续".into());
            }
            let other: i64 = db.query_row(
                "SELECT COUNT(*) FROM free_reward_receipts
                 WHERE identity=? AND task='giftcode' AND state IN ('reserved','attempted') AND id<>?",
                params![self.before.role_digest, self.id()],
                |row| row.get(0),
            ).map_err(|_| error())?;
            if other != 0 {
                return Err("禮包碼存在其它未确认操作，未继续".into());
            }
            let pending_raw = as_json(pending.proof())?;
            if from == "reserved" {
                db.execute(
                    "INSERT INTO giftcode_attempt_mirrors_v1 VALUES (?,?,?,?)",
                    params![self.id(), self.before.role_digest, self.code().as_str(), pending_raw],
                ).map_err(|_| error())?;
            } else {
                let stored: String = db.query_row(
                    "SELECT pending_json FROM giftcode_attempt_mirrors_v1 WHERE attempt_id=?",
                    [self.id()],
                    |row| row.get(0),
                ).map_err(|_| error())?;
                if stored != pending_raw {
                    return Err("禮包碼原版待核实镜像凭据已变化".into());
                }
            }
            let after_raw = after.map(as_json).transpose()?;
            if db.execute(
                "UPDATE free_reward_receipts SET state=?,after_json=?,updated=?
                 WHERE id=? AND state=?",
                params![to, after_raw, chrono::Utc::now().timestamp(), self.id(), from],
            ).map_err(|_| error())? != 1 {
                return Err("禮包碼凭据状态已变化".into());
            }
            if let Some(after) = after {
                if let Some(status) = after.disposition.status() {
                    insert_lifetime(db, &Lifetime {
                        schema: 1,
                        role_digest: self.before.role_digest.clone(),
                        code: self.before.code.clone(),
                        status,
                        provenance: Provenance::NativeAck {
                            attempt_id: self.id().into(),
                            before: Box::new(self.before.clone()),
                            after: Box::new(after.clone()),
                        },
                    })?;
                }
            }
            Ok(())
        })?;
        self.inner.attempted = to == "attempted" || from == "attempted";
        self.inner.finished = to != "attempted";
        Ok(())
    }
    fn after(
        &self,
        pending: &VerifiedMirrorPending,
        disposition: Disposition,
        ack: Option<AckProof>,
        reason: Option<&str>,
    ) -> Result<After, String> {
        Ok(After {
            schema: 1,
            attempt_id: self.id().into(),
            role_digest: self.before.role_digest.clone(),
            code: self.code().clone(),
            before_sha256: self.before.digest()?,
            disposition,
            ack,
            pending_map: pending.proof().clone(),
            reason: reason.map(str::to_owned),
            reward_delivery_verified: false,
        })
    }
    fn finalization(&self, after: &After) -> MirrorFinalization {
        MirrorFinalization {
            id: self.id().into(),
            role: self.before.role_digest.clone(),
            code: self.code().clone(),
            nonce: self.before.lock_nonce.clone(),
            pending: after.pending_map.clone(),
            status: after.disposition.status(),
        }
    }
    fn cancel_before_send(
        &mut self,
        pending: &VerifiedMirrorPending,
        guard: &Guard,
    ) -> Result<MirrorFinalization, String> {
        if self.inner.attempted {
            return Err("禮包碼已经尝试发送，不能按未发送取消".into());
        }
        self.pending(pending, guard)?;
        let after = self.after(
            pending,
            Disposition::NotSent,
            None,
            Some("cancelled-before-send"),
        )?;
        self.transition("reserved", "not_sent", pending, Some(&after))?;
        Ok(self.finalization(&after))
    }
    fn cancel_prepared_before_send(
        &mut self,
        pending: &VerifiedMirrorPending,
        guard: &Guard,
    ) -> Result<MirrorFinalization, String> {
        if !self.inner.attempted || self.inner.handed_to_transport || self.inner.finished {
            return Err("禮包碼许可未准备或已经交给连接，不能按未发送取消".into());
        }
        self.pending(pending, guard)?;
        let after = self.after(
            pending,
            Disposition::NotSent,
            None,
            Some("cancelled-before-send"),
        )?;
        self.transition("attempted", "not_sent", pending, Some(&after))?;
        Ok(self.finalization(&after))
    }
    fn finish_transport_not_sent(
        &mut self,
        cause: &crate::transport::Error,
        pending: &VerifiedMirrorPending,
        guard: &Guard,
    ) -> Result<MirrorFinalization, String> {
        if cause.outcome != Outcome::NotSent
            || !self.inner.attempted
            || !self.inner.handed_to_transport
            || self.inner.finished
        {
            return Err("禮包碼缺少同一次传输明确未发送的依据".into());
        }
        self.pending(pending, guard)?;
        let after = self.after(
            pending,
            Disposition::NotSent,
            None,
            Some("transport-confirmed-not-sent"),
        )?;
        self.transition("attempted", "not_sent", pending, Some(&after))?;
        Ok(self.finalization(&after))
    }
    // This real round trip orders the no-ID ACK; a cached clock cannot replace it.
    async fn wire_ack_barrier(
        session: &Session,
        codec: &Codec,
        scope: &mut Scope,
        cancel: &CancellationToken,
    ) -> Result<Packet, String> {
        let packet = session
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
            .map_err(|cause| cause.to_string())?;
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Clock {
            time: u32,
        }
        if packet.command != 1199 || !packet.tail.is_empty() {
            return Err("禮包碼时钟屏障回包结构未确认".into());
        }
        let clock: Clock =
            serde_json::from_value(packet.data.clone().ok_or("禮包碼时钟回包不完整")?)
                .map_err(|_| "禮包碼时钟回包无效")?;
        if i64::from(clock.time) < scope.started
            || crate::spending::server_day(i64::from(clock.time)).map_err(|e| e.to_string())?
                != scope.day
        {
            return Err("禮包碼执行已跨日或服务器时间回退".into());
        }
        scope.revalidate(session, cancel).await?;
        Ok(packet)
    }
    pub(crate) async fn send_once(
        &mut self,
        session: &Session,
        pending: &VerifiedMirrorPending,
        guard: &Guard,
        scope: &mut Scope,
        cancel: &CancellationToken,
    ) -> Result<ValidatedGiftAck, SendFailure> {
        let constraints = {
            let mut constraints = crate::run_scope::Constraints::role_day();
            constraints
                .pin_ack_window(10945, scope.last_barrier)
                .map(|()| constraints)
        };
        let admission = (|| {
            if self.inner.finished
                || self.inner.attempted
                || self.inner.handed_to_transport
                || !scope.same(&self.before)
            {
                return Err("禮包碼许可已使用或上下文已变化".into());
            }
            self.pending(pending, guard)?;
            let codec = Codec::new(crate::PROTOCOL).map_err(|_| "禮包碼协议目录不可用")?;
            let values = self.inner.action.values()?;
            codec.encode(10945, &values).map_err(|_| "禮包碼请求无效")?;
            let constraints = constraints?;
            Ok((codec, values, constraints))
        })();
        let (codec, values, constraints) = match admission {
            Ok(admission) => admission,
            Err(detail) => {
                return match self.cancel_before_send(pending, guard) {
                    Ok(finalization) => Err(SendFailure {
                        detail,
                        not_sent: Some(Box::new(finalization)),
                    }),
                    Err(finalization) => Err(SendFailure {
                        detail: format!("{detail}；未发送收尾未能保存：{finalization}"),
                        not_sent: None,
                    }),
                };
            }
        };
        #[cfg(test)]
        attempt_boundary();
        if let Err(detail) = self.transition("reserved", "attempted", pending, None) {
            return Err(SendFailure {
                detail,
                not_sent: None,
            });
        }
        let preflight = async {
            self.pending(pending, guard)?;
            scope.revalidate(session, cancel).await?;
            let before = Self::wire_ack_barrier(session, &codec, scope, cancel).await?;
            self.pending(pending, guard)?;
            scope.revalidate(session, cancel).await?;
            let cache = session.cached().await;
            if cache
                .first()
                .is_none_or(|oldest| oldest.sequence > scope.last_barrier + 1)
                || cache
                    .iter()
                    .any(|packet| packet.command == 10945 && packet.sequence > scope.last_barrier)
            {
                return Err("禮包碼发送前发现额外应答，未继续".into());
            }
            let guard = scope
                .wire_scope
                .prepare(session, &constraints, cancel)
                .await
                .map_err(|cause| cause.to_string())?;
            // GiftPermit owns a separate real sender. Bind that same durable
            // inner Permit after the original mirror/ACK preflight, before handoff.
            let guard=guard.with_free_receipt_owner(super::ordinary::OrdinaryWriteOwner::capture(&self.inner)?)
                .map_err(|cause|cause.to_string())?;
            Ok((before.sequence, guard))
        }
        .await;
        let (before_sequence, send_guard) = match preflight {
            Ok(guard) => guard,
            Err(detail) => {
                return match self.cancel_prepared_before_send(pending, guard) {
                    Ok(finalization) => Err(SendFailure {
                        detail,
                        not_sent: Some(Box::new(finalization)),
                    }),
                    Err(finalization) => Err(SendFailure {
                        detail: format!("{detail}；未发送收尾未能保存：{finalization}"),
                        not_sent: None,
                    }),
                };
            }
        };
        self.inner.handed_to_transport = true;
        let packet = match session
            .request_guarded(
                &codec,
                RequestSpec {
                    command: 10945,
                    expected: 10945,
                    effect: Effect::Mutation,
                    timeout: Duration::from_secs(6),
                },
                &values,
                &send_guard,
                cancel,
            )
            .await
        {
            Ok(packet) => packet,
            Err(cause) => {
                let finalized = if cause.outcome == Outcome::NotSent {
                    Some(self.finish_transport_not_sent(&cause, pending, guard))
                } else {
                    None
                };
                return match finalized {
                    Some(Ok(finalization)) => Err(SendFailure {
                        detail: cause.to_string(),
                        not_sent: Some(Box::new(finalization)),
                    }),
                    Some(Err(finalization)) => Err(SendFailure {
                        detail: format!("{cause}；未发送收尾未能保存：{finalization}"),
                        not_sent: None,
                    }),
                    None => Err(SendFailure {
                        detail: cause.to_string(),
                        not_sent: None,
                    }),
                };
            }
        };
        let checked = async {
            if packet.command != 10945
                || !packet.tail.is_empty()
                || packet.sequence <= before_sequence
            {
                return Err("禮包碼应答结构或序号未确认，未重发".into());
            }
            let reply: AckData = serde_json::from_value(packet.data.ok_or("禮包碼应答不完整")?)
                .map_err(|_| "禮包碼应答字段不完整，未重发")?;
            disposition(&reply)?;
            let barrier = Self::wire_ack_barrier(session, &codec, scope, cancel).await?;
            let cache = session.cached().await;
            if cache
                .first()
                .is_none_or(|oldest| oldest.sequence > before_sequence + 1)
                || cache
                    .iter()
                    .filter(|entry| entry.command == 10945 && entry.sequence > before_sequence)
                    .map(|entry| entry.sequence)
                    .collect::<Vec<_>>()
                    != [packet.sequence]
            {
                return Err("禮包碼应答窗口重复、缺失或被截短，原尝试已保留".into());
            }
            let proof = AckProof {
                sequence: packet.sequence,
                before_sequence,
                barrier_sequence: barrier.sequence,
                reply,
            };
            proof.validate()?;
            self.pending(pending, guard)?;
            scope.revalidate(session, cancel).await?;
            scope.last_barrier = barrier.sequence;
            Ok(ValidatedGiftAck { proof })
        }
        .await;
        checked.map_err(|detail| SendFailure {
            detail,
            not_sent: None,
        })
    }
    pub(crate) async fn settle_ack(
        &mut self,
        ack: &ValidatedGiftAck,
        session: &Session,
        scope: &mut Scope,
        guard: &Guard,
        pending: &VerifiedMirrorPending,
        cancel: &CancellationToken,
    ) -> Result<MirrorFinalization, String> {
        self.pending(pending, guard)?;
        scope.revalidate(session, cancel).await?;
        if !self.inner.attempted
            || !self.inner.handed_to_transport
            || self.inner.finished
            || !scope.same(&self.before)
        {
            return Err("禮包碼应答上下文或原始凭据已变化".into());
        }
        let disposition = ack.proof.validate()?;
        let after = self.after(pending, disposition, Some(ack.proof.clone()), None)?;
        self.transition("attempted", disposition.state(), pending, Some(&after))?;
        Ok(self.finalization(&after))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::Path, sync::Arc};
    use tokio::{io::AsyncReadExt, net::TcpListener};

    const NOW: i64 = 1793621877;
    fn code(text: &str) -> CanonicalCode {
        serde_json::from_value(json!(text)).unwrap()
    }
    fn scope(alias: &str, now: i64, rid: u32, server: &str) -> Scope {
        let role = Role {
            rid,
            server_id: server.into(),
            name: "Fixture".into(),
            level: 1,
        };
        let nonce = SessionNonce::generate();
        Scope {
            wire_scope: crate::run_scope::RunScope::synthetic(&role, now, nonce).unwrap(),
            role,
            role_digest: legacy_giftcode::role_digest(rid, server).unwrap(),
            account_digest: crate::spending::identity(alias, "gjx", rid, server).unwrap(),
            started: now,
            day: crate::spending::server_day(now).unwrap(),
            nonce,
            scope_id: uuid::Uuid::new_v4().simple().to_string(),
            role_sequence: 1,
            last_barrier: 1,
        }
    }
    fn path(root: &Path, rid: u32, server: &str) -> PathBuf {
        root.join("giftcode_receipts").join(format!(
            "{}.json",
            legacy_giftcode::role_digest(rid, server).unwrap(),
        ))
    }
    fn reserve(journal: &Journal, guard: &mut Guard, scope: &Scope, text: &str) -> GiftPermit {
        match journal.reserve_giftcode(scope, &code(text), guard).unwrap() {
            GiftAdmission::Reserved(permit) => *permit,
            GiftAdmission::Terminal(_) => panic!("fixture was not reserved"),
        }
    }
    #[test]
    fn generic_day_permit_cannot_bypass_lifetime_or_legacy_mirror_admission() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("journal.sqlite3");
        let journal = Journal::new(&path);
        assert!(journal
            .reserve(
                &scope("fixture", NOW, 7, "ns_300").role_digest,
                FreeAction::GiftCode(code("FIXTURE_ONE")),
                CYCLE,
                NOW,
                &json!({"fixture":true}),
            )
            .is_err());
        assert!(!path.exists());
    }
    #[test]
    fn reserved_crash_is_task_wide_across_days_aliases_and_code_lists_but_role_local() {
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("journal.sqlite3"));
        let mut guard = Guard::acquire(folder.path(), 7, "ns_300").unwrap();
        let first_scope = scope("alias-one", NOW, 7, "ns_300");
        let permit = reserve(&journal, &mut guard, &first_scope, "FIXTURE_ONE");
        drop(permit);
        drop(guard);
        assert!(!path(folder.path(), 7, "ns_300").exists());
        assert!(path(folder.path(), 7, "ns_300")
            .with_extension("lock")
            .exists());
        let other_root = tempfile::tempdir().unwrap();
        let mut other_guard = Guard::acquire(other_root.path(), 7, "ns_300").unwrap();
        let next_scope = scope("new-alias", NOW + 86400, 7, "ns_300");
        assert!(journal
            .reserve_giftcode(&next_scope, &code("UNRELATED_CODE"), &mut other_guard,)
            .is_err());
        other_guard.finish_clean().unwrap();
        let mut different_role = Guard::acquire(folder.path(), 8, "ns_300").unwrap();
        let other_scope = scope("alias-one", NOW + 86400, 8, "ns_300");
        let _other = reserve(&journal, &mut different_role, &other_scope, "FIXTURE_ONE");
    }
    #[test]
    fn mirror_pending_crash_and_foreign_nonce_cannot_be_unwound_or_replayed() {
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("journal.sqlite3"));
        let mut guard = Guard::acquire(folder.path(), 7, "ns_300").unwrap();
        let mut permit = reserve(
            &journal,
            &mut guard,
            &scope("fixture", NOW, 7, "ns_300"),
            "FIXTURE_ONE",
        );
        let pending = guard.prepare(&permit).unwrap();
        let receipt = path(folder.path(), 7, "ns_300");
        let original = std::fs::read(&receipt).unwrap();
        std::fs::write(receipt.with_extension("lock"), b"foreign nonce").unwrap();
        assert!(permit.cancel_before_send(&pending, &guard).is_err());
        assert!(guard.finish_clean().is_err());
        drop(permit);
        drop(guard);
        assert_eq!(std::fs::read(&receipt).unwrap(), original);
        assert_eq!(
            std::fs::read(receipt.with_extension("lock")).unwrap(),
            b"foreign nonce"
        );
    }
    #[test]
    fn attempted_before_transport_crash_preserves_receipt_map_lock_and_restart_fence() {
        let folder = tempfile::tempdir().unwrap();
        let journal_path = folder.path().join("journal.sqlite3");
        let journal = Journal::new(&journal_path);
        let mut guard = Guard::acquire(folder.path(), 7, "ns_300").unwrap();
        let mut permit = reserve(
            &journal,
            &mut guard,
            &scope("before-crash", NOW, 7, "ns_300"),
            "FIXTURE_ONE",
        );
        let pending = guard.prepare(&permit).unwrap();
        permit
            .transition("reserved", "attempted", &pending, None)
            .unwrap();
        assert!(permit.inner.attempted);
        assert!(!permit.inner.handed_to_transport);
        let database = Connection::open(&journal_path).unwrap();
        let snapshot = || {
            database
                .query_row(
                    "SELECT state,before_json,after_json FROM free_reward_receipts WHERE task='giftcode'",
                    [],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, Option<String>>(2)?,
                        ))
                    },
                )
                .unwrap()
        };
        let original = snapshot();
        let receipt = path(folder.path(), 7, "ns_300");
        let map = std::fs::read(&receipt).unwrap();
        let lock = std::fs::read(receipt.with_extension("lock")).unwrap();
        drop(permit);
        drop(guard);
        assert!(Guard::acquire(folder.path(), 7, "ns_300").is_err());
        let other_root = tempfile::tempdir().unwrap();
        let mut other_guard = Guard::acquire(other_root.path(), 7, "ns_300").unwrap();
        let reopened = Journal::new(&journal_path);
        assert!(reopened
            .reserve_giftcode(
                &scope("next-day-alias", NOW + 86400, 7, "ns_300"),
                &code("UNRELATED_CODE"),
                &mut other_guard,
            )
            .is_err());
        other_guard.finish_clean().unwrap();
        assert_eq!(snapshot(), original);
        assert_eq!(original.0, "attempted");
        assert!(original.2.is_none());
        assert_eq!(std::fs::read(&receipt).unwrap(), map);
        assert_eq!(std::fs::read(receipt.with_extension("lock")).unwrap(), lock,);
    }
    #[test]
    fn only_same_live_prepared_permit_can_cancel_before_transport() {
        for handed in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let journal = Journal::new(&folder.path().join("journal.sqlite3"));
            let mut guard = Guard::acquire(folder.path(), 7, "ns_300").unwrap();
            let mut permit = reserve(
                &journal,
                &mut guard,
                &scope("fixture", NOW, 7, "ns_300"),
                "FIXTURE_ONE",
            );
            let pending = guard.prepare(&permit).unwrap();
            assert!(permit
                .cancel_prepared_before_send(&pending, &guard)
                .is_err());
            permit
                .transition("reserved", "attempted", &pending, None)
                .unwrap();
            assert!(permit.cancel_before_send(&pending, &guard).is_err());
            permit.inner.handed_to_transport = handed;
            let result = permit.cancel_prepared_before_send(&pending, &guard);
            if handed {
                assert!(result.is_err());
                assert!(journal
                    .ensure_clear(
                        &legacy_giftcode::role_digest(7, "ns_300").unwrap(),
                        "giftcode",
                    )
                    .is_err());
            } else {
                let finalization = result.unwrap();
                assert!(permit
                    .cancel_prepared_before_send(&pending, &guard)
                    .is_err());
                guard.finalize(&finalization).unwrap();
                guard.finish_clean().unwrap();
                assert!(journal
                    .ensure_clear(
                        &legacy_giftcode::role_digest(7, "ns_300").unwrap(),
                        "giftcode",
                    )
                    .is_ok());
                assert_eq!(
                    std::fs::read(path(folder.path(), 7, "ns_300")).unwrap(),
                    b"{}",
                );
            }
        }
    }
    #[tokio::test]
    async fn only_actual_transport_not_sent_can_finalize_an_attempted_live_permit() {
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("journal.sqlite3"));
        let mut guard = Guard::acquire(folder.path(), 7, "ns_300").unwrap();
        let mut permit = reserve(
            &journal,
            &mut guard,
            &scope("fixture", NOW, 7, "ns_300"),
            "FIXTURE_ONE",
        );
        let pending = guard.prepare(&permit).unwrap();
        permit
            .transition("reserved", "attempted", &pending, None)
            .unwrap();
        let unknown = crate::transport::Error {
            cause: crate::transport::Cause::Disconnected,
            outcome: Outcome::UnknownWrite,
        };
        assert!(permit
            .finish_transport_not_sent(&unknown, &pending, &guard)
            .is_err());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            let mut byte = [0];
            assert_eq!(stream.read(&mut byte).await.unwrap(), 0);
        });
        let cancel = CancellationToken::new();
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let session = Session::connect(
            address,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        cancel.cancel();
        permit.inner.handed_to_transport = true;
        let failure = session
            .request(
                &codec,
                RequestSpec {
                    command: 10945,
                    expected: 10945,
                    effect: Effect::Mutation,
                    timeout: Duration::from_secs(1),
                },
                &json!({"card_id":"FIXTURE_ONE"}),
                &cancel,
            )
            .await
            .unwrap_err();
        assert_eq!(failure.outcome, Outcome::NotSent);
        let finalized = permit
            .finish_transport_not_sent(&failure, &pending, &guard)
            .unwrap();
        guard.finalize(&finalized).unwrap();
        guard.finish_clean().unwrap();
        session.close().await;
        server.await.unwrap();
        let reopened = Journal::new(&journal.path);
        assert!(reopened
            .ensure_clear(
                &legacy_giftcode::role_digest(7, "ns_300").unwrap(),
                "giftcode",
            )
            .is_ok());
        assert_eq!(
            std::fs::read(path(folder.path(), 7, "ns_300")).unwrap(),
            b"{}"
        );
    }
    #[test]
    fn ack_parser_rejects_boolean_bad_type_extra_fields_and_unknown_codes() {
        for reply in [
            json!(null),
            json!({}),
            json!({"code":true,"msg":""}),
            json!({"code":1}),
            json!({"code":256,"msg":""}),
            json!({"code":1,"msg":1}),
            json!({"code":1,"msg":"","extra":1}),
        ] {
            assert!(serde_json::from_value::<AckData>(reply).is_err());
        }
        for code in [2, 255] {
            assert!(disposition(&AckData {
                code,
                msg: String::new()
            })
            .is_err());
        }
        assert_eq!(
            disposition(&AckData {
                code: 0,
                msg: "already fixture 已经领取过该礼包".into(),
            })
            .unwrap(),
            Disposition::Rejected
        );
    }
    #[test]
    fn original_receipt_and_mirror_history_corruption_are_not_reinterpreted_as_empty() {
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("journal.sqlite3"));
        let mut guard = Guard::acquire(folder.path(), 7, "ns_300").unwrap();
        let role = scope("fixture", NOW, 7, "ns_300");
        let mut permit = reserve(&journal, &mut guard, &role, "FIXTURE_ONE");
        let pending = guard.prepare(&permit).unwrap();
        let finalization = permit.cancel_before_send(&pending, &guard).unwrap();
        guard.finalize(&finalization).unwrap();
        guard.finish_clean().unwrap();
        let db = Connection::open(&journal.path).unwrap();
        let mut bad: Value = serde_json::from_str(
            &db.query_row(
                "SELECT before_json FROM free_reward_receipts WHERE task='giftcode'",
                [],
                |row| row.get::<_, String>(0),
            )
            .unwrap(),
        )
        .unwrap();
        bad["originalMap"]["path"] = json!("wrong/giftcode_receipts/other-role.json");
        db.execute(
            "UPDATE free_reward_receipts SET before_json=? WHERE task='giftcode'",
            [serde_json::to_string(&bad).unwrap()],
        )
        .unwrap();
        let before = std::fs::read(path(folder.path(), 7, "ns_300")).unwrap();
        let next = Guard::acquire(folder.path(), 7, "ns_300").unwrap();
        assert!(journal.import_giftcode_terminals(&next).is_err());
        assert_eq!(
            std::fs::read(path(folder.path(), 7, "ns_300")).unwrap(),
            before
        );
    }
    #[test]
    fn sqlite_busy_before_admission_never_creates_pending_or_wire_permission() {
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("journal.sqlite3"));
        let mut seed = journal
            .reserve(
                &scope("seed", NOW, 7, "ns_300").account_digest,
                FreeAction::Sign,
                "schema-seed",
                NOW,
                &json!({"fixture":true}),
            )
            .unwrap();
        seed.cancel_unsent().unwrap();
        let db = Connection::open(&journal.path).unwrap();
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        let mut guard = Guard::acquire(folder.path(), 7, "ns_300").unwrap();
        assert!(journal
            .reserve_giftcode(
                &scope("fixture", NOW, 7, "ns_300"),
                &code("FIXTURE_ONE"),
                &mut guard,
            )
            .is_err());
        assert!(!path(folder.path(), 7, "ns_300").exists());
        guard.finish_clean().unwrap();
        db.execute_batch("ROLLBACK").unwrap();
        assert_eq!(
            Connection::open(&journal.path)
                .unwrap()
                .query_row(
                    "SELECT COUNT(*) FROM free_reward_receipts WHERE task='giftcode'",
                    [],
                    |row| row.get::<_, usize>(0),
                )
                .unwrap(),
            0
        );
    }
    #[test]
    fn ambiguous_database_reservation_abort_retains_owned_exclusion_lock() {
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("journal.sqlite3"));
        let mut guard = Guard::acquire(folder.path(), 7, "ns_300").unwrap();
        journal.import_giftcode_terminals(&guard).unwrap();
        Connection::open(&journal.path)
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER deny_gift_reservation BEFORE INSERT ON free_reward_receipts
             WHEN NEW.task='giftcode'
             BEGIN SELECT RAISE(ABORT,'synthetic reservation failure'); END;",
            )
            .unwrap();
        assert!(journal
            .reserve_giftcode(
                &scope("fixture", NOW, 7, "ns_300"),
                &code("FIXTURE_ONE"),
                &mut guard,
            )
            .is_err());
        assert!(guard.finish_clean().is_err());
        drop(guard);
        assert!(path(folder.path(), 7, "ns_300")
            .with_extension("lock")
            .exists());
        assert!(!path(folder.path(), 7, "ns_300").exists());
        assert_eq!(
            Connection::open(&journal.path)
                .unwrap()
                .query_row(
                    "SELECT COUNT(*) FROM free_reward_receipts WHERE task='giftcode'",
                    [],
                    |row| row.get::<_, usize>(0),
                )
                .unwrap(),
            0
        );
    }
}

pub(super) fn validate_transfer(db:&Transaction<'_>)->Result<(),String>{
 let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name IN ('giftcode_lifetime_outcomes_v1','giftcode_attempt_mirrors_v1'))",[],|r|r.get(0)).map_err(|_|error())?;if !exists{return Ok(());}schema(db)?;
 let mut s=db.prepare("SELECT role_digest FROM giftcode_lifetime_outcomes_v1 UNION SELECT role_digest FROM giftcode_attempt_mirrors_v1 UNION SELECT identity FROM free_reward_receipts WHERE task='giftcode'").map_err(|_|error())?;
 let roles=s.query_map([],|r|r.get::<_,String>(0)).map_err(|_|error())?.collect::<rusqlite::Result<Vec<_>>>().map_err(|_|error())?;if roles.len()>100000{return Err(error());}for role in roles{if !identity_valid(&role){return Err(error());}histories(db,&role)?;lifetimes(db,&role)?;}Ok(())
}
