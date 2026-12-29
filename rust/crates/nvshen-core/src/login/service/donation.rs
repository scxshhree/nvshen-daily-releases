use super::{LoginService, Operation};
use crate::{
    codec::Codec,
    economic_callers::{EconomicSelection, EconomicWriteAdmission, ExecutionAdmission},
    free_rewards::ResultSummary,
    legacy_admission::EconomicTask,
    login::gateway::Role,
    run_scope::{Constraints, NativeClockUse, RunScope},
    transport::{Packet, Session},
};

fn native_role(codec: &Codec, packet: &Packet, expected: &Role) -> Result<Role, String> {
    if packet.command != 10301 {
        return Err("公會捐獻缺少原生角色资料".into());
    }
    let data = crate::economic_resources::complete_native_packet(codec, packet)
        .map_err(|_| "公會捐獻原生角色资料不完整")?;
    let actual: Role =
        serde_json::from_value(data.clone()).map_err(|_| "公會捐獻原生角色字段无效")?;
    if actual.rid == 0
        || !crate::login::directory::valid_server_id(&actual.server_id)
        || actual.name.trim().is_empty()
        || actual.name.len() > 512
        || actual.rid != expected.rid
        || actual.server_id != expected.server_id
        || actual.name != expected.name
    {
        return Err("公會捐獻当前角色与所选角色不符".into());
    }
    Ok(actual)
}

impl LoginService {
    #[allow(clippy::too_many_arguments)]
    fn donation_context(
        &self,
        operation: &Operation,
        session: &Session,
        admission: &ExecutionAdmission,
        selected: &EconomicSelection,
        held: Option<&EconomicWriteAdmission>,
        identity: &str,
    ) -> Result<(), String> {
        self.active(operation)?;
        if !session.is_connected() {
            return Err("公會捐獻原连接已断开".into());
        }
        crate::login::legacy_process::ensure_absent()?;
        super::recheck_economic_before_native_reads(
            admission,
            selected,
            held,
            identity,
            EconomicTask::Donation,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn run_donation_task(
        &self,
        operation: &Operation,
        session: &Session,
        expected: &Role,
        admission: &ExecutionAdmission,
        selected: &EconomicSelection,
        identity: &str,
    ) -> Result<ResultSummary, String> {
        self.active(operation)?;
        admission.recheck_selected_settings(selected)?;
        let original = admission.clone();
        let selection = selected.clone();
        let owner = identity.to_owned();
        let owner_role = expected.clone();
        let held =
            tokio::task::spawn_blocking(move || {
                original.prepare_economic_for_role(&selection, &owner, &owner_role)
            })
                .await
                .map_err(|_| "公會捐獻原账本检查未完成")??;
        self.donation_context(
            operation,
            session,
            admission,
            selected,
            held.as_ref(),
            identity,
        )?;

        let codec = Codec::new(crate::PROTOCOL).map_err(|_| "协议目录不可用")?;
        let packet = session
            .latest_role()
            .await
            .ok_or("公會捐獻缺少当前连接原生角色资料")?;
        self.donation_context(
            operation,
            session,
            admission,
            selected,
            held.as_ref(),
            identity,
        )?;
        let role = native_role(&codec, &packet, expected)?;
        let clock = session
            .observe_clock_for(&operation.cancel, NativeClockUse::MutationPreparation)
            .await
            .map_err(|cause| format!("公會捐獻原生时间读取失败：{cause}"))?;
        self.donation_context(
            operation,
            session,
            admission,
            selected,
            held.as_ref(),
            identity,
        )?;
        let started = clock
            .server_time_for(session, NativeClockUse::MutationPreparation)
            .map_err(|cause| cause.to_string())?;
        let scope = RunScope::from_native(session, &role, started, &clock)?;
        scope
            .prepare(session, &Constraints::role_day(), &operation.cancel)
            .await
            .map_err(|cause| cause.to_string())?;
        self.donation_context(
            operation,
            session,
            admission,
            selected,
            held.as_ref(),
            identity,
        )?;
        let engine = crate::donation::engine::Engine::new(
            session,
            &role,
            &scope,
            &clock,
            admission,
            selected,
            held.as_ref(),
            identity,
            &operation.cancel,
        )?;
        // The engine owns any confirmed prefix even when cancellation ends its tail.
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
            json!({
                "rid":7,"srv_id":"ns_300","name":"Fixture","lev":81,
                "gid":9,"gsrv_id":"ns_300",
            }),
        )
    }

    #[test]
    fn native_role_uses_full_same_identity_and_current_native_level() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let actual = native_role(&codec, &role_packet(), &selected()).unwrap();
        assert_eq!(actual.level, 81);
        assert_eq!(actual.rid, 7);
        assert_eq!(actual.server_id, "ns_300");
        assert_eq!(actual.name, "Fixture");
    }

