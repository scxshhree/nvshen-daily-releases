use super::{Engine, Kind, Observation, ObservationState, ResultSummary};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;

#[derive(Deserialize)]
struct Team {
    state: u8,
    count: u32,
    is_sign: u8,
    award_list: Vec<Award>,
    team_members: Vec<Member>,
}
#[derive(Deserialize)]
struct Award {
    award_id: u32,
    status: u8,
}
#[derive(Deserialize)]
struct Member {
    rid: u32,
    sid: String,
    pos: u16,
}
fn team(value: Value) -> Result<Observation, String> {
    let value: Team = serde_json::from_value(value).map_err(|_| "合縱連橫状态不完整")?;
    if value.state > 4 || value.is_sign > 1 {
        return Err("合縱連橫开放或报名状态未知".into());
    }
    let mut seen = BTreeSet::new();
    for row in &value.award_list {
        if row.award_id == 0 || row.status > 2 || !seen.insert(row.award_id) {
            return Err("合縱連橫宝箱身份或领取状态无效".into());
        }
    }
    let mut members = BTreeSet::new();
    let mut slots = BTreeSet::new();
    for row in value.team_members {
        if row.rid == 0
            || row.sid.is_empty()
            || !(1..=3).contains(&row.pos)
            || !members.insert((row.rid, row.sid))
            || !slots.insert(row.pos)
        {
            return Err("合縱連橫队员身份或出战位置无效".into());
        }
    }
    let stages = ["排行榜期", "組隊期", "挑戰期", "上賽季排行", "結算期"];
    let claimable = value
        .award_list
        .iter()
        .filter(|row| row.status == 1)
        .count();
    Ok(Observation {
        label: "合縱連橫".into(),
        state: if claimable > 0 {
            ObservationState::Ready
        } else if value.state == 2 && value.count > 0 {
            ObservationState::Pending
        } else {
            ObservationState::Info
        },
        detail: format!(
            "{}，{}，剩余 {} 次，可领宝箱 {} 档",
            stages[usize::from(value.state)],
            if value.is_sign == 1 {
                "已报名"
            } else {
                "未报名"
            },
            value.count,
            claimable
        ),
    })
}
impl Engine<'_> {
    pub async fn gapscan(&self) -> ResultSummary {
        let mut result = ResultSummary::new("gapscan");
        let work = async {
            let started = self.clock().await?;
            let mut failures = 0;
            let daily_state = self.read(10400).await;
            let credited = daily_state
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|value| super::task_rewards::credited_activity(value.clone()));
            result
                .evidence
                .push(json!({"command":10400,"reply":daily_state.as_ref().ok()}));
            let daily = daily_state.and_then(super::task_rewards::daily_overview);
            match daily {
                Ok(mut overview) => result.observations.append(&mut overview.observations),
                Err(cause) => {
                    failures += 1;
                    result.observations.push(Observation {
                        label: "日常任務".into(),
                        state: ObservationState::Failed,
                        detail: cause,
                    });
                }
            }
            let chests = async {
                let have = super::chests::claimed(self.read(20300).await?)?;
                let cached_activity = self.activity().await?;
                let (activity, missing_daily) = credited.clone()?;
                let missing = [25, 50, 75, 100]
                    .into_iter()
                    .filter(|tier| !have.contains(tier))
                    .collect::<Vec<_>>();
                let eligible = missing.iter().filter(|tier| **tier <= activity).count();
                let uncertain = if missing_daily > 0 {
                    missing.iter().filter(|tier| **tier > activity).count()
                } else {
                    0
                };
                result.evidence.push(json!({"command":20300,"claimed":have,
                    "eligibilitySource":10400,"creditedActivityLowerBound":activity,
                    "missingDailyTasks":missing_daily,"confirmedEligible":eligible,
                    "unverifiedTiers":uncertain,"cachedActivity":cached_activity}));
                let missing = missing
                    .iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join("/");
                let mut detail = format!(
                    "已提交活跃至少 {activity}，未领档位 {}，确认可领 {eligible} 档",
                    if missing.is_empty() { "无" } else { &missing }
                );
                if uncertain > 0 {
                    detail.push_str(&format!(
                        "；另有 {uncertain} 档资格未确认（日常列表缺少 {missing_daily} 项）"
                    ));
                }
                Ok::<_, String>(Observation {
                    label: "活躍度寶箱".into(),
                    state: if eligible > 0 {
                        ObservationState::Ready
                    } else if uncertain > 0 {
                        ObservationState::Pending
                    } else {
                        ObservationState::Info
                    },
                    detail,
                })
            }
            .await;
            match chests {
                Ok(row) => result.observations.push(row),
                Err(cause) => {
                    failures += 1;
                    result.observations.push(Observation {
                        label: "活躍度寶箱".into(),
                        state: ObservationState::Failed,
                        detail: cause,
                    });
                }
            }
            match self.read(27220).await.and_then(team) {
                Ok(row) => result.observations.push(row),
                Err(cause) => {
                    failures += 1;
                    result.observations.push(Observation {
                        label: "合縱連橫".into(),
                        state: ObservationState::Failed,
                        detail: cause,
                    });
                }
            }
            self.same_day(started).await?;
            result.kind = if failures > 0 {
                Kind::Failed
            } else {
                Kind::Queried
            };
            let pending = result
                .observations
                .iter()
                .filter(|row| row.state == ObservationState::Pending)
                .count();
            let ready = result
                .observations
                .iter()
                .filter(|row| row.state == ObservationState::Ready)
                .count();
            result.detail =
                format!("只读检查：待做 {pending} 项，可领奖 {ready} 项，查询失败 {failures} 项");
            result
                .evidence
                .push(json!({"gameplayWrites":0,"sections":3}));
            Ok::<(), String>(())
        }
        .await;
        match work {
            Ok(()) => result,
            Err(cause) => {
                result.observations.clear();
                result.failed(cause)
            }
        }
    }
}
#[cfg(test)]
mod tests {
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
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Fault {
        None,
        BadDaily,
        BadTeam,
        MissingAssets,
        CrossDay,
        StaleLowActivity,
        StaleHighActivity,
    }
    async fn fixture(fault: Fault) -> (ResultSummary, Vec<u16>, tempfile::TempDir) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            let mut commands = vec![];
            while let Ok(size) = stream.read_u32().await {
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                if command == 1197 {
                    continue;
                }
                commands.push(command);
                let value = match command {
                    1199 => {
                        if fault != Fault::MissingAssets {
                            let value = json!({"lev":67,"coin":0,"activity":
                                match fault {Fault::StaleLowActivity=>0,
                                    Fault::StaleHighActivity=>100,_=>50}});
                            let body = codec::encode_fields(&codec.schema.recv["10302"], &value, 0)
                                .unwrap();
                            stream
                                .write_all(&codec::frame(10302, &body).unwrap())
                                .await
                                .unwrap();
                        }
                        json!({"time":1793621877u32})
                    }
                    10400 => json!({"quest_list":if fault==Fault::BadDaily {vec![]}
                    else if matches!(fault,Fault::StaleLowActivity|Fault::StaleHighActivity) {
                        crate::tasks::daily_task_ids().into_iter().map(|id|
                            json!({"id":id,"finish":if id==90000 ||
                                (fault==Fault::StaleLowActivity && [90003,90012].contains(&id)) {2}else{0},
                                "accept_time":0,"progress":[]})).collect()
                    } else{
                        vec![json!({"id":90000,"finish":1,"accept_time":0,"progress":[]}),
                            json!({"id":90001,"finish":0,"accept_time":0,"progress":[
                                {"id":0,"finish":0,"target":14,"target_val":5,"value":1,"ext_data":[]}]}),
                            json!({"id":90003,"finish":2,"accept_time":0,"progress":[]})]}}),
                    20300 => json!({"activity_box":
                        if matches!(fault,Fault::StaleLowActivity|Fault::StaleHighActivity) {
                            vec![]
                        }else{vec![json!({"activity":25})]}}),
                    27220 => {
                        json!({"state":if fault==Fault::BadTeam {9}else{2},"count":5,"is_sign":1,
                        "award_list":[{"award_id":1,"status":1}],"team_members":[]})
                    }
                    _ => panic!("unexpected command {command}"),
                };
                let body =
                    codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
                        .unwrap();
                if fault == Fault::CrossDay && command == 27220 {
                    stream
                        .write_all(&codec::frame(1199, &1793708277u32.to_be_bytes()).unwrap())
                        .await
                        .unwrap();
                }
                stream
                    .write_all(&codec::frame(command, &body).unwrap())
                    .await
                    .unwrap();
            }
            commands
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
        let journal = Journal::new(&folder.path().join("never-written.sqlite3"));
        let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
        let result = Engine::new(&session, &journal, &identity, &cancel)
            .unwrap()
            .gapscan()
            .await;
        session.close().await;
        (result, server.await.unwrap(), folder)
    }
    #[tokio::test]
    async fn scan_reports_fresh_objectives_chests_and_team_without_writes_or_receipts() {
        let (result, commands, folder) = fixture(Fault::None).await;
        assert_eq!(result.kind, Kind::Queried);
        assert_eq!(result.done, 0);
        assert_eq!(commands, vec![1199, 10400, 20300, 27220]);
        assert_eq!(result.observations.len(), 5);
        assert!(result
            .observations
            .iter()
            .any(|row| row.label == "好友贈送" && row.detail.contains("1/5")));
        assert!(!result.observations.iter().any(|row| row.label == "招募"));
        assert!(result
            .observations
            .iter()
            .any(|row| row.label == "日常列表完整性" && row.detail.contains("未返回 10 项")));
        assert!(!folder.path().join("never-written.sqlite3").exists());
    }
    #[tokio::test]
    async fn chest_display_uses_fresh_daily_credit_instead_of_low_or_high_cached_activity() {
        for (fault, state, text) in [
            (Fault::StaleLowActivity, ObservationState::Ready, "至少 25"),
            (Fault::StaleHighActivity, ObservationState::Info, "至少 5"),
        ] {
            let (result, commands, folder) = fixture(fault).await;
            assert_eq!(result.kind, Kind::Queried);
            let chest = result
                .observations
                .iter()
                .find(|row| row.label == "活躍度寶箱")
                .unwrap();
            assert_eq!(chest.state, state);
            assert!(chest.detail.contains(text), "{}", chest.detail);
            assert_eq!(commands, vec![1199, 10400, 20300, 27220]);
            assert!(!folder.path().join("never-written.sqlite3").exists());
        }
    }
    #[tokio::test]
    async fn partial_daily_coverage_does_not_display_unverified_chests_as_ready() {
        let (result, _, folder) = fixture(Fault::None).await;
        let chest = result
            .observations
            .iter()
            .find(|row| row.label == "活躍度寶箱")
            .unwrap();
        assert_eq!(chest.state, ObservationState::Pending);
        assert!(chest.detail.contains("资格未确认"));
        assert!(chest.detail.contains("至少 10"));
        assert_eq!(result.done, 0);
        assert!(!folder.path().join("never-written.sqlite3").exists());
    }
    #[tokio::test]
    async fn partial_query_errors_are_named_and_crossday_data_is_not_published() {
        for fault in [
            Fault::BadDaily,
            Fault::BadTeam,
            Fault::MissingAssets,
            Fault::CrossDay,
        ] {
            let (result, commands, folder) = fixture(fault).await;
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(commands, vec![1199, 10400, 20300, 27220]);
            if fault == Fault::CrossDay {
                assert!(result.observations.is_empty());
            } else {
                assert!(result
                    .observations
                    .iter()
                    .any(|row| row.state == ObservationState::Failed));
            }
            assert!(!folder.path().join("never-written.sqlite3").exists());
        }
    }
    #[test]
    fn unknown_team_states_duplicate_awards_and_members_are_not_idle_success() {
        let base = json!({"state":2,"count":5,"is_sign":1,"award_list":[],"team_members":[]});
        assert!(team(base.clone()).is_ok());
        for (key, value) in [
            ("state", json!(5)),
            ("is_sign", json!(2)),
            (
                "award_list",
                json!([{"award_id":1,"status":1},{"award_id":1,"status":1}]),
            ),
            ("award_list", json!([{"award_id":1,"status":3}])),
            (
                "team_members",
                json!([{"rid":7,"sid":"ns_300","pos":1},{"rid":8,"sid":"ns_300","pos":1}]),
            ),
        ] {
            let mut bad = base.clone();
            bad[key] = value;
            assert!(team(bad).is_err());
        }
    }
}
