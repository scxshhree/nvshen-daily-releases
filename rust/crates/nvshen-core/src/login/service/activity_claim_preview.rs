use super::*;
use crate::{accounts::AccountGuard, assets::SessionNonce, economic_callers::ExecutionAdmission, festivalclaim::{Event, ManualActivityTier}};
use std::{collections::BTreeMap, time::{Duration, Instant}};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimPreview {
    token: Option<uuid::Uuid>,
    rows: Vec<ClaimPreviewRow>,
    preview_only: bool,
}

#[derive(Serialize)]
struct ClaimPreviewRow {
    bid: u32,
    title: String,
    available: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    aim: Option<u32>,
}

#[derive(Clone)]
pub(crate) struct Selection {
    events: BTreeMap<u32, (Event, Option<u32>)>,
    day: i64,
    manual: Option<(ManualActivityTier, Option<u32>, u64)>,
}

impl Selection {
    pub(crate) fn bids(&self) -> Vec<u32> { self.events.keys().copied().collect() }
    pub(crate) fn manual_tier(&self) -> Option<(ManualActivityTier, Option<u32>)> {
        self.manual.map(|(tier, level, _)| (tier, level))
    }
    pub(crate) fn check_epoch(&self, epoch: u64) -> Result<(), String> {
        if self.manual.is_some_and(|(_, _, expected)| expected != epoch) {
            return Err("手动领奖活动目录已变化，请重新预览".into());
        }
        Ok(())
    }

    pub(crate) fn check_catalog(&self, catalog: &crate::festivalclaim::Catalog, at: u32) -> Result<(), String> {
        if crate::spending::server_day(i64::from(at)).ok() != Some(self.day) {
            return Err("活动领奖预览已跨日，请重新读取".into());
        }
        for (bid, (old, end)) in &self.events {
            let current = catalog.events.get(bid).ok_or("确认过的活动已结束，请重新预览")?;
            if !old.same_identity(current) || current.remain > old.remain
                || (old.remain > 0 && current.remain == 0)
                || end.is_some_and(|end| at >= end)
                || old.raw.get("reward_title") != current.raw.get("reward_title")
            {
                return Err("确认过的活动批次已变化，请重新预览".into());
            }
        }
        Ok(())
    }

    pub(crate) fn expiry(&self, bid: u32) -> Option<u32> {
        self.events.get(&bid).and_then(|(_, end)| *end)
    }
}

pub(super) struct Confirmation {
    token: uuid::Uuid,
    created: Instant,
    operation_revision: u64,
    generation: u64,
    role: Role,
    account: AccountGuard,
    revision: Option<String>,
    nonce: SessionNonce,
    epoch: u64,
    selection: Selection,
}

pub(super) struct PreviewRows {
    rows: Vec<ClaimPreviewRow>,
    selection: Selection,
}

impl PreviewRows {
    pub(super) fn record(&mut self, stage: &super::festivalclaim_scope::StageScope, available: usize) -> Result<(), String> {
        self.record_native(stage, available, None)
    }

    pub(super) fn record_native(&mut self, stage: &super::festivalclaim_scope::StageScope, available: usize, level: Option<u32>) -> Result<(), String> {
        if available == 0 { return Ok(()); }
        let event = stage.stage().event.as_ref().ok_or("预览奖励缺少活动身份")?;
        let end = stage.absolute_expiry()?;
        let aim = match (stage.stage().route.manual_tier(), self.selection.manual) {
            (Some(tier), Some((expected, _, epoch))) if tier == expected && tier.accepts(event)
                && available == 1 && self.rows.is_empty()
                && level.is_some() == (tier.read_command() == Some(30801)) => {
                    self.selection.manual = Some((tier, level, epoch));
                    Some(tier.aim)
                }
            (None, None) => None,
            _ => return Err("手动活动预览未返回原档位或活动等级".into()),
        };
        if let Some(row) = self.rows.iter_mut().find(|row| row.bid == event.bid) {
            let stamped = self.selection.events.get_mut(&event.bid).ok_or("活动预览范围不完整")?;
            if !stamped.0.same_identity(event) { return Err("活动预览期间批次已变化".into()); }
            stamped.1 = stamped.1.into_iter().chain(end).min();
            row.available = row.available.checked_add(available).ok_or("活动奖励数超出范围")?;
        } else {
            let title=crate::activities::plain(event.raw["title"].as_str().ok_or("缺少活动标题")?);
            if title.is_empty() { return Err("缺少活动标题".into()); }
            self.rows.push(ClaimPreviewRow { bid:event.bid, title, available, aim });
            self.selection.events.insert(event.bid,(event.clone(),end));
        }
        Ok(())
    }
}

