//! Original-settings Tower dispatch; the public task remains independently gated.
use super::{LoginService, Operation};
use crate::{
    codec::Codec,
    economic_callers::{EconomicSelection, ExecutionAdmission},
    free_rewards::{Kind, ResultSummary},
    login::gateway::Role,
    run_scope::{Constraints, NativeClockUse, RunScope},
    transport::{Packet, Session},
};

pub(super) struct TaskContext<'a> {
    pub(super) session: &'a Session,
    pub(super) expected: &'a Role,
    pub(super) admission: &'a ExecutionAdmission,
    pub(super) selected: &'a EconomicSelection,
    pub(super) account: &'a str,
    pub(super) channel: &'a str,
}

fn native_role(codec: &Codec, packet: &Packet, expected: &Role) -> Result<Role, String> {
    if packet.command != 10301 {
        return Err("通天塔缺少原生角色资料".into());
    }
    let data = crate::economic_resources::complete_native_packet(codec, packet)
        .map_err(|_| "通天塔原生角色资料不完整")?;
    let actual: Role =
        serde_json::from_value(data.clone()).map_err(|_| "通天塔原生角色字段无效")?;
    if actual.rid == 0
        || !crate::login::directory::valid_server_id(&actual.server_id)
        || actual.name.trim().is_empty()
        || actual.name.len() > 512
        || actual.rid != expected.rid
        || actual.server_id != expected.server_id
        || actual.name != expected.name
    {
        return Err("通天塔当前角色与所选角色不符".into());
    }
    Ok(actual)
}

fn disabled() -> ResultSummary {
    ResultSummary {
        task: "tower",
        kind: Kind::Skipped,
        done: 0,
        remaining_rewards: 0,
        detail: "本次未安排通天塔扫荡".into(),
        evidence: vec![],
        observations: vec![],
    }
}

impl LoginService {
    fn tower_context(&self, operation: &Operation, task: &TaskContext<'_>) -> Result<(), String> {
        self.active(operation)?;
        task.admission.recheck_selected_settings(task.selected)?;
        task.admission.tower_options()?;
        if !task.session.is_connected() {
            return Err("通天塔原连接已断开".into());
        }
        crate::login::legacy_process::ensure_absent()
    }

    pub(super) async fn run_tower_task(
        &self,
        operation: &Operation,
        task: TaskContext<'_>,
    ) -> Result<ResultSummary, String> {
        self.active(operation)?;
        task.admission.recheck_selected_settings(task.selected)?;
        let options = task.admission.tower_options()?;
        if !options.requires_native_queries() {
            return Ok(disabled());
        }
        self.tower_context(operation, &task)?;
        let codec = Codec::new(crate::PROTOCOL).map_err(|_| "协议目录不可用")?;
        let packet = task
            .session
            .latest_role()
            .await
            .ok_or("通天塔缺少当前连接原生角色资料")?;
        self.tower_context(operation, &task)?;
        let role = native_role(&codec, &packet, task.expected)?;
        let clock = task
            .session
            .observe_clock_for(&operation.cancel, NativeClockUse::MutationPreparation)
            .await
            .map_err(|cause| format!("通天塔原生时间读取失败：{cause}"))?;
        self.tower_context(operation, &task)?;
        let started = clock
            .server_time_for(task.session, NativeClockUse::MutationPreparation)
            .map_err(|cause| cause.to_string())?;
        let scope = RunScope::from_native(task.session, &role, started, &clock)?;
        scope
            .prepare(task.session, &Constraints::role_day(), &operation.cancel)
            .await
            .map_err(|cause| cause.to_string())?;
        self.tower_context(operation, &task)?;
        let engine = crate::tower::engine::TowerEngine::new(crate::tower::engine::Context {
            session: task.session,
            role: &role,
            scope: &scope,
            clock: &clock,
            admission: task.admission,
            account: task.account,
            channel: task.channel,
            cancel: &operation.cancel,
        })?;
        Ok(engine.run().await)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn selected() -> Role {
        Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 80,
        }
    }

