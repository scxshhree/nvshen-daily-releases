//! Queries and mutations stay on the original Session, using bundled packet shapes.
use super::*;
use crate::{
    codec::Codec,
    run_scope::{Constraints, NativeClockUse, RunScope},
    transport::{Effect, Outcome, Packet, RequestSpec, Session},
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio_util::sync::CancellationToken;
pub(crate) struct Port<'a> {
    session: &'a Session,
    codec: &'a Codec,
    admission: admission::Admission,
    cancel: CancellationToken,
}
impl<'a> Port<'a> {
    pub(crate) fn new(
        session: &'a Session,
        admission: admission::Admission,
        cancel: CancellationToken,
    ) -> Result<Self> {
        if session.scope_nonce() != admission.nonce() {
            return Err(bad());
        }
        admission.current()?;
        Ok(Self {
            session,
            codec: Codec::bundled().map_err(|_| bad())?,
            admission,
            cancel,
        })
    }
    fn current(&self) -> Result<()> {
        if self.cancel.is_cancelled()
            || !self.session.is_connected()
            || self.session.scope_nonce() != self.admission.nonce()
        {
            return Err("布阵原连接已结束".into());
        }
        self.admission.current()
    }
    async fn current_role(&self) -> Result<(u64, Value)> {
        let packet = self.session.latest_role().await.ok_or_else(bad)?;
        let value = self.decoded(&packet, 10301)?;
        let role = self.admission.role();
        if n(&value, "rid")? != role.rid
            || value["srv_id"] != role.server_id
            || value["name"] != role.name
        {
            return Err("原连接当前角色已变化，未混用布阵".into());
        }
        Ok((packet.sequence, value))
    }
    async fn identity(&self) -> Result<()> {
        self.current_role().await.map(|_| ())
    }
    fn decoded(&self, p: &Packet, command: u16) -> Result<Value> {
        if p.command != command || !p.tail.is_empty() {
            return Err(bad());
        }
        let decoded = self.codec.decode(command, &p.body).map_err(|_| bad())?;
        if !decoded.tail.is_empty() || p.data.as_ref() != Some(&decoded.data) {
            return Err(bad());
        }
        Ok(decoded.data)
    }
    async fn frames(&self, command: u16, expected: u16, body: Value) -> Result<Vec<Value>> {
        self.current()?;
        self.identity().await?;
        if !matches!(
            command,
            11025 | 11211 | 25210 | 28612 | 28613 | 20604 | 24100
        ) {
            return Err(bad());
        }
        let before = self.session.cached().await;
        let floor = before.last().map_or(0, |p| p.sequence);
        let first = self
            .session
            .request(
                self.codec,
                RequestSpec {
                    command,
                    expected,
                    effect: Effect::ReadOnly,
                    timeout: Duration::from_secs(6),
                },
                &body,
                &self.cancel,
            )
            .await
            .map_err(|e| format!("布阵读取 {command}→{expected} 失败：{e}"))?;
        self.decoded(&first, expected)?;
        let start = tokio::time::Instant::now();
        let mut changed = start;
        let mut last = first.sequence;
        let packets = loop {
            tokio::select! {biased;_=self.cancel.cancelled()=>return Err("布阵查询已停止".into()),_=tokio::time::sleep(Duration::from_millis(30))=>{}}
            if self.cancel.is_cancelled() || !self.session.is_connected() {
                return Err("布阵原连接已结束".into());
            }
            let all = self.session.cached().await;
            if all
                .first()
                .is_some_and(|p| p.sequence > floor.saturating_add(1))
            {
                return Err("布阵读取窗口不完整".into());
            }
            let latest = all
                .iter()
                .filter(|p| p.sequence > floor && p.command == expected)
                .map(|p| p.sequence)
                .max()
                .ok_or_else(bad)?;
            if latest != last {
                last = latest;
                changed = tokio::time::Instant::now();
            }
            if changed.elapsed() >= Duration::from_millis(250) {
                break all;
            }
            if start.elapsed() >= Duration::from_secs(6) {
                return Err("布阵分包未稳定，未采用部分数据".into());
            }
        };
        let values = packets
            .iter()
            .filter(|p| p.sequence > floor && p.command == expected)
            .map(|p| self.decoded(p, expected))
            .collect::<Result<Vec<_>>>()?;
        if values.is_empty() {
            return Err(bad());
        }
        self.identity().await?;
        self.current()?;
        Ok(values)
    }
    async fn read(&self, command: u16, expected: u16, body: Value) -> Result<Value> {
        let rows = self.frames(command, expected, body).await?;
        let first = rows.first().ok_or_else(bad)?;
        if rows.iter().any(|r| r != first) {
            return Err("同次布阵查询收到不一致回包，请重新读取".into());
        }
        Ok(first.clone())
    }
    pub(crate) async fn state(&self, mode: Mode) -> Result<State> {
        let (command, body) = mode.query();
        let value = self.read(command, command, body).await?;
        State::parse(mode, &value)
    }
    async fn roster(&self, mode: Mode) -> Result<Vec<Hero>> {
        let command = if mode.flagged() { 28613 } else { 11025 };
        let packets = self.frames(command, command, json!({})).await?;
        roster_rows(mode, packets)
    }
    pub(crate) async fn hallows(&self) -> Result<Vec<Hallow>> {
        hallows_rows(&self.read(24100, 24100, json!({})).await?)
    }
}

