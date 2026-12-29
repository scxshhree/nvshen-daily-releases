use super::{Engine, Kind, ResultSummary};
use crate::{
    login::gateway::Role,
    receipts::FreeAction,
    run_scope::{Constraints, RunScope},
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;

pub(super) const TIERS: [u16; 4] = [25, 50, 75, 100];
#[derive(Deserialize)]
struct Claimed {
    activity_box: Vec<Chest>,
}
#[derive(Deserialize)]
struct Chest {
    activity: u16,
}
pub(super) fn claimed(value: Value) -> Result<BTreeSet<u16>, String> {
    let value: Claimed = serde_json::from_value(value).map_err(|_| "活躍度寶箱已领状态不完整")?;
    Ok(value
        .activity_box
        .into_iter()
        .filter_map(|row| TIERS.contains(&row.activity).then_some(row.activity))
        .collect())
}
impl Engine<'_> {
    pub(super) async fn activity(&self) -> Result<u16, String> {
        self.check()?;
        let packet = self
            .session
            .latest_assets()
            .await
            .ok_or("当前连接没有有效活跃度，未领取宝箱")?;
        let assets = packet
            .data
            .filter(crate::login::gateway::valid_assets)
            .ok_or("当前连接资源状态无效，未领取宝箱")?;
        assets["activity"]
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .ok_or("当前活跃度数值无效，未领取宝箱".into())
    }
    pub async fn chests(&self, dry: bool, upto: u16, role: &Role) -> ResultSummary {
        let scope = async {
            if ![50, 100, 150, 200, 9999].contains(&upto) {
                return Err("活躍度寶箱最高领取档位无效".into());
            }
            if !dry {
                self.receipt_journal().ensure_clear_with_approval(self.identity, "actbox", self.full_approval)?;
            }
            self.basic_scope(role).await
        }
        .await;
        match scope {
            Ok((scope, constraints)) => self.chests_in_scope(dry, upto, &scope, &constraints).await.0,
            Err(cause) => ResultSummary::failure("actbox", cause),
        }
    }
    pub(super) async fn chests_in_scope(
        &self,
        dry: bool,
        upto: u16,
        scope: &RunScope,
        constraints: &Constraints,
    ) -> (ResultSummary, Option<BTreeSet<u16>>) {
        let mut result = ResultSummary::new("actbox");
        let work=async {
            if ![50,100,150,200,9999].contains(&upto) {
                return Err("活躍度寶箱最高领取档位无效".into());
            }
            if !dry {self.receipt_journal().ensure_clear_with_approval(self.identity,"actbox",self.full_approval)?;}
            let mut have=claimed(self.basic_read(scope,constraints,20300).await?)?;
            let cached_activity=self.activity().await?;
            let mut daily=self.basic_read(scope,constraints,10400).await?;
            let (mut activity,mut missing)=super::task_rewards::credited_activity(daily.clone())?;
            let mut checked=self.basic_guard(scope,constraints).await?;
            let due=TIERS.into_iter().filter(|tier|*tier<=upto && *tier<=activity && !have.contains(tier)).collect::<Vec<_>>();
            result.evidence.push(json!({"command":20300,"claimed":have,"activity":activity,"eligible":due,
                "claimUpto":upto,"eligibilitySource":10400,"dailyState":daily,"cachedActivity":cached_activity,
                "creditedActivityLowerBound":true,"missingDailyTasks":missing}));
            if dry {
                let unverified=TIERS.into_iter().filter(|tier|*tier<=upto && *tier>activity && !have.contains(tier)).count();
                result.kind=if missing>0 && unverified>0{Kind::Deferred}else{Kind::Queried};
                result.remaining_rewards=due.len();
                result.detail=format!("日常已提交活跃至少 {activity}，确认宝箱可领 {} 档；仅查询",due.len());
                if result.kind==Kind::Deferred {
                    result.detail.push_str(&format!("；日常列表缺少 {missing} 项，另有 {unverified} 档资格暂未确认"));
                    result.observations.push(super::Observation{
                        label:"宝箱资格".into(),state:super::ObservationState::Pending,
                        detail:format!("日常列表缺少 {missing} 项；{unverified} 档资格未确认，未计为可领奖励")
                    });
                }
                return Ok::<_,String>(have);
            }
            for tier in due {
                let now=checked.server_time();
                let before=json!({"activity_box":have.iter().map(|tier|json!({"activity":tier})).collect::<Vec<_>>(),
                    "currentActivity":activity});
                #[cfg(test)]
                tests::durable_boundary(false);
                let mut permit=self.receipt_journal().reserve(self.identity,FreeAction::ActivityChest(tier),"daily",now,&before)?;
                #[cfg(test)]
                tests::durable_boundary(true);
                permit.prepare_send(now)?;
                let preflight=async {
                    let protected_have=claimed(self.basic_read(scope,constraints,20300).await?)?;
                    let protected_daily=self.basic_read(scope,constraints,10400).await?;
                    self.activity().await?;
                    let (fresh_activity,fresh_missing)=super::task_rewards::preserves_credited(&daily,&protected_daily)?;
                    if protected_have!=have || protected_have.contains(&tier)
                        || fresh_activity<activity || fresh_activity<tier {
                        return Err("原定活跃宝箱已领状态或已提交资格在等待期间变化，未发送".into());
                    }
                    let guard=self.basic_send_guard(scope,constraints).await?;
                    Ok::<_,String>((protected_daily,fresh_activity,fresh_missing,guard))
                }.await;
                let (protected_daily,preflight_activity,preflight_missing,guard)=match preflight {
                    Ok(checked)=>checked,
                    Err(cause)=>return Err(Self::basic_unsent(&mut permit,&mut result,20301,cause)),
                };
                missing=missing.max(preflight_missing);
                result.evidence.push(json!({"command":20301,"tier":tier,"attempted":true,"confirmed":false}));
                let evidence=result.evidence.len()-1;
                let packet=match permit.send_prepared_guarded(self.session,&guard,self.cancel).await {
                    Ok(packet)=>packet,
                    Err(cause)=>{
                        result.evidence[evidence]["notSent"]=json!(cause.not_sent);
                        result.evidence[evidence]["attempted"]=json!(!cause.not_sent);
                        return Err(cause.detail);
                    }
                };
                let ack=Self::ack(packet)?;
                if ack["code"].as_u64()==Some(0) {
                    if ack["activity"].as_u64()!=Some(u64::from(tier)) {
                        return Err("活躍度寶箱拒绝应答档位不匹配，保留发送记录".into());
                    }
                    let refused_have=claimed(self.basic_read(scope,constraints,20300).await?)?;
                    let refused_daily=self.basic_read(scope,constraints,10400).await?;
                    let (credit,_)=super::task_rewards::preserves_credited(&protected_daily,&refused_daily)?;
                    if refused_have!=have || credit<preflight_activity {
                        return Err("活躍度寶箱拒绝后的原定资格未确认，保留发送记录".into());
                    }
                    let observed=self.basic_guard(scope,constraints).await?;
                    permit.reject(&json!({"before":before,"preflightDaily":protected_daily,"ack":ack,"afterClaimed":refused_have,"afterDaily":refused_daily,"wireScope":observed.evidence()}))?;
                    result.evidence[evidence]["rejected"]=json!(true);
                    return Err("活躍度寶箱领取被拒绝，未继续".into());
                }
                if ack["code"].as_u64()!=Some(1) || ack["activity"].as_u64()!=Some(u64::from(tier)) {
                    return Err("活躍度寶箱应答档位未确认，未重发".into());
                }
                let after=claimed(self.basic_read(scope,constraints,20300).await?)?;
                self.activity().await?;
                let after_daily=self.basic_read(scope,constraints,10400).await?;
                let (after_activity,after_missing)=super::task_rewards::preserves_credited(&protected_daily,&after_daily)?;
                missing=missing.max(after_missing);
                checked=self.basic_guard(scope,constraints).await?;
                if after_activity<preflight_activity {
                    return Err("宝箱领取后活跃度已回退，未继续".into());
                }
                let mut expected=have.clone();
                expected.insert(tier);
                if after!=expected {
                    return Err("活躍度寶箱新已领列表未确认，未重发".into());
                }
                permit.confirm(&json!({"before":before,"preflightDaily":protected_daily,"ack":ack,"afterClaimed":after,"afterDaily":after_daily,"wireScope":checked.evidence()}))?;
                *result.evidence.last_mut().unwrap()=json!({"command":20301,"tier":tier,
                    "attempted":true,"confirmed":true,"afterClaimed":after});
                result.done+=1;
                have=after;
                daily=after_daily;
                activity=after_activity;
            }
            result.kind=if result.done>0 {Kind::Completed}else{Kind::Ready};
            result.detail=format!("日常已提交活跃至少 {activity}，宝箱独立确认 {} 档",result.done);
            let uncertain=TIERS.into_iter().filter(|tier|*tier<=upto && !have.contains(tier)).count();
            if missing>0 && uncertain>0 {
                result.kind=Kind::Deferred;
                result.detail.push_str(&format!("；日常列表缺少 {missing} 项，另有 {uncertain} 档资格暂未确认"));
                result.observations.push(super::Observation{
                    label:"宝箱资格".into(),state:super::ObservationState::Pending,
                    detail:format!("日常列表缺少 {missing} 项；{uncertain} 档资格未确认，未计为可领奖励")
                });
            }
            Ok(have)
        }.await;
        self.daily_end("actbox",work.is_ok());
        match work {
            Ok(have) => (result, Some(have)),
            Err(cause) => (result.failed(cause), None),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::super::task_rewards::tests::{role, role_frame, signed};
    use super::*;
    use crate::{
        codec::{self, Codec},
        receipts::Journal,
        transport::Session,
    };
    use std::sync::Arc;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    use tokio_util::sync::CancellationToken;
    pub(super) fn durable_boundary(prepared: bool) {
        super::super::task_rewards::tests::durable_boundary(prepared);
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Fault {
        None,
        Partial,
        WrongAck,
        NoProgress,
        UnexpectedTier,
        Eof,
        Reject,
        MissingAssets,
        StaleAssets,
        StaleHighAssets,
        MissingDailyRows,
        MissingIrrelevantRow,
        CrossDayBeforeClaim,
        CrossDayAfterClaim,
    }
    async fn fixture(
        activity: u16,
        upto: u16,
        fault: Fault,
        dry: bool,
    ) -> (ResultSummary, Vec<u16>, tempfile::TempDir) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            let mut claims = vec![];
            let mut have = vec![];
            let mut daily_reads = 0;
            let mut signature = None;
            let mut index = 0;
            let anchor = std::time::Instant::now();
            while let Ok(size) = stream.read_u32().await {
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let Some((command, values)) = signed(&codec, &bytes, &mut signature, &mut index)
                else {
                    continue;
                };
                let value = match command {
                    1199 => {
                        if index == 1 {
                            stream.write_all(&role_frame(&codec)).await.unwrap();
                        }
                        if fault != Fault::MissingAssets {
                            let cached = match fault {
                                Fault::StaleAssets => activity.saturating_sub(5),
                                Fault::StaleHighAssets => 100,
                                _ => activity,
                            };
                            let value = json!({"lev":67,"coin":0,"activity":cached});
                            let body = codec::encode_fields(&codec.schema.recv["10302"], &value, 0)
                                .unwrap();
                            stream
                                .write_all(&codec::frame(10302, &body).unwrap())
                                .await
                                .unwrap();
                        }
                        json!({"time":1793621877u32+anchor.elapsed().as_secs() as u32})
                    }
                    20300 => {
                        json!({"activity_box":have.iter().map(|tier|json!({"activity":tier})).collect::<Vec<_>>()})
                    }
                    10400 => {
                        daily_reads += 1;
                        if fault == Fault::CrossDayBeforeClaim && daily_reads == 2
                            || fault == Fault::CrossDayAfterClaim && daily_reads == 3
                        {
                            let clock = codec::encode_fields(
                                &codec.schema.recv["1199"],
                                &json!({"time":1793621877u32+86400}),
                                0,
                            )
                            .unwrap();
                            stream
                                .write_all(&codec::frame(1199, &clock).unwrap())
                                .await
                                .unwrap();
                        }
                        let contract: Value = serde_json::from_str(include_str!(
                            "../../../../data/task-reward-contract.json"
                        ))
                        .unwrap();
                        let points: std::collections::BTreeMap<u32, u16> =
                            serde_json::from_value(contract["dailyPoints"].clone()).unwrap();
                        let mut remaining = activity;
                        let mut rows = points
                            .into_iter()
                            .map(|(id, credit)| {
                                let completed = credit <= remaining;
                                if completed {
                                    remaining -= credit;
                                }
                                json!({"id":id,"finish":if completed {2}else{0},
                                "progress":[],"accept_time":10})
                            })
                            .collect::<Vec<_>>();
                        if fault == Fault::MissingDailyRows {
                            rows.truncate(1);
                        }
                        if fault == Fault::MissingIrrelevantRow {
                            rows.retain(|row| row["id"] != 90025);
                        }
                        json!({"quest_list":rows})
                    }
                    20301 => {
                        assert_eq!(bytes.len(), 4);
                        let tier = u16::from_be_bytes([bytes[2], bytes[3]]);
                        assert_eq!(values, json!({"activity":tier}));
                        assert!(
                            (tier <= activity || fault == Fault::StaleHighAssets)
                                && tier <= upto
                                && TIERS.contains(&tier)
                        );
                        claims.push(tier);
                        if fault == Fault::Eof {
                            break;
                        }
                        if fault != Fault::NoProgress
                            && ![Fault::Reject, Fault::StaleHighAssets].contains(&fault)
                            && !(fault == Fault::Partial && claims.len() > 1)
                        {
                            have.push(tier);
                        }
                        if fault == Fault::UnexpectedTier {
                            have.push(100);
                        }
                        let rejected = [Fault::Reject, Fault::StaleHighAssets].contains(&fault);
                        json!({"code":if rejected {0}else{1},"msg":"",
                            "activity":if rejected {0}else if fault==Fault::WrongAck {tier+1}else{tier}})
                    }
                    _ => panic!("unexpected command {command}"),
                };
                let body =
                    codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
                        .unwrap();
                stream
                    .write_all(&codec::frame(command, &body).unwrap())
                    .await
                    .unwrap();
            }
            claims
        });
        let cancel = CancellationToken::new();
        let session = Session::connect(
            address,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("receipts.sqlite3"));
        let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
        let result = Engine::new(&session, &journal, &identity, &cancel)
            .unwrap()
            .chests(dry, upto, &role())
            .await;
        session.close().await;
        (result, server.await.unwrap(), folder)
    }
    #[tokio::test]
    async fn only_eligible_unclaimed_tiers_up_to_saved_limit_are_sent() {
        for (activity, upto, expected) in [
            (0, 9999, vec![]),
            (24, 100, vec![]),
            (49, 100, vec![25]),
            (74, 100, vec![25, 50]),
            (100, 50, vec![25, 50]),
            (130, 9999, vec![25, 50, 75, 100]),
        ] {
            let (result, claims, _) = fixture(activity, upto, Fault::None, false).await;
            assert_ne!(result.kind, Kind::Failed);
            assert_eq!(claims, expected);
            assert_eq!(result.done, claims.len());
        }
    }
    #[tokio::test]
    async fn unknown_and_partial_chest_results_stop_and_keep_durable_fences() {
        for fault in [
            Fault::WrongAck,
            Fault::NoProgress,
            Fault::UnexpectedTier,
            Fault::Partial,
            Fault::Eof,
            Fault::Reject,
        ] {
            let (result, claims, folder) = fixture(100, 100, fault, false).await;
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(result.done, usize::from(fault == Fault::Partial));
            assert_eq!(claims.len(), if fault == Fault::Partial { 2 } else { 1 });
            let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
            assert!(Journal::new(&folder.path().join("receipts.sqlite3"))
                .ensure_clear(&identity, "actbox")
                .is_err());
        }
    }
    #[tokio::test]
    async fn missing_assets_and_readonly_never_claim_or_create_receipts() {
        for (fault, dry) in [(Fault::MissingAssets, false), (Fault::None, true)] {
            let (result, claims, folder) = fixture(100, 100, fault, dry).await;
            assert_eq!(result.kind, if dry { Kind::Queried } else { Kind::Failed });
            assert!(claims.is_empty());
            assert!(!folder.path().join("receipts.sqlite3").exists());
        }
    }
    #[tokio::test]
    async fn stale_asset_cache_neither_hides_newly_earned_chests_nor_authorizes_old_tiers() {
        for (activity, fault, expected) in [
            (25, Fault::StaleAssets, vec![25]),
            (0, Fault::StaleHighAssets, vec![]),
        ] {
            let (result, claims, _) = fixture(activity, 100, fault, false).await;
            assert_ne!(result.kind, Kind::Failed);
            assert_eq!(claims, expected);
            assert_eq!(result.done, expected.len());
        }
    }
    #[tokio::test]
    async fn missing_daily_rows_are_deferred_instead_of_claiming_a_complete_chest_check() {
        let (result, claims, _) = fixture(100, 100, Fault::MissingDailyRows, false).await;
        assert_eq!(result.kind, Kind::Deferred);
        assert_eq!(result.done, 0);
        assert_eq!(result.remaining_rewards, 0);
        assert_eq!(result.observations.len(), 1);
        assert!(result.detail.contains("缺少"));
        assert!(claims.is_empty());
        let (preview, claims, _) = fixture(100, 100, Fault::MissingDailyRows, true).await;
        assert_eq!(preview.kind, Kind::Deferred);
        assert_eq!(preview.remaining_rewards, 0);
        assert!(claims.is_empty());
        for dry in [true, false] {
            let (result, claims, _) = fixture(130, 100, Fault::MissingIrrelevantRow, dry).await;
            assert_eq!(
                result.kind,
                if dry { Kind::Queried } else { Kind::Completed }
            );
            assert_eq!(claims.len(), if dry { 0 } else { 4 });
            assert_eq!(result.remaining_rewards, if dry { 4 } else { 0 });
        }
    }
    #[tokio::test]
    async fn new_daily_reads_cannot_cross_the_day_before_send_or_confirmation() {
        for fault in [Fault::CrossDayBeforeClaim, Fault::CrossDayAfterClaim] {
            let (result, claims, folder) = fixture(25, 100, fault, false).await;
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(result.done, 0);
            assert_eq!(
                claims.len(),
                usize::from(fault == Fault::CrossDayAfterClaim)
            );
            let path = folder.path().join("receipts.sqlite3");
            if fault == Fault::CrossDayBeforeClaim {
                let db = rusqlite::Connection::open(&path).unwrap();
                assert_eq!(
                    db.query_row("SELECT state FROM free_reward_receipts", [], |row| row
                        .get::<_, String>(
                        0
                    ))
                    .unwrap(),
                    "not_sent"
                );
            } else {
                let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
                assert!(Journal::new(&path)
                    .ensure_clear(&identity, "actbox")
                    .is_err());
            }
        }
    }
    #[test]
    fn native_projection_keeps_unknown_tiers_out_and_deduplicates_known_tiers() {
        assert_eq!(
            claimed(json!({"activity_box":[{"activity":25},{"activity":25},{"activity":200}]}))
                .unwrap(),
            BTreeSet::from([25])
        );
        for value in [
            json!({}),
            json!({"activity_box":null}),
            json!({"activity_box":[{"activity":true}]}),
            json!({"activity_box":[{"activity":65536}]}),
            json!({"activity_box":[null]}),
        ] {
            assert!(claimed(value).is_err());
        }
    }
}