    fn packet(command: u16, value: Value) -> Packet {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let body = crate::codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
            .unwrap();
        let decoded = codec.decode(command, &body).unwrap();
        Packet {
            command,
            body: body.into(),
            data: Some(decoded.data),
            tail: decoded.tail.into(),
            sequence: 3,
        }
    }

    fn role_packet() -> Packet {
        packet(
            10301,
            json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":81,"gid":9,"gsrv_id":"ns_300"}),
        )
    }

    #[test]
    fn tower_service_native_role_retains_actual_level_and_selected_identity() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let actual = native_role(&codec, &role_packet(), &selected()).unwrap();
        assert_eq!(actual.level, 81);
        assert_eq!(actual.rid, 7);
        assert_eq!(actual.server_id, "ns_300");
        assert_eq!(actual.name, "Fixture");
    }

    #[test]
    fn tower_service_native_role_refuses_foreign_or_invalid_identity() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        for (field, value) in [
            ("rid", json!(8)),
            ("rid", json!(0)),
            ("srv_id", json!("ns_301")),
            ("srv_id", json!("invalid")),
            ("name", json!("Other")),
            ("name", json!(" ")),
            ("name", json!("x".repeat(513))),
        ] {
            let mut row = json!({
                "rid":7,"srv_id":"ns_300","name":"Fixture","lev":81,"gid":9,"gsrv_id":"ns_300",
            });
            row[field] = value;
            assert!(
                native_role(&codec, &packet(10301, row), &selected()).is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn tower_service_native_role_refuses_partial_projected_or_unreceived_packets() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        for fault in [
            "sequence",
            "tail",
            "truncated",
            "missing",
            "projection",
            "command",
        ] {
            let mut current = role_packet();
            match fault {
                "sequence" => current.sequence = 0,
                "tail" => current.tail = vec![0].into(),
                "truncated" => {
                    current.body = current.body[..current.body.len() - 1].to_vec().into()
                }
                "missing" => current.data = None,
                "projection" => current.data.as_mut().unwrap()["lev"] = json!(99),
                "command" => current.command = 10302,
                _ => unreachable!(),
            }
            assert!(
                native_role(&codec, &current, &selected()).is_err(),
                "{fault}"
            );
        }
    }

    #[test]
    fn tower_service_disabled_summary_has_no_claimed_progress_or_actions() {
        let result = disabled();
        assert_eq!(result.task, "tower");
        assert_eq!(result.kind, Kind::Skipped);
        assert_eq!(result.done, 0);
        assert_eq!(result.remaining_rewards, 0);
        assert!(result.evidence.is_empty());
        assert!(result.observations.is_empty());
    }

    #[tokio::test]
    async fn tower_service_raw_reward_entry_refuses_before_operation_or_store_access() {
        let folder = tempfile::tempdir().unwrap();
        let service = LoginService::with_lease_root(folder.path().join("leases")).unwrap();
        let admission = crate::tasks::Admission {
            journal_path: folder.path().join("never-created/free-rewards-v1.sqlite3"),
            legacy_source: None,
            params: Default::default(),
        };
        for key in ["tower", "fx_tower"] {
            let error = service
                .run_tasks(vec![key.into()], 0, 7, "ns_300".into(), admission.clone())
                .await
                .unwrap_err();
            assert_eq!(error, "经济任务必须使用原始已保存参数入口");
            assert!(service.operation.lock().unwrap().is_none());
            assert_eq!(
                service.generation.load(std::sync::atomic::Ordering::SeqCst),
                0
            );
            assert!(service.context.lock().await.is_none());
        }
        assert!(!folder.path().join("never-created").exists());
    }
}

#[cfg(test)]
#[path = "tower/integration_tests.rs"]
mod integration_tests;