pub(crate) fn roster_rows(mode: Mode, packets: Vec<Value>) -> Result<Vec<Hero>> {
        let mut rows = BTreeMap::<(u8, u32), Value>::new();
        let mut header = None;
        for value in packets {
            if !mode.flagged() {
                let h = (
                    n(&value, "num")?,
                    n(&value, "buy_num")?,
                    n(&value, "sort_type")?,
                );
                if header.replace(h).is_some_and(|old| old != h) {
                    return Err(bad());
                }
            }
            let mut seen = BTreeSet::new();
            for row in value["partners"].as_array().ok_or_else(bad)? {
                let id = n(row, "partner_id")?;
                let flag = if mode.flagged() {
                    u8::try_from(n(row, "flag")?).map_err(|_| bad())?
                } else {
                    0
                };
                if id == 0 || flag > 1 || !seen.insert((flag, id)) {
                    return Err(bad());
                }
                if rows
                    .insert((flag, id), row.clone())
                    .is_some_and(|old| old != *row)
                {
                    return Err("伙伴分包身份冲突，未使用部分阵容".into());
                }
            }
        }
        let mut heroes = Vec::new();
        for ((flag, id), row) in rows {
            if mode.flagged() {
                let hp = n(&row, "hp_per")?;
                if hp > 100 {
                    return Err(bad());
                }
                if hp == 0 {
                    continue;
                }
            }
            let bid = n(&row, "bid")?;
            if bid == 0 {
                return Err(bad());
            }
            heroes.push(Hero {
                id,
                flag,
                bid,
                level: u16::try_from(n(&row, "lev")?).map_err(|_| bad())?,
                star: u8::try_from(n(&row, "star")?).map_err(|_| bad())?,
                power: n(&row, "power")?,
                name: rules()["partners"][bid.to_string()]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("伙伴{bid}")),
            });
        }
        heroes.sort_by_key(|h| {
            (
                std::cmp::Reverse(h.star),
                std::cmp::Reverse(h.power),
                std::cmp::Reverse(h.level),
                h.flag,
                h.id,
            )
        });
        Ok(heroes)
}

pub(crate) fn hallows_rows(value: &Value) -> Result<Vec<Hallow>> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for row in value["hallows"].as_array().ok_or_else(bad)? {
            let id = n(row, "id")?;
            if id == 0 || !seen.insert(id) {
                return Err(bad());
            }
            out.push(Hallow {
                id,
                step: n(row, "step")?,
                name: rules()["hallows"][id.to_string()]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("星舰{id}")),
            });
        }
        Ok(out)
}

