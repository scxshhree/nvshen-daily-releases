use super::*;
use crate::{
    accounts::AccountGuard,
    assets::SessionNonce,
    economic_callers::ExecutionAdmission,
    free_rewards::{Kind, Observation, ObservationState, ResultSummary},
    run_scope::{Constraints, NativeClockUse, RunScope},
    transport::labyrinth_native::{LabyrinthRoute, MerchantShelf},
};
use serde_json::json;
use std::time::{Duration, Instant};
use uuid::Uuid;

const CHANGED: &str = "迷宫商店预览已失效，请重新查看";
const TASK: &str = "labyrinth_merchant";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabyrinthMerchantRow {
    pub id: u32,
    pub item_id: u32,
    pub name: String,
    pub amount: u32,
    pub currency: String,
    pub price: u32,
    pub sold: bool,
    pub buyable: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabyrinthMerchantSnapshot {
    pub offer_id: Uuid,
    pub rows: Vec<LabyrinthMerchantRow>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabyrinthMerchantPurchase {
    pub outcome: ResultSummary,
    pub history_id: Option<String>,
}

pub(super) struct Offer {
    id: Uuid,
    created: Instant,
    operation_revision: u64,
    generation: u64,
    role: Role,
    account: AccountGuard,
    revision: Option<String>,
    nonce: SessionNonce,
    shelf: MerchantShelf,
}

struct Finish<'a>(&'a LoginService, &'a Operation);
impl Drop for Finish<'_> {
    fn drop(&mut self) {
        self.0.finish(self.1);
    }
}

impl LoginService {
    pub async fn labyrinth_merchant_snapshot(
        &self, generation: u64, rid: u32, server_id: String, execution: ExecutionAdmission,
        expected: u64,
    ) -> Result<LabyrinthMerchantSnapshot, String> {
        let operation = self.begin_owned_if_current(false, PAGE_REQUEST.try_with(|id| *id).ok(), Some(expected))?;
        let _finish = Finish(self, &operation);
        *self.labyrinth_merchant_offer.lock().map_err(|_| CHANGED)? = None;
        let held = self.context.lock().await;
        let (context, role, account, session) = merchant_context(&held, generation, rid, &server_id)?;
        self.merchant_preflight(context, role, account, &operation, &execution).await?;
        let (scope, clock) = merchant_scope(session, role, &operation.cancel).await?;
        let admission = self.bind_labyrinth_merchant(
            context, &operation, &execution, &scope, &clock, &Constraints::role_day(), false,
        )?;
        let report = Box::pin(session.run_labyrinth_route(admission.clone(), &operation.cancel, LabyrinthRoute::MerchantRead))
            .await.map_err(|error| error.to_string())?;
        let (shelf, clear) = report.merchant_shelf.ok_or_else(|| report.stopped.unwrap_or_else(|| CHANGED.into()))?;
        let purchase_allowed = clear && execution.labyrinth_original()?.source().is_some();
        let rows = shelf.shop.catalog.iter().map(|(&id, row)| {
            let item_id = crate::labyrinth::uint(row, "bid")?;
            let sold = row["is_buy"] == 1;
            Ok(LabyrinthMerchantRow {
                id, item_id, name: crate::inventory::item_name(item_id),
                amount: crate::labyrinth::uint(row, "num")?,
                currency: crate::inventory::item_name(crate::labyrinth::uint(row, "pay_type")?),
                price: crate::labyrinth::uint(row, "pay_val")?, sold,
                buyable: purchase_allowed && !sold && id <= u32::from(u8::MAX),
            })
        }).collect::<Result<Vec<_>, String>>()?;
        admission.current()?;
        self.active(&operation)?;
        let id = Uuid::new_v4();
        if rows.iter().any(|row| row.buyable) {
            *self.labyrinth_merchant_offer.lock().map_err(|_| CHANGED)? = Some(Offer {
                id, created: Instant::now(), operation_revision: operation.generation, generation,
                role: role.clone(), account: account.clone(), revision: execution.settings_revision().map(str::to_owned),
                nonce: session.scope_nonce(), shelf,
            });
        }
        Ok(LabyrinthMerchantSnapshot { offer_id: id, rows })
    }

    pub async fn labyrinth_merchant_buy(
        &self, generation: u64, rid: u32, server_id: String, execution: ExecutionAdmission,
        expected: u64, offer_id: Uuid, row_id: u32,
    ) -> Result<LabyrinthMerchantPurchase, String> {
        let offer = {
            let mut held = self.labyrinth_merchant_offer.lock().map_err(|_| CHANGED)?;
            if held.as_ref().is_none_or(|offer| offer.id != offer_id) { return Err(CHANGED.into()); }
            held.take().ok_or(CHANGED)?
        };
        if offer.created.elapsed() >= Duration::from_secs(120) || offer.operation_revision != expected
            || offer.generation != generation || offer.role.rid != rid || offer.role.server_id != server_id
            || offer.revision.as_deref() != execution.settings_revision() || offer.shelf.shop.target(row_id).is_err()
        {
            return Err(CHANGED.into());
        }
        let target = offer.shelf.shop.target(row_id)?;
        let item_id = crate::labyrinth::uint(target, "bid")?;
        let amount = crate::labyrinth::uint(target, "num")?;
        let currency_id = crate::labyrinth::uint(target, "pay_type")?;
        let price = crate::labyrinth::uint(target, "pay_val")?;
        let operation = self.begin_owned_if_current(false, PAGE_REQUEST.try_with(|id| *id).ok(), Some(expected))?;
        let _finish = Finish(self, &operation);
        let mut held = self.context.lock().await;
        let (context, role, account, session) = merchant_context(&held, generation, rid, &server_id)?;
        if *role != offer.role || session.scope_nonce() != offer.nonce
            || !account.same_saved_row(&offer.account).map_err(|error| error.to_string())?
        {
            return Err(CHANGED.into());
        }
        self.merchant_preflight(context, role, account, &operation, &execution).await?;
        let (scope, clock) = merchant_scope(session, role, &operation.cancel).await?;
        let admission = self.bind_labyrinth_merchant(
            context, &operation, &execution, &scope, &clock, &Constraints::role_day(), true,
        )?;
        if admission.day().map_err(|error| error.to_string())? != offer.shelf.day {
            return Err(CHANGED.into());
        }
        let role = role.clone();
        let report = Box::pin(session.run_labyrinth_route(admission.clone(), &operation.cancel,
            LabyrinthRoute::MerchantBuy { offer: offer.shelf, row_id })).await;
        let (bought, pending, attempted, spent, stopped) = match report {
            Ok(report) => (report.merchant_bought, report.pending, report.merchant_attempted(), report.merchant_spending_summary(), report.stopped),
            Err(error) if error.outcome != crate::transport::Outcome::NotSent =>
                (false, true, true, None, Some(error.to_string())),
            Err(error) => return Err(error.to_string()),
        };
        if attempted {
            if let Some(context) = held.as_mut() {
                context.assets = None;
            }
        }
        let unknown = attempted && !bought;
        let kind = if bought { Kind::Completed } else if pending || unknown { Kind::Pending } else { Kind::Failed };
        let detail = if bought {
            format!("已确认取得 {} × {}，扣除 {} × {}",
                crate::inventory::item_name(item_id), amount, crate::inventory::item_name(currency_id), price)
        } else if pending || unknown {
            "原购买或迷宫交易待核实，未重复购买".to_owned()
        } else {
            stopped.unwrap_or_else(|| "迷宫货架、余额或消费条件已变化，未发送购买".into())
        };
        let result = ResultSummary {
            task: TASK, kind, done: usize::from(bought), remaining_rewards: usize::from(pending || unknown),
            observations: vec![Observation {
                label: "迷宫商人".into(), detail: detail.clone(),
                state: if bought { ObservationState::Info } else if pending || unknown { ObservationState::Pending } else { ObservationState::Failed },
            }],
            detail, evidence: vec![json!({"rowId":row_id,"itemId":item_id,"amount":amount,
                "currencyId":currency_id,"price":price,"settlement":spent,"unknownWrite":unknown})],
        };
        let mut batch = crate::tasks::Batch {
            role, generation, resources: None, results: vec![result], remaining: vec![],
            stop_reason: None, history_id: None, history_error: None, inventory: None, recruit180: vec![],
        };
        let history_id = if attempted || bought {
            let record = crate::history::Record::from_batch(&batch);
            let path = execution.reward_admission().journal_path.with_file_name("run-history-v1.sqlite3");
            if crate::history::Store::new(&path).append(&record).is_ok() {
                Some(record.id)
            } else {
                batch.results[0].detail.push_str("；执行历史未能保存，原交易收据保留");
                None
            }
        } else { None };
        Ok(LabyrinthMerchantPurchase { outcome: batch.results.pop().ok_or(CHANGED)?, history_id })
    }

    async fn merchant_preflight(
        &self, context: &Context, role: &Role, account: &AccountGuard, operation: &Operation,
        execution: &ExecutionAdmission,
    ) -> Result<(), String> {
        self.active(operation)?;
        super::super::legacy_process::ensure_absent()?;
        execution.labyrinth_account_preflight(account, &context.account, context.channel.id(), role)?;
        self.check_policy_for(operation, Some(account)).await?;
        self.license.lock().await.check(&context.account, role, chrono::Utc::now().timestamp())
            .map_err(|error| error.to_string())?;
        self.active(operation)
    }
}

fn merchant_context<'a>(
    held: &'a Option<Context>, generation: u64, rid: u32, server_id: &str,
) -> Result<(&'a Context, &'a Role, &'a AccountGuard, &'a Session), String> {
    let context = held.as_ref().filter(|context| context.generation == generation).ok_or(CHANGED)?;
    let role = context.selected.as_ref().filter(|role| role.rid == rid && role.server_id == server_id).ok_or(CHANGED)?;
    let account = context.account_guard.as_ref().ok_or("请连接已保存的绑定角色")?;
    let session = context.session.as_ref().filter(|session| session.is_connected()).ok_or("迷宫商店原连接已关闭")?;
    Ok((context, role, account, session))
}

async fn merchant_scope(
    session: &Session, role: &Role, cancel: &CancellationToken,
) -> Result<(RunScope, crate::run_scope::NativeTime), String> {
    session.request(crate::codec::Codec::bundled().map_err(|error| error.to_string())?,
        crate::transport::RequestSpec {
            command: 10300, expected: 10301, effect: crate::transport::Effect::ReadOnly, timeout: Duration::from_secs(6),
        }, &json!({}), cancel).await.map_err(|error| error.to_string())?;
    let clock = session.observe_clock_for(cancel, NativeClockUse::MutationPreparation).await.map_err(|error| error.to_string())?;
    let now = clock.server_time_for(session, NativeClockUse::MutationPreparation).map_err(|error| error.to_string())?;
    Ok((RunScope::from_native(session, role, now, &clock)?, clock))
}