    #[test]
    fn native_role_refuses_a_foreign_or_invalid_native_identity() {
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
            let mut value_row = json!({
                "rid":7,"srv_id":"ns_300","name":"Fixture","lev":81,
                "gid":9,"gsrv_id":"ns_300",
            });
            value_row[field] = value;
            assert!(
                native_role(&codec, &packet(10301, value_row), &selected()).is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn native_role_refuses_unreceived_tail_partial_or_projected_fields() {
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
                    current.body = current.body[..current.body.len() - 1].to_vec().into();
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
}

#[cfg(all(test, windows))]
#[path = "donation/integration_tests.rs"]
mod integration_tests;

impl LoginService{
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn run_daily_donation_task_v8(
        &self,
        operation: &Operation,
        session: &Session,
        expected: &Role,
        admission: &ExecutionAdmission,
        selected: &EconomicSelection,
        identity: &str,
        step:std::sync::Arc<crate::daily_complete::DailyStep>,
    ) -> Result<crate::donation::engine::daily_complete::DailyDonationRun, String> {
        if step.key()!="donate"||step.identity()!=identity{return Err("Foreign original complete DAILY donation".into());}step.read_current(session.scope_nonce())?;
        self.active(operation)?;
        admission.recheck_selected_settings(selected)?;
        let original = admission.clone();
        let selection = selected.clone();
        let owner = identity.to_owned();
        let owner_role = expected.clone();
        let held =
            tokio::task::spawn_blocking(move || {
                original.prepare_economic_for_role(&selection, &owner, &owner_role)
            })
                .await
                .map_err(|_| "公會捐獻原账本检查未完成")??;
        self.donation_context(
            operation,
            session,
            admission,
            selected,
            held.as_ref(),
            identity,
        )?;

        let codec = Codec::new(crate::PROTOCOL).map_err(|_| "协议目录不可用")?;
        let packet = session
            .latest_role()
            .await
            .ok_or("公會捐獻缺少当前连接原生角色资料")?;
        self.donation_context(
            operation,
            session,
            admission,
            selected,
            held.as_ref(),
            identity,
        )?;
        let role = native_role(&codec, &packet, expected)?;
        let clock = session
            .observe_clock_for(&operation.cancel, NativeClockUse::MutationPreparation)
            .await
            .map_err(|cause| format!("公會捐獻原生时间读取失败：{cause}"))?;
        self.donation_context(
            operation,
            session,
            admission,
            selected,
            held.as_ref(),
            identity,
        )?;
        let started = clock
            .server_time_for(session, NativeClockUse::MutationPreparation)
            .map_err(|cause| format!("捐献入口 {}：{cause}",line!()))?;
        let scope = RunScope::from_native(session, &role, started, &clock)?;
        scope
            .prepare(session, &Constraints::role_day(), &operation.cancel)
            .await
            .map_err(|cause| format!("捐献入口 {}：{cause}",line!()))?;
        self.donation_context(
            operation,
            session,
            admission,
            selected,
            held.as_ref(),
            identity,
        )?;
        let engine = crate::donation::engine::Engine::new(
            session,
            &role,
            &scope,
            &clock,
            admission,
            selected,
            held.as_ref(),
            identity,
            &operation.cancel,
        )?;
        // The engine owns any confirmed prefix even when cancellation ends its tail.
        Ok(engine.run_daily(step).await)
    }
}