impl Port<'_> {
    async fn level(&self) -> Result<u16> {
        self.current()?;
        let (role_sequence, role) = self.current_role().await?;
        let assets = self.session.latest_assets().await
            .and_then(|snapshot| snapshot.data)
            .filter(crate::login::gateway::valid_assets)
            .ok_or("当前连接没有完整的角色资产，无法核对布阵等级")?;
        let level = u16::try_from(n(&assets, "lev")?)
            .ok()
            .filter(|v| *v > 0)
            .ok_or_else(bad)?;
        self.current()?;
        if n(&role, "lev")? != u32::from(level) || self.session.native_role_sequence() != role_sequence {
            return Err("当前角色与资产记录的等级或身份已变化，请重新查询布阵".into());
        }
        Ok(level)
    }
    pub(crate) async fn editor(&self, input: &Input) -> Result<Editor> {
        let state = self.state(input.mode).await?;
        let (heroes, hallows, level) = if input.mode.editable() {
            (
                self.roster(input.mode).await?,
                self.hallows().await?,
                self.level().await?,
            )
        } else {
            (vec![], vec![], 0)
        };
        let receipts = receipts::read(self.admission.journal(), input.rid, &input.server_id)?;
        self.current()?;
        Ok(Editor {
            generation: input.generation,
            role: self.admission.role().clone(),
            revision: input.revision.clone(),
            state,
            heroes,
            hallows,
            forms: forms(),
            level,
            receipts,
        })
    }
    pub(crate) async fn preview(&self, request: &Apply) -> Result<State> {
        if request.base.mode != request.input.mode {
            return Err(bad());
        }
        let target = request.base.target(&request.target)?;
        let current = self.state(request.input.mode).await?;
        if current != request.base {
            return Err("当前阵容已变化，请重新查询和预览".into());
        }
        let heroes = self.roster(request.input.mode).await?;
        let hallows = self.hallows().await?;
        let level = self.level().await?;
        validate_owned(&current, &target, &heroes, &hallows, level)?;
        self.current()?;
        Ok(target)
    }
    pub(crate) async fn apply(&self, request: &Apply) -> Result<Applied> {
        let target = self.preview(request).await?;
        if target == request.base {
            return Ok(Applied {
                state: target,
                changed: false,
                receipt: None,
                detail: "预览与当前阵容一致，未重复保存".into(),
            });
        }
        if self.state(request.input.mode).await? != request.base {
            return Err("保存前原阵容已变化，未覆盖".into());
        }
        self.current()?;
        let clock = self
            .session
            .observe_clock_for(&self.cancel, NativeClockUse::MutationPreparation)
            .await
            .map_err(|e| e.to_string())?;
        let now = clock
            .server_time_for(self.session, NativeClockUse::MutationPreparation)
            .map_err(|e| e.to_string())?;
        let scope = RunScope::from_native(self.session, self.admission.role(), now, &clock)?;
        let constraints = Constraints::role_day();
        constraints.hold_formation(self.admission.clone())?;
        let guard = self
            .session
            .prepare_mutation_guard(&scope, &constraints, &self.cancel)
            .await
            .map_err(|e| e.to_string())?;
        self.current()?;
        let pending = Arc::new(Mutex::new(receipts::Pending::reserve(
            self.admission.journal(),
            request.input.rid,
            &request.input.server_id,
            self.admission.account(),
            self.admission.channel(),
            &request.base,
            &target,
            now,
        )?));
        let id = pending.lock().map_err(|_| bad())?.id.clone();
        self.admission.arm(self.codec, &target, pending.clone())?;
        let command = target.mode.command()?;
        let sent = self
            .session
            .request_guarded(
                self.codec,
                RequestSpec {
                    command,
                    expected: command,
                    effect: Effect::Mutation,
                    timeout: Duration::from_secs(6),
                },
                &target.body()?,
                &guard,
                &self.cancel,
            )
            .await;
        let packet = match sent {
            Ok(packet) => packet,
            Err(error) => {
                if error.outcome == Outcome::NotSent {
                    pending.lock().map_err(|_| bad())?.finish("notSent")?;
                }
                return Err(format!("布阵保存未完成：{error}；原尝试保留，未重发"));
            }
        };
        let ack = self.decoded(&packet, command)?;
        let field = if command == 28611 { "flag" } else { "code" };
        let code = n(&ack, field)?;
        if command == 11212 && ack["type"] != request.input.mode.spec()["type"] {
            return Err("阵容应答玩法不符，结果未知，未重发".into());
        }
        if code != 1 {
            pending.lock().map_err(|_| bad())?.finish("rejected")?;
            return Err("服务器拒绝阵容保存，原记录保留，未重发".into());
        }
        let after = self.state(request.input.mode).await?;
        if after != target {
            return Err("保存后的同玩法阵容未独立确认，原尝试保留，未重发".into());
        }
        self.current()?;
        pending.lock().map_err(|_| bad())?.finish("confirmed")?;
        Ok(Applied {
            state: after,
            changed: true,
            receipt: Some(id),
            detail: "已独立查询确认阵容保存".into(),
        })
    }
}