impl LoginService {
    pub async fn preview_activity_claims(
        &self, generation: u64, rid: u32, server_id: String,
        execution: ExecutionAdmission, expected: u64, requested_bids: Option<Vec<u32>>,
        requested_tier: Option<ManualActivityTier>,
    ) -> Result<ClaimPreview, String> {
        let operation = self.begin_owned_if_current(false, PAGE_REQUEST.try_with(|id| *id).ok(), Some(expected))?;
        let result = Box::pin(async {
            *self.activity_claim_confirmation.lock().map_err(|_| "活动预览不可用")? = None;
            let context = self.context.lock().await;
            let context = context.as_ref().filter(|context|context.generation == generation)
                .ok_or("活动连接已变化")?;
            let role = context.selected.as_ref().filter(|role|role.rid == rid && role.server_id==server_id)
                .ok_or("活动角色已变化")?;
            let account = context.account_guard.as_ref().ok_or("请连接已保存的绑定角色")?;
            let session = context.session.as_ref().filter(|session|session.is_connected()).ok_or("活动连接不可用")?;
            let saved = execution.activity_entry_binding("actclaim")?;
            let preview_only = !saved.options().writes() || execution.activity_entry_original()?.source().is_none();
            let entry = execution.activity_claim_preview_binding(requested_bids, requested_tier)?;
            if entry.options().no_query() { return Ok(ClaimPreview { token:None, rows:vec![], preview_only }); }
            self.check_policy_for(&operation,Some(account)).await?;
            self.license.lock().await.check(&context.account,role,chrono::Utc::now().timestamp()).map_err(|error|error.to_string())?;
            self.active(&operation)?;
            let epoch=session.activity_epoch();
            let observation=session.observe_clock(&operation.cancel).await.map_err(|error|error.to_string())?;
            let now=observation.server_time(session).map_err(|error|error.to_string())?;
            let day=crate::spending::server_day(now).map_err(|error|error.to_string())?;
            self.phase("loadingActivities");
            let mut found=PreviewRows {rows:vec![], selection:Selection{events:BTreeMap::new(),day,
                manual:requested_tier.map(|tier|(tier,None,epoch))}};
            let result=Box::pin(self.run_festivalclaim_factories(context,&operation,&execution,None,Some(entry),Some(&mut found))).await;
            if result.incomplete || result.summary.done != 0 { return Err(result.summary.detail); }
            self.active(&operation)?;
            let sample=session.observe_clock(&operation.cancel).await.map_err(|error|error.to_string())?;
            let end=sample.server_time(session).map_err(|error|error.to_string())?;
            if end<now || crate::spending::server_day(end).ok()!=Some(day) || session.activity_epoch()!=epoch
                || found.selection.events.values().any(|(_,end_at)| end_at.is_some_and(|at|end>=i64::from(at)))
            { return Err("活动预览期间批次已变化，请重新读取".into()); }
            saved.current()?;
            account.recheck().map_err(|error|error.to_string())?;
            self.active(&operation)?;
            let token=(!preview_only&&!found.rows.is_empty()).then(uuid::Uuid::new_v4);
            if let Some(token)=token{
                let confirmation=Confirmation {
                    token, created:Instant::now(), operation_revision:operation.generation, generation,
                    role:role.clone(), account:account.clone(), revision:execution.settings_revision().map(str::to_owned),
                    nonce:session.scope_nonce(), epoch, selection:found.selection,
                };
                *self.activity_claim_confirmation.lock().map_err(|_| "活动预览不可用")?=Some(confirmation);
            }
            Ok(ClaimPreview{token,rows:found.rows,preview_only})
        }).await;
        self.finish(&operation);
        result
    }

    pub async fn confirm_activity_claims(
        &self, token: uuid::Uuid, generation: u64, rid: u32, server_id: String,
        execution: ExecutionAdmission, expected:u64,
    ) -> Result<crate::tasks::Batch, String> {
        let retained={
            let mut preview=self.activity_claim_confirmation.lock().map_err(|_| "活动预览不可用")?;
            if preview.as_ref().is_none_or(|preview|preview.token!=token) {
                return Err("活动领奖预览已失效，请重新读取".into());
            }
            preview.take().ok_or("活动领奖预览已失效")?
        };
        if retained.created.elapsed()>=Duration::from_secs(120) || retained.operation_revision!=expected
            || retained.generation!=generation || retained.role.rid!=rid || retained.role.server_id!=server_id
            || retained.revision.as_deref()!=execution.settings_revision()
        { return Err("活动预览已过期，或角色、连接、设置已变化".into()); }
        {
            let context=self.context.lock().await;
            let valid=context.as_ref().is_some_and(|context|
                context.generation==generation && context.selected.as_ref()==Some(&retained.role)
                    && context.session.as_ref().is_some_and(|session|session.is_connected()&&session.scope_nonce()==retained.nonce&&session.activity_epoch()==retained.epoch)
                    && context.account_guard.as_ref().is_some_and(|guard|guard.same_saved_row(&retained.account).is_ok_and(|same|same)));
            if !valid {return Err("活动连接、批次或保存账号已变化".into());}
        }
        let execution=execution.for_activity_claim_selection(retained.selection)?;
        self.run_prepared_tasks_after_preparation(vec!["actclaim".into()],generation,rid,server_id,execution,Some(expected)).await
    }
}
