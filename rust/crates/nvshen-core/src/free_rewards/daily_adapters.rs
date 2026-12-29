use super::{chests, task_rewards, Engine, Kind, ResultSummary};
use crate::login::gateway::Role;
use serde_json::json;

impl Engine<'_> {
    pub async fn activity_chests(&self, dry: bool, role: &Role) -> ResultSummary {
        let mut result = self.chests(dry, 100, role).await;
        result.task = "actchest";
        result
    }

    pub async fn daily_activity(&self, dry: bool, claim_chest: bool, role: &Role) -> ResultSummary {
        let mut result = ResultSummary::new("actdaily");
        let work = async {
            if !dry {
                if claim_chest {
                    self.receipt_journal().ensure_tasks_clear_with_approval(self.identity, &["mainquest", "actbox"], self.full_approval)?;
                } else {
                    self.receipt_journal().ensure_clear_with_approval(self.identity, "mainquest", self.full_approval)?;
                }
            }
            let (scope, constraints) = self.basic_scope(role).await?;
            let submitted = self
                .task_rewards_in_scope(dry, 50, false, &scope, &constraints)
                .await;
            result.done += submitted.done;
            result.remaining_rewards += submitted.remaining_rewards;
            let submit_failed = submitted.kind == Kind::Failed;
            let submit_detail = submitted.detail.clone();
            result
                .evidence
                .push(json!({"phase":"dailySubmissions","result":submitted}));
            if submit_failed {
                return Err(submit_detail);
            }
            if dry {
                let daily = task_rewards::daily_overview(
                    self.basic_read(&scope, &constraints, 10400).await?,
                )?;
                self.basic_guard(&scope, &constraints).await?;
                result.kind = if daily.missing > 0 {
                    Kind::Deferred
                } else {
                    Kind::Queried
                };
                result.detail = submit_detail;
                if daily.missing > 0 {
                    result
                        .detail
                        .push_str(&format!("；日常列表缺少 {} 项，进度未确认", daily.missing));
                }
                result.observations.extend(daily.observations);
                return Ok::<(), String>(());
            }
            let mut chest_done = 0;
            let mut chest_deferred = None;
            let claimed = if claim_chest {
                let (boxes, claimed) = self.chests_in_scope(false, 100, &scope, &constraints).await;
                chest_done = boxes.done;
                result.done += boxes.done;
                result.remaining_rewards += boxes.remaining_rewards;
                let chest_failed = boxes.kind == Kind::Failed;
                let chest_detail = boxes.detail.clone();
                if boxes.kind == Kind::Deferred {
                    chest_deferred = Some(chest_detail.clone());
                    result.observations.extend(boxes.observations.clone());
                }
                result
                    .evidence
                    .push(json!({"phase":"activityChests","result":boxes}));
                if chest_failed {
                    return Err(chest_detail);
                }
                claimed.ok_or("宝箱已领状态未确认")?
            } else {
                let have = chests::claimed(self.basic_read(&scope, &constraints, 20300).await?)?;
                result
                    .evidence
                    .push(json!({"phase":"activityChests","claimed":have,"claimEnabled":false}));
                have
            };
            let daily =
                task_rewards::daily_overview(self.basic_read(&scope, &constraints, 10400).await?)?;
            let pending_daily = daily.observations.len() - usize::from(daily.missing > 0);
            result.observations.extend(daily.observations);
            self.basic_guard(&scope, &constraints).await?;
            result.kind = if chest_deferred.is_some() || daily.missing > 0 {
                Kind::Deferred
            } else if pending_daily > 0 {
                Kind::Pending
            } else if result.done > 0 {
                Kind::Completed
            } else {
                Kind::Ready
            };
            result.detail = format!(
                "活跃任务确认提交 {} 项；已领宝箱 {}/{} 档（本轮确认 {} 档）",
                result.done - chest_done,
                claimed.len(),
                chests::TIERS.len(),
                chest_done
            );
            if pending_daily > 0 {
                result
                    .detail
                    .push_str(&format!("；当前列表仍有 {} 项日常未提交", pending_daily));
            }
            if let Some(detail) = chest_deferred {
                result.detail.push_str(&format!("；{detail}"));
            }
            if daily.missing > 0 {
                result
                    .detail
                    .push_str(&format!("；日常列表缺少 {} 项，进度未确认", daily.missing));
            }
            Ok(())
        }
        .await;
        self.daily_end("$finalizer",work.is_ok());
        match work {
            Ok(()) => result,
            Err(cause) => result.failed(cause),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::task_rewards::tests::{frame, role, role_frame, signed};
    use super::*;
    use crate::{
        codec::{self, Codec},
        receipts::{FreeAction, Journal},
        transport::Session,
    };
    use std::sync::Arc;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    use tokio_util::sync::CancellationToken;

    const NOW: i64 = 1793621877;
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Fault {
        None,
        TaskUnknown,
        ChestUnknown,
        PriorTaskUnknown,
        PriorChestUnknown,
        AllSubmitted,
        AllChestsClaimed,
        CrossDay,
        CancelAfterTask,
        DelayedAssets,
        MissingDailyRow,
        FinalRowsMissing,
        FinalRowsMissingNoAction,
        DayBetweenPhases,
        RoleBetweenPhases,
        FinalRoleChanged,
        SlowClaim,
    }
    async fn fixture(
        dry: bool,
        claim: bool,
        fault: Fault,
        chest_only: bool,
    ) -> (ResultSummary, Vec<u16>, tempfile::TempDir) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            let mut writes = vec![];
            let mut submitted = matches!(
                fault,
                Fault::AllSubmitted | Fault::AllChestsClaimed | Fault::FinalRowsMissingNoAction
            );
            let mut have = if fault == Fault::AllChestsClaimed {
                vec![25, 50, 75, 100]
            } else {
                vec![]
            };
            let mut daily_reads = 0;
            let mut phase_fault_observed = false;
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
                        let assets = json!({"lev":67,"coin":0,"activity":if (submitted || chest_only)
                            && fault != Fault::DelayedAssets {25}else{20}});
                        let body =
                            codec::encode_fields(&codec.schema.recv["10302"], &assets, 0).unwrap();
                        stream
                            .write_all(&codec::frame(10302, &body).unwrap())
                            .await
                            .unwrap();
                        json!({"time":NOW+anchor.elapsed().as_secs() as i64})
                    }
                    10400 => {
                        daily_reads += 1;
                        let final_rows_missing = fault == Fault::FinalRowsMissing
                            && daily_reads >= 3
                            || fault == Fault::FinalRowsMissingNoAction && daily_reads >= 2;
                        json!({"quest_list":crate::tasks::daily_task_ids().into_iter()
                        .filter(|id|(fault!=Fault::MissingDailyRow || *id!=90024)
                            && (!final_rows_missing || *id==90000)).map(|id|
                        json!({"id":id,"finish":match id {
                            _ if fault == Fault::AllChestsClaimed => 2,
                            90000=>if submitted {2}else{1},
                            90003|90012=>2,
                            _=>0
                        },"progress":[],"accept_time":10})
                    ).collect::<Vec<_>>()})
                    }
                    10406 => {
                        assert_eq!(values, json!({"id":90000}));
                        writes.push(command);
                        assert_eq!(
                            bytes[2..],
                            codec.encode(command, &json!({"id":90000})).unwrap()
                        );
                        if fault != Fault::TaskUnknown {
                            submitted = true;
                        }
                        if fault == Fault::SlowClaim {
                            tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
                        }
                        let time = NOW
                            + anchor.elapsed().as_secs() as i64
                            + if fault == Fault::CrossDay { 86400 } else { 0 };
                        let clock = codec::encode_fields(
                            &codec.schema.recv["1199"],
                            &json!({"time":time}),
                            0,
                        )
                        .unwrap();
                        stream
                            .write_all(&codec::frame(1199, &clock).unwrap())
                            .await
                            .unwrap();
                        if fault != Fault::DelayedAssets {
                            let body = codec::encode_fields(
                                &codec.schema.recv["10302"],
                                &json!({"lev":67,"coin":0,"activity":25}),
                                0,
                            )
                            .unwrap();
                            stream
                                .write_all(&codec::frame(10302, &body).unwrap())
                                .await
                                .unwrap();
                        }
                        if fault == Fault::CancelAfterTask {
                            server_cancel.cancel();
                        }
                        json!({"flag":1,"id":90000,"msg":""})
                    }
                    20300 => {
                        if matches!(fault, Fault::DayBetweenPhases | Fault::RoleBetweenPhases) {
                            assert!(
                                submitted,
                                "phase fault must follow the confirmed task state"
                            );
                            assert!(!phase_fault_observed);
                            phase_fault_observed = true;
                            let changed = if fault == Fault::DayBetweenPhases {
                                frame(&codec, 1199, &json!({"time":NOW+86400}))
                            } else {
                                let mut data = serde_json::json!({});
                                for field in &codec.schema.recv["10301"] {
                                    data[&field.name] = match field.kind.as_str() {
                                        "string" => json!(""),
                                        "array" => json!([]),
                                        _ => json!(0),
                                    };
                                }
                                data["rid"] = json!(8);
                                data["srv_id"] = json!(role().server_id);
                                data["name"] = json!(role().name);
                                data["lev"] = json!(67);
                                frame(&codec, 10301, &data)
                            };
                            stream.write_all(&changed).await.unwrap();
                        }
                        if fault == Fault::FinalRoleChanged {
                            stream
                                .write_all(&codec::frame(10301, &[0]).unwrap())
                                .await
                                .unwrap();
                        }
                        json!({"activity_box":have.iter().map(|tier|json!({"activity":tier})).collect::<Vec<_>>()})
                    }
                    20301 => {
                        assert_eq!(values, json!({"activity":25}));
                        writes.push(command);
                        assert_eq!(
                            bytes[2..],
                            codec.encode(command, &json!({"activity":25})).unwrap()
                        );
                        if fault != Fault::ChestUnknown {
                            have.push(25);
                        }
                        json!({"code":1,"activity":25,"msg":""})
                    }
                    _ => panic!("unexpected command {command}"),
                };
                let body =
                    codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
                        .unwrap();
                if stream
                    .write_all(&codec::frame(command, &body).unwrap())
                    .await
                    .is_err()
                {
                    break;
                }
            }
            assert_eq!(
                phase_fault_observed,
                matches!(fault, Fault::DayBetweenPhases | Fault::RoleBetweenPhases)
            );
            writes
        });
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
        if matches!(fault, Fault::PriorTaskUnknown | Fault::PriorChestUnknown) {
            let action = if fault == Fault::PriorTaskUnknown {
                FreeAction::DailyTask(90000)
            } else {
                FreeAction::ActivityChest(25)
            };
            drop(
                journal
                    .reserve(&identity, action, "daily", NOW, &json!({"fixture":true}))
                    .unwrap(),
            );
        }
        let engine = Engine::new(&session, &journal, &identity, &cancel).unwrap();
        let result = if chest_only {
            engine.activity_chests(dry, &role()).await
        } else {
            engine.daily_activity(dry, claim, &role()).await
        };
        session.close().await;
        (result, server.await.unwrap(), folder)
    }
    #[tokio::test]
    async fn saved_chest_switch_and_readonly_control_the_whole_composite() {
        for (dry, claim, expected) in [
            (true, true, vec![]),
            (true, false, vec![]),
            (false, true, vec![10406, 20301]),
            (false, false, vec![10406]),
        ] {
            let (result, writes, folder) = fixture(dry, claim, Fault::None, false).await;
            assert_eq!(writes, expected);
            assert_eq!(result.task, "actdaily");
            assert_eq!(result.done, expected.len());
            assert_eq!(result.kind, if dry { Kind::Queried } else { Kind::Pending });
            if dry {
                assert!(!folder.path().join("receipts.sqlite3").exists());
            } else {
                assert_eq!(result.observations.len(), 10);
                assert!(result.detail.contains("未提交"));
                let expected = usize::from(claim);
                assert!(result.detail.contains(&format!("已领宝箱 {expected}/4 档")));
            }
        }
    }
    #[tokio::test]
    async fn daily_activity_reports_previously_claimed_chests_without_repeating_claims() {
        for claim in [true, false] {
            let (result, writes, _) = fixture(false, claim, Fault::AllChestsClaimed, false).await;
            assert_eq!(result.kind, Kind::Ready);
            assert_eq!(result.done, 0);
            assert!(writes.is_empty());
            assert!(result.detail.contains("已领宝箱 4/4 档（本轮确认 0 档）"));
        }
    }
    #[tokio::test]
    async fn new_chest_threshold_is_seen_even_when_asset_push_is_delayed() {
        let (result, writes, _) = fixture(false, true, Fault::DelayedAssets, false).await;
        assert_eq!(result.kind, Kind::Pending);
        assert_eq!(writes, vec![10406, 20301]);
        assert_eq!(result.done, 2);
    }
    #[tokio::test]
    async fn incomplete_chest_eligibility_remains_visible_in_the_composite_outcome() {
        let (result, writes, _) = fixture(false, true, Fault::MissingDailyRow, false).await;
        assert_eq!(result.kind, Kind::Deferred);
        assert_eq!(result.done, 2);
        assert_eq!(result.remaining_rewards, 0);
        assert_eq!(writes, vec![10406, 20301]);
        assert!(result.detail.contains("缺少"));
        assert!(result
            .observations
            .iter()
            .any(|row| row.label == "宝箱资格"
                && row.state == super::super::ObservationState::Pending));
    }
    #[tokio::test]
    async fn missing_final_daily_rows_defer_even_when_chest_claims_are_disabled() {
        for (fault, done, expected) in [
            (Fault::FinalRowsMissing, 1, vec![10406]),
            (Fault::FinalRowsMissingNoAction, 0, vec![]),
        ] {
            let (result, writes, _) = fixture(false, false, fault, false).await;
            assert_eq!(writes, expected);
            assert_eq!(result.done, done);
            assert_eq!(result.kind, Kind::Deferred);
            assert_eq!(result.remaining_rewards, 0);
            assert!(result.detail.contains("12"));
            assert!(result
                .observations
                .iter()
                .any(|row| row.detail.contains("未返回")));
        }
    }
    #[tokio::test]
    async fn incomplete_daily_coverage_is_visible_in_preview_without_chest_claims() {
        for dry in [true, false] {
            let (result, writes, folder) = fixture(dry, false, Fault::MissingDailyRow, false).await;
            assert_eq!(result.kind, Kind::Deferred);
            assert!(result.detail.contains("缺少"));
            assert!(result
                .observations
                .iter()
                .any(|row| row.detail.contains("未返回")));
            if dry {
                assert!(writes.is_empty());
                assert!(!folder.path().join("receipts.sqlite3").exists());
            } else {
                assert_eq!(writes, vec![10406]);
                assert_eq!(result.done, 1);
            }
        }
    }
    #[tokio::test]
    async fn both_aliases_use_canonical_receipts_and_unknowns_stop_before_later_phases() {
        for (fault, expected, done) in [
            (Fault::PriorTaskUnknown, vec![], 0),
            (Fault::PriorChestUnknown, vec![], 0),
            (Fault::TaskUnknown, vec![10406], 0),
            (Fault::ChestUnknown, vec![10406, 20301], 1),
        ] {
            let (result, writes, folder) = fixture(false, true, fault, false).await;
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(result.done, done);
            assert_eq!(writes, expected);
            let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
            let journal = Journal::new(&folder.path().join("receipts.sqlite3"));
            let canonical = if matches!(fault, Fault::PriorChestUnknown | Fault::ChestUnknown) {
                "actbox"
            } else {
                "mainquest"
            };
            assert!(journal.ensure_clear(&identity, canonical).is_err());
        }
        let (result, writes, _) = fixture(false, true, Fault::PriorChestUnknown, true).await;
        assert_eq!(result.kind, Kind::Failed);
        assert_eq!(result.task, "actchest");
        assert!(writes.is_empty());
        let (result, writes, _) = fixture(false, true, Fault::PriorChestUnknown, false).await;
        assert_eq!(result.done, 0);
        assert!(writes.is_empty());
    }
    #[tokio::test]
    async fn disabled_chests_do_not_require_their_unrelated_canonical_fence_to_be_clear() {
        let (result, writes, _) = fixture(false, false, Fault::PriorChestUnknown, false).await;
        assert_eq!(result.kind, Kind::Pending);
        assert_eq!(writes, vec![10406]);
    }
    #[tokio::test]
    async fn cancellation_and_cross_day_never_enter_the_next_phase() {
        for fault in [Fault::CrossDay, Fault::CancelAfterTask] {
            let (result, writes, _) = fixture(false, true, fault, false).await;
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(writes, vec![10406]);
        }
    }
    #[tokio::test]
    async fn already_submitted_tasks_and_chest_only_run_do_not_send_daily_submissions() {
        for chest_only in [true, false] {
            let (result, writes, _) = fixture(false, true, Fault::AllSubmitted, chest_only).await;
            assert_ne!(result.kind, Kind::Failed);
            assert_eq!(result.done, 1);
            assert_eq!(writes, vec![20301]);
            assert_eq!(
                result.task,
                if chest_only { "actchest" } else { "actdaily" }
            );
        }
    }
    #[tokio::test]
    async fn one_native_scope_spans_confirmed_task_chest_and_disabled_final_reads() {
        for fault in [Fault::DayBetweenPhases, Fault::RoleBetweenPhases] {
            let (result, writes, _) = fixture(false, true, fault, false).await;
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(result.done, 1, "confirmed original task remains counted");
            assert_eq!(
                writes,
                vec![10406],
                "no chest phase under a new native context"
            );
        }
        let (result, writes, _) = fixture(false, false, Fault::FinalRoleChanged, false).await;
        assert_eq!(result.kind, Kind::Failed);
        assert_eq!(result.done, 1);
        assert_eq!(writes, vec![10406]);
    }
    #[tokio::test]
    async fn stable_submission_clock_push_still_confirms_after_a_full_second_delay() {
        let (result, writes, folder) = fixture(false, true, Fault::SlowClaim, false).await;
        assert_eq!(result.kind, Kind::Pending, "{}", result.detail);
        assert_eq!(result.done, 2);
        assert_eq!(writes, vec![10406, 20301]);
        let db = rusqlite::Connection::open(folder.path().join("receipts.sqlite3")).unwrap();
        let confirmed: usize = db
            .query_row(
                "SELECT COUNT(*) FROM free_reward_receipts WHERE state='confirmed'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(confirmed, 2);
        let pending: usize = db
            .query_row(
                "SELECT COUNT(*) FROM free_reward_receipts WHERE state IN ('reserved','attempted')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(pending, 0);
    }
}
