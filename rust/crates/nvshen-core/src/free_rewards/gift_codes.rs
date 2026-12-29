//! Supplied codes only: lifetime role identity, compatible pending mirror, one wire attempt.
use super::{Engine, Kind, Observation, ObservationState, ResultSummary};
use crate::{
    giftcode_sources::Plan,
    legacy_giftcode::Guard,
    login::gateway::Role,
    receipts::gift_codes::{GiftAdmission, Scope},
};
use serde_json::json;

fn human_reason(reason: &str) -> String {
    ["（NotSent）", "（UnknownWrite）", "（UnconfirmedRead）"]
        .into_iter()
        .fold(reason.to_owned(), |reason, suffix| {
            reason.replace(suffix, "")
        })
}
impl Engine<'_> {
    pub async fn gift_codes(&self, plan: &Plan, role: &Role, guard: &mut Guard) -> ResultSummary {
        let mut result = ResultSummary::new("giftcode");
        result.remaining_rewards = plan.codes().len();
        result.observations = plan
            .codes()
            .iter()
            .map(|code| Observation {
                label: format!("禮包碼 {}", code.as_str()),
                state: ObservationState::Pending,
                detail: "本轮尚未处理".into(),
            })
            .collect();
        result.evidence.push(json!({
            "kind":"giftCodes","requested":plan.codes().len(),
            "accepted":0,"alreadyClaimed":0,"rejected":0,"unknownWrite":false,
            "mirrorFinalizationPending":false,"durableAttempts":0,"acknowledgedRequests":0,
            "rewardDeliveryVerified":false,"sources":plan.sources(),
        }));
        let mut selected = None;
        let work = async {
            self.check()?;
            let started = self.clock().await?;
            let wire_scope = self.mutation_scope(role, started)?;
            let mut scope =
                Scope::capture(self.session, role, self.identity, wire_scope, self.cancel).await?;
            guard.check(role.rid, &role.server_id)?;
            self.journal.import_giftcode_terminals(guard)?;
            let mut already = 0usize;
            let mut rejected = 0usize;
            let mut writes = 0usize;
            let mut attempts = 0usize;
            for (position, code) in plan.codes().iter().enumerate() {
                selected = Some(position);
                self.check()?;
                scope.revalidate(self.session, self.cancel).await?;
                guard.check(role.rid, &role.server_id)?;
                let mut permit = match self.journal.reserve_giftcode(&scope, code, guard)? {
                    GiftAdmission::Terminal(terminal) => {
                        already += 1;
                        result.remaining_rewards -= 1;
                        result.evidence[0]["alreadyClaimed"] = json!(already);
                        let mut evidence = terminal.evidence();
                        evidence["code"] = json!(code);
                        result.evidence.push(evidence);
                        result.observations[position].state = ObservationState::Info;
                        result.observations[position].detail =
                            "已有本地兑换记录，本轮未发送".into();
                        continue;
                    }
                    GiftAdmission::Reserved(permit) => permit,
                };
                result.evidence[0]["unknownWrite"] = json!(true);
                result.observations[position].detail = "本次兑换已保留，等待服务端应答".into();
                let index = result.evidence.len();
                result.evidence.push(json!({
                    "command":10945,"code":code,"attemptId":permit.id(),
                    "outcome":"reserved","serverAcceptanceConfirmed":false,
                    "rewardDeliveryVerified":false,
                }));
                let pending = guard.prepare(&permit)?;
                result.evidence[index]["outcome"] = json!("pending");
                let exchange = permit
                    .send_once(self.session, &pending, guard, &mut scope, self.cancel)
                    .await;
                if permit.attempted() {
                    attempts += 1;
                    result.evidence[0]["durableAttempts"] = json!(attempts);
                }
                result.evidence[index]["durableAttempted"] = json!(permit.attempted());
                let ack = match exchange {
                    Ok(ack) => {
                        writes += 1;
                        result.evidence[0]["acknowledgedRequests"] = json!(writes);
                        ack
                    }
                    Err(failure) => {
                        if let Some(finalization) = failure.not_sent {
                            result.evidence[index]["outcome"] = json!("notSent");
                            result.evidence[0]["unknownWrite"] = json!(false);
                            result.evidence[0]["mirrorFinalizationPending"] = json!(true);
                            guard.finalize(&finalization)?;
                            result.evidence[0]["mirrorFinalizationPending"] = json!(false);
                            result.observations[position].state = ObservationState::Failed;
                            result.observations[position].detail =
                                format!("本轮未发送兑换：{}", human_reason(&failure.detail));
                            guard.finish_clean()?;
                            return Err(failure.detail);
                        }
                        result.evidence[index]["outcome"] = json!("unknown");
                        result.evidence[index]["reason"] = json!(failure.detail);
                        result.observations[position].state = ObservationState::Failed;
                        result.observations[position].detail =
                            "兑换结果未知，已保留待核实记录，后续清单未继续".into();
                        return Err(format!(
                            "禮包碼本次结果未知，未重发或继续：{}",
                            failure.detail
                        ));
                    }
                };
                result.evidence[index]["reply"] = ack.reply();
                let finalization = permit
                    .settle_ack(&ack, self.session, &mut scope, guard, &pending, self.cancel)
                    .await?;
                result.evidence[index]["outcome"] = json!(ack.outcome());
                result.evidence[0]["unknownWrite"] = json!(false);
                result.evidence[0]["mirrorFinalizationPending"] = json!(true);
                match ack.outcome() {
                    "accepted" => {
                        result.done += 1;
                        result.remaining_rewards -= 1;
                        result.evidence[index]["serverAcceptanceConfirmed"] = json!(true);
                        result.evidence[0]["accepted"] = json!(result.done);
                        result.observations[position].state = ObservationState::Info;
                        result.observations[position].detail =
                            "服务端已受理兑换；物品、钻石到账未独立核实".into();
                    }
                    "alreadyClaimed" => {
                        already += 1;
                        result.remaining_rewards -= 1;
                        result.evidence[0]["alreadyClaimed"] = json!(already);
                        result.observations[position].state = ObservationState::Info;
                        result.observations[position].detail =
                            "服务端确认已领取，不重复计入本轮兑换".into();
                    }
                    "rejected" => {
                        rejected += 1;
                        result.evidence[0]["rejected"] = json!(rejected);
                        result.observations[position].state = ObservationState::Failed;
                        let reply = ack.reply();
                        let message = reply["msg"].as_str().unwrap_or_default();
                        result.observations[position].detail = if message.is_empty() {
                            "服务端明确拒绝，本轮未重试".into()
                        } else {
                            format!("服务端拒绝：{message}")
                        };
                    }
                    _ => unreachable!("gift permit admits only validated native dispositions"),
                }
                guard.finalize(&finalization)?;
                result.evidence[0]["mirrorFinalizationPending"] = json!(false);
            }
            self.check()?;
            scope.revalidate(self.session, self.cancel).await?;
            guard.finish_clean()?;
            result.kind = if rejected > 0 {
                Kind::Failed
            } else {
                Kind::Completed
            };
            result.detail = if writes == 0 {
                format!("禮包碼已有本地记录 {} 个；本轮未发送兑换", already)
            } else {
                format!(
                    "禮包碼服务端确认 {} 个，已领取 {} 个，拒绝 {} 个",
                    result.done, already, rejected,
                )
            };
            Ok::<(), String>(())
        }
        .await;
        match work {
            Ok(()) => result,
            Err(cause) => {
                if let Some(position) = selected {
                    let observation = &mut result.observations[position];
                    if result.evidence[0]["mirrorFinalizationPending"] == true {
                        observation.state = ObservationState::Pending;
                        observation
                            .detail
                            .push_str("；旧版收据尚未同步，后续已停止");
                    } else if observation.state == ObservationState::Pending {
                        observation.state = ObservationState::Failed;
                        observation.detail = format!("本次未完成：{}", human_reason(&cause));
                    }
                }
                for observation in &mut result.observations {
                    if observation.detail == "本轮尚未处理" {
                        observation.detail = "本轮未处理，前项未完成或任务已停止".into();
                    }
                }
                result.failed(cause)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        codec::{self, Codec, Field},
        legacy_giftcode::role_digest,
        receipts::Journal,
        transport::{Session, PREAMBLE},
    };
    use rusqlite::Connection;
    use serde_json::Value;
    use std::{
        path::{Path, PathBuf},
        sync::Arc,
    };
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    use tokio_util::sync::CancellationToken;

    const NOW: u32 = 1793621877;
    fn role() -> Role {
        Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 1,
        }
    }
    fn identity(alias: &str) -> String {
        crate::spending::identity(alias, "gjx", 7, "ns_300").unwrap()
    }
    fn receipt(root: &Path) -> PathBuf {
        root.join("giftcode_receipts")
            .join(format!("{}.json", role_digest(7, "ns_300").unwrap(),))
    }
    fn zero_fields(fields: &[Field]) -> Value {
        fields
            .iter()
            .map(|field| {
                let value = match field.kind.as_str() {
                    "string" => json!(""),
                    "array" => json!([]),
                    _ => json!(0),
                };
                (field.name.clone(), value)
            })
            .collect()
    }
    fn role_data(codec: &Codec) -> Value {
        let mut value = zero_fields(&codec.schema.recv["10301"]);
        value["rid"] = json!(7);
        value["srv_id"] = json!("ns_300");
        value["name"] = json!("Fixture");
        value
    }
    fn frame(codec: &Codec, command: u16, value: &Value) -> Vec<u8> {
        let body =
            codec::encode_fields(&codec.schema.recv[&command.to_string()], value, 0).unwrap();
        codec::frame(command, &body).unwrap()
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    enum Fault {
        #[default]
        None,
        Eof,
        SecondEof,
        TailAck,
        BadAck,
        UnknownCode,
        DuplicateAck,
        CachedAck,
        CachedAckEof,
        RoleAfter,
        NameAfter,
        ServerAfter,
        BadRoleEvicted,
        DayAfter,
        CancelAfter,
        CancelBefore,
        RoleBefore,
        RejectChangedContext,
        MirrorPrepare,
        MirrorFinalize,
        JournalFinalize,
        MapDrift,
        ClockBack,
        RoleTailAfter,
        StaleBefore,
        EvictedBefore,
        HugeWindow,
        AckAtBarrier,
        AttemptRole,
        AttemptDay,
        AttemptMap,
        AttemptAck,
        AttemptEvicted,
        AttemptCancel,
        AttemptStable,
        SlowClock,
        FrozenClock,
    }
    struct Run {
        result: ResultSummary,
        writes: Vec<String>,
        commands: Vec<u16>,
        journal: Journal,
    }
    async fn run(
        root: &Path,
        journal: Journal,
        codes: &[&str],
        replies: Vec<Value>,
        fault: Fault,
        now: u32,
        alias: &str,
    ) -> Run {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        let remote_cancel = cancel.clone();
        let server_root = root.to_owned();
        let waits_for_attempt = matches!(
            fault,
            Fault::AttemptRole
                | Fault::AttemptDay
                | Fault::AttemptMap
                | Fault::AttemptAck
                | Fault::AttemptEvicted
                | Fault::AttemptCancel
                | Fault::AttemptStable
        );
        let (lock_start, start_lock) = std::sync::mpsc::channel();
        let (lock_held, wait_lock) = std::sync::mpsc::channel();
        let (lock_release, release_lock) = std::sync::mpsc::channel();
        let (attempt_signal, mut attempt_started) = tokio::sync::oneshot::channel();
        let journal_path = root.join("gift.sqlite3");
        let lock_thread = waits_for_attempt.then(|| {
            std::thread::spawn(move || {
                if start_lock.recv().is_err() {
                    return;
                }
                let database = Connection::open(journal_path).unwrap();
                database.execute_batch("BEGIN IMMEDIATE").unwrap();
                lock_held.send(()).unwrap();
                attempt_signal.send(()).unwrap();
                let _ = release_lock.recv();
                database.execute_batch("COMMIT").unwrap();
            })
        });
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, PREAMBLE);
            let mut writes = vec![];
            let mut commands = vec![];
            let mut clocks = 0usize;
            let mut signature = None;
            let mut previous_signature = 0u32;
            let mut current_time = now;
            let clock_started = tokio::time::Instant::now();
            let mut lock_release = Some(lock_release);
            let mut attempt_injected = false;
            loop {
                let size = tokio::select! {
                    size = stream.read_u32() => match size {
                        Ok(size) => size,
                        Err(_) => break,
                    },
                    boundary = &mut attempt_started, if waits_for_attempt && !attempt_injected => {
                        boundary.unwrap();
                        attempt_injected = true;
                        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                        let mut changed = match fault {
                            Fault::AttemptRole => {
                                let mut role = role_data(&codec);
                                role["rid"] = json!(8);
                                frame(&codec, 10301, &role)
                            }
                            Fault::AttemptDay => {
                                current_time = now + 86400;
                                frame(&codec, 1199, &json!({"time":current_time}))
                            }
                            Fault::AttemptMap => {
                                std::fs::write(receipt(&server_root), b"{}").unwrap();
                                vec![]
                            }
                            Fault::AttemptAck => frame(&codec, 10945, &accepted()),
                            Fault::AttemptEvicted => {
                                let mut frames = vec![];
                                for _ in 0..140 {
                                    frames.extend(frame(&codec, 12741, &json!({"msg":"fixture"})));
                                }
                                frames
                            }
                            Fault::AttemptCancel => {
                                remote_cancel.cancel();
                                vec![]
                            }
                            Fault::AttemptStable => vec![],
                            _ => unreachable!(),
                        };
                        if !changed.is_empty() {
                            changed.extend(frame(&codec, 12741, &json!({"msg":"attempt-wait"})));
                            let _ = stream.write_all(&changed).await;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                        lock_release.take().unwrap().send(()).unwrap();
                        continue;
                    }
                };
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                let mut used = 0;
                let values = codec::decode_fields(
                    &codec.schema.send[&command.to_string()],
                    &bytes[2..],
                    &mut used,
                    0,
                )
                .unwrap();
                assert_eq!(used, bytes.len() - 2);
                if command == 1197 {
                    let index = values["idx"].as_u64().unwrap() as u32;
                    assert_eq!(index, previous_signature + 1);
                    previous_signature = index;
                    assert!(signature.replace(values).is_none());
                    continue;
                }
                let signed = signature.take().expect("signed native request");
                assert_eq!(
                    signed,
                    crate::transport::signing_fields(
                        command,
                        signed["idx"].as_u64().unwrap() as u32,
                        signed["time"].as_u64().unwrap() as u32,
                    )
                );
                assert!([1199, 10945].contains(&command));
                commands.push(command);
                let mut pushes = vec![];
                let body = match command {
                    1199 => {
                        assert_eq!(values, json!({}));
                        clocks += 1;
                        if clocks == 2 && matches!(fault, Fault::SlowClock | Fault::FrozenClock) {
                            tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
                        }
                        if clocks == 1 {
                            if [Fault::CachedAck, Fault::CachedAckEof].contains(&fault) {
                                pushes.extend(frame(
                                    &codec,
                                    10945,
                                    &json!({
                                        "code":1,"msg":"stale fixture",
                                    }),
                                ));
                            }
                            pushes.extend(frame(&codec, 10301, &role_data(&codec)));
                        }
                        if clocks == 2 && fault == Fault::RoleBefore {
                            let mut role = role_data(&codec);
                            role["name"] = json!("OtherFixture");
                            pushes.extend(frame(&codec, 10301, &role));
                        }
                        if clocks == 2 && fault == Fault::StaleBefore {
                            pushes.extend(frame(&codec, 10945, &accepted()));
                        }
                        if clocks == 2 && fault == Fault::EvictedBefore {
                            for _ in 0..140 {
                                pushes.extend(codec::frame(12741, &[]).unwrap());
                            }
                        }
                        if clocks >= 3 && fault == Fault::AckAtBarrier {
                            pushes.extend(frame(&codec, 10945, &accepted()));
                        }
                        if clocks == 2 && fault == Fault::CancelBefore {
                            remote_cancel.cancel();
                            break;
                        }
                        codec::encode_fields(
                            &codec.schema.recv["1199"],
                            &json!({"time":if fault == Fault::FrozenClock {
                                current_time
                            } else if fault == Fault::ClockBack && !writes.is_empty() {
                                now - 1
                            } else {
                                current_time.checked_add(u32::try_from(
                                    clock_started.elapsed().as_secs()
                                ).unwrap()).unwrap()
                            }}),
                            0,
                        )
                        .unwrap()
                    }
                    10945 => {
                        let code = values["card_id"].as_str().unwrap();
                        assert_eq!(values, json!({"card_id":code}));
                        writes.push(code.to_owned());
                        // Fail finalization after the real wire was sent.
                        // Installing this trigger before reservation is now
                        // correctly rejected as a changed receipt schema.
                        if fault == Fault::JournalFinalize {
                            Connection::open(server_root.join("gift.sqlite3"))
                                .unwrap()
                                .execute_batch(
                                    "CREATE TRIGGER deny_gift_terminal BEFORE UPDATE OF state
                                     ON free_reward_receipts WHEN NEW.task='giftcode' AND NEW.state='confirmed'
                                     BEGIN SELECT RAISE(ABORT,'synthetic finalize failure'); END;",
                                )
                                .unwrap();
                        }
                        if [Fault::Eof, Fault::CachedAckEof].contains(&fault)
                            || fault == Fault::SecondEof && writes.len() == 2
                        {
                            break;
                        }
                        if fault == Fault::CancelAfter {
                            remote_cancel.cancel();
                            break;
                        }
                        if [
                            Fault::RoleAfter,
                            Fault::NameAfter,
                            Fault::ServerAfter,
                            Fault::RejectChangedContext,
                        ]
                        .contains(&fault)
                        {
                            let mut role = role_data(&codec);
                            if fault == Fault::RoleAfter {
                                role["rid"] = json!(8);
                            } else if fault == Fault::ServerAfter {
                                role["srv_id"] = json!("ns_301");
                            } else {
                                role["name"] = json!("OtherFixture");
                            }
                            pushes.extend(frame(&codec, 10301, &role));
                        }
                        if fault == Fault::BadRoleEvicted {
                            pushes.extend(codec::frame(10301, &[0]).unwrap());
                            for _ in 0..140 {
                                pushes.extend(codec::frame(12741, &[]).unwrap());
                            }
                        }
                        if fault == Fault::RoleTailAfter {
                            let mut body = codec::encode_fields(
                                &codec.schema.recv["10301"],
                                &role_data(&codec),
                                0,
                            )
                            .unwrap();
                            body.push(99);
                            pushes.extend(codec::frame(10301, &body).unwrap());
                        }
                        if fault == Fault::DayAfter {
                            current_time += 86400;
                        }
                        if fault == Fault::ClockBack {
                            current_time -= 1;
                        }
                        if fault == Fault::HugeWindow {
                            for _ in 0..140 {
                                pushes.extend(codec::frame(12741, &[]).unwrap());
                            }
                        }
                        if fault == Fault::MapDrift {
                            std::fs::write(receipt(&server_root), b"{}").unwrap();
                        }
                        let reply = if fault == Fault::UnknownCode {
                            json!({"code":2,"msg":"unknown fixture"})
                        } else if fault == Fault::RejectChangedContext {
                            json!({"code":0,"msg":"fixture invalid"})
                        } else {
                            replies[writes.len() - 1].clone()
                        };
                        if fault == Fault::DuplicateAck {
                            pushes.extend(frame(&codec, 10945, &reply));
                        }
                        let mut body = if fault == Fault::BadAck {
                            vec![1, 0]
                        } else {
                            codec::encode_fields(&codec.schema.recv["10945"], &reply, 0).unwrap()
                        };
                        if fault == Fault::TailAck {
                            body.push(99);
                        }
                        body
                    }
                    _ => unreachable!(),
                };
                pushes.extend(codec::frame(command, &body).unwrap());
                let split = pushes.len() / 2;
                if stream.write_all(&pushes[..split]).await.is_err() {
                    break;
                }
                tokio::task::yield_now().await;
                if stream.write_all(&pushes[split..]).await.is_err() {
                    break;
                }
            }
            (commands, writes)
        });
        let session = Session::connect(
            address,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        let mut guard = Guard::acquire(root, 7, "ns_300").unwrap();
        if fault == Fault::MirrorPrepare {
            guard.inject_prepare_failure();
        }
        if fault == Fault::MirrorFinalize {
            guard.inject_finalize_failure();
        }
        if fault == Fault::JournalFinalize {
            let mut seed = journal
                .reserve(
                    &identity("schema-seed"),
                    crate::receipts::FreeAction::Sign,
                    "fixture-schema",
                    i64::from(now),
                    &json!({"fixture":true}),
                )
                .unwrap();
            seed.cancel_unsent().unwrap();
        }
        let plan = Plan::synthetic(codes);
        let id = identity(alias);
        let started = std::time::Instant::now();
        let session = Arc::new(session);
        let result = if waits_for_attempt {
            let current_session = Arc::clone(&session);
            let current_journal = journal.clone();
            let current_cancel = cancel.clone();
            tokio::task::spawn_blocking(move || {
                crate::receipts::gift_codes::set_attempt_boundary(Some(Box::new(move || {
                    lock_start.send(()).unwrap();
                    wait_lock.recv().unwrap();
                })));
                let result = tokio::runtime::Handle::current().block_on(async {
                    Engine::new(&current_session, &current_journal, &id, &current_cancel)
                        .unwrap()
                        .gift_codes(&plan, &role(), &mut guard)
                        .await
                });
                crate::receipts::gift_codes::set_attempt_boundary(None);
                result
            })
            .await
            .unwrap()
        } else {
            let result = Engine::new(&session, &journal, &id, &cancel)
                .unwrap()
                .gift_codes(&plan, &role(), &mut guard)
                .await;
            drop(guard);
            result
        };
        session.close().await;
        let (commands, writes) = server.await.unwrap();
        if let Some(thread) = lock_thread {
            thread.join().unwrap();
            assert!(started.elapsed() >= std::time::Duration::from_millis(300));
        }
        Run {
            result,
            writes,
            commands,
            journal,
        }
    }
    fn accepted() -> Value {
        json!({"code":1,"msg":"fixture accepted"})
    }
    fn new_journal(root: &Path) -> Journal {
        Journal::new(&root.join("gift.sqlite3"))
    }
    fn state(root: &Path) -> Vec<String> {
        let db = Connection::open(root.join("gift.sqlite3")).unwrap();
        let mut query = db
            .prepare(
                "SELECT state FROM free_reward_receipts WHERE task='giftcode' ORDER BY created,id",
            )
            .unwrap();
        query
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }
    fn saved(root: &Path) -> Value {
        serde_json::from_slice(&std::fs::read(receipt(root)).unwrap()).unwrap()
    }
    fn post_ack_native_rows(root: &Path, foreign_only: bool) -> Vec<Vec<rusqlite::types::Value>> {
        let db = Connection::open(root.join("gift.sqlite3")).unwrap();
        let sql = if foreign_only {
            "SELECT * FROM free_reward_receipts WHERE task<>'giftcode' ORDER BY rowid"
        } else {
            "SELECT * FROM free_reward_receipts ORDER BY rowid"
        };
        let mut statement = db.prepare(sql).unwrap();
        let columns = statement.column_count();
        statement
            .query_map([], |row| {
                (0..columns)
                    .map(|column| row.get(column))
                    .collect::<Result<Vec<_>, _>>()
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }

    async fn post_ack_final_publication_case(cancel_at_boundary: bool) {
        use crate::receipts::{gift_codes::GiftAdmission, FreeAction};
        use std::sync::atomic::{AtomicBool, Ordering};

        struct ResetPostPrepare;
        impl Drop for ResetPostPrepare {
            fn drop(&mut self) {
                crate::receipts::gift_codes::set_post_prepare_boundary(None);
            }
        }
        crate::receipts::gift_codes::set_post_prepare_boundary(None);
        let _reset = ResetPostPrepare;
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        let journal = new_journal(root);
        let foreign = crate::spending::identity("prior-unknown", "gjx", 8, "ns_301").unwrap();
        let mut old = journal
            .reserve(
                &foreign,
                FreeAction::Sign,
                "prior-immutable-unknown",
                i64::from(NOW),
                &json!({"prior":"immutable"}),
            )
            .unwrap();
        old.prepare_send(i64::from(NOW)).unwrap();
        drop(old);
        let foreign_before = post_ack_native_rows(root, true);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, PREAMBLE);
            let anchor = std::time::Instant::now();
            let mut commands = Vec::new();
            let mut writes = Vec::new();
            let mut signature = None;
            let mut previous_index = 0_u32;
            let mut initialized = false;
            while let Ok(size) = stream.read_u32().await {
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                let mut used = 0;
                let value = codec::decode_fields(
                    &codec.schema.send[&command.to_string()],
                    &bytes[2..],
                    &mut used,
                    0,
                )
                .unwrap();
                assert_eq!(used, bytes.len() - 2);
                if command == 1197 {
                    previous_index += 1;
                    assert_eq!(value["idx"], previous_index);
                    assert!(signature.replace(value).is_none());
                    continue;
                }
                let signed: Value = signature.take().expect("signed post-ACK native request");
                assert_eq!(
                    signed,
                    crate::transport::signing_fields(
                        command,
                        previous_index,
                        signed["time"].as_u64().unwrap() as u32,
                    )
                );
                commands.push(command);
                let mut outgoing = Vec::new();
                if !initialized {
                    outgoing.extend(frame(&codec, 10301, &role_data(&codec)));
                    initialized = true;
                }
                let reply = match command {
                    1199 => {
                        assert_eq!(value, json!({}));
                        json!({"time":NOW+anchor.elapsed().as_secs() as u32})
                    }
                    10945 => {
                        assert_eq!(value, json!({"card_id":"FIXTURE_ONE"}));
                        assert!(writes.is_empty(), "post-ACK pending action was sent twice");
                        writes.push("FIXTURE_ONE".to_string());
                        accepted()
                    }
                    _ => panic!("unexpected post-ACK regression command {command}"),
                };
                outgoing.extend(frame(&codec, command, &reply));
                let split = outgoing.len() / 2;
                stream.write_all(&outgoing[..split]).await.unwrap();
                tokio::task::yield_now().await;
                stream.write_all(&outgoing[split..]).await.unwrap();
            }
            assert!(
                signature.is_none(),
                "post-ACK fixture emitted an orphan signature"
            );
            (commands, writes)
        });

        let cancel = CancellationToken::new();
        let session = Session::connect(
            address,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        let mut guard = Guard::acquire(root, 7, "ns_300").unwrap();
        let clock = session.observe_clock(&cancel).await.unwrap();
        let started = clock.server_time(&session).unwrap();
        let account = identity("post-ack-original");
        let wire_scope =
            crate::run_scope::RunScope::from_native(&session, &role(), started, &clock).unwrap();
        let mut scope = Scope::capture(&session, &role(), &account, wire_scope, &cancel)
            .await
            .unwrap();
        journal.import_giftcode_terminals(&guard).unwrap();
        let plan = Plan::synthetic(&["FIXTURE_ONE"]);
        let mut permit = match journal
            .reserve_giftcode(&scope, &plan.codes()[0], &mut guard)
            .unwrap()
        {
            GiftAdmission::Reserved(permit) => permit,
            GiftAdmission::Terminal(_) => panic!("new post-ACK fixture unexpectedly terminal"),
        };
        let pending = guard.prepare(&permit).unwrap();
        let ack = permit
            .send_once(&session, &pending, &guard, &mut scope, &cancel)
            .await
            .unwrap_or_else(|failure| {
                panic!("positive native ACK not reached: {}", failure.detail)
            });
        assert_eq!(ack.outcome(), "accepted");
        assert_eq!(ack.reply()["code"], 1);
        assert!(permit.attempted());
        assert_eq!(state(root), ["attempted"]);
        assert_eq!(saved(root), json!({"FIXTURE_ONE":"pending"}));
        let native_before = post_ack_native_rows(root, false);
        let map_before = std::fs::read(receipt(root)).unwrap();
        let lock = receipt(root).with_extension("lock");
        let lock_before = std::fs::read(&lock).unwrap();
        assert!(pending.matches(
            &role_digest(7, "ns_300").unwrap(),
            &plan.codes()[0],
            permit.id(),
            std::str::from_utf8(&lock_before).unwrap(),
        ));
        guard.check(7, "ns_300").unwrap();

        let reached = Arc::new(AtomicBool::new(false));
        let callback_reached = Arc::clone(&reached);
        let callback_cancel = cancel.clone();
        let callback_root = root.to_owned();
        let callback_rows = native_before.clone();
        let callback_map = map_before.clone();
        let callback_lock = lock_before.clone();
        crate::receipts::gift_codes::set_post_prepare_boundary(Some(Box::new(move || {
            assert!(!callback_reached.swap(true, Ordering::SeqCst));
            assert_eq!(post_ack_native_rows(&callback_root, false), callback_rows);
            assert_eq!(
                std::fs::read(receipt(&callback_root)).unwrap(),
                callback_map
            );
            assert_eq!(
                std::fs::read(receipt(&callback_root).with_extension("lock")).unwrap(),
                callback_lock
            );
            if cancel_at_boundary {
                callback_cancel.cancel();
            }
        })));
        let settled = permit
            .settle_ack(&ack, &session, &mut scope, &guard, &pending, &cancel)
            .await;
        crate::receipts::gift_codes::set_post_prepare_boundary(None);
        assert!(
            reached.load(Ordering::SeqCst),
            "successful ACK did not reach its final actual Scope preparation"
        );
        assert!(
            session.is_connected(),
            "caller cancellation must not fake a remote close"
        );

        if cancel_at_boundary {
            let error = match settled {
                Err(error) => error,
                Ok(_) => panic!("cancelled post-ACK publication settled a terminal receipt"),
            };
            assert!(error.contains("取消"), "{error}");
            assert!(!error.contains("NotSent"), "{error}");
            assert_eq!(state(root), ["attempted"]);
            assert_eq!(post_ack_native_rows(root, false), native_before);
            assert_eq!(std::fs::read(receipt(root)).unwrap(), map_before);
            assert_eq!(std::fs::read(&lock).unwrap(), lock_before);
            guard.check(7, "ns_300").unwrap();

            let reopened = new_journal(root);
            assert!(reopened
                .ensure_clear(&role_digest(7, "ns_300").unwrap(), "giftcode")
                .is_err());
            let reopened_cancel = CancellationToken::new();
            let new_plan = Plan::synthetic(&["FIXTURE_ONE", "FIXTURE_TWO"]);
            let stopped = Engine::new(
                &session,
                &reopened,
                &identity("post-ack-reopened-alias"),
                &reopened_cancel,
            )
            .unwrap()
            .gift_codes(&new_plan, &role(), &mut guard)
            .await;
            assert_eq!(stopped.kind, Kind::Failed, "{}", stopped.detail);
            assert_eq!(stopped.done, 0);
            assert!(stopped.detail.contains("未确认"), "{}", stopped.detail);
            assert_eq!(post_ack_native_rows(root, false), native_before);
            assert_eq!(std::fs::read(receipt(root)).unwrap(), map_before);
            assert_eq!(std::fs::read(&lock).unwrap(), lock_before);
            drop(permit);
            drop(guard);
            assert!(Guard::acquire(root, 7, "ns_300").is_err());
            assert_eq!(std::fs::read(receipt(root)).unwrap(), map_before);
            assert_eq!(std::fs::read(&lock).unwrap(), lock_before);
            assert_eq!(post_ack_native_rows(root, false), native_before);
        } else {
            let finalization = settled.unwrap();
            guard.finalize(&finalization).unwrap();
            guard.finish_clean().unwrap();
            assert_eq!(state(root), ["confirmed"]);
            assert_eq!(saved(root), json!({"FIXTURE_ONE":"accepted"}));
            assert!(!lock.exists());
            let db = Connection::open(root.join("gift.sqlite3")).unwrap();
            let after: String = db
                .query_row(
                    "SELECT after_json FROM free_reward_receipts WHERE task='giftcode'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            let after: Value = serde_json::from_str(&after).unwrap();
            let ordering = &after["ack"];
            assert!(
                ordering["beforeSequence"].as_u64().unwrap()
                    < ordering["sequence"].as_u64().unwrap()
            );
            assert!(
                ordering["sequence"].as_u64().unwrap()
                    < ordering["barrierSequence"].as_u64().unwrap()
            );
            drop(permit);
            drop(guard);
        }
        assert_eq!(post_ack_native_rows(root, true), foreign_before);
        session.close().await;
        let (commands, writes) = server.await.unwrap();
        assert_eq!(writes, ["FIXTURE_ONE"]);
        assert_eq!(
            commands.iter().filter(|command| **command == 10945).count(),
            1
        );
        let ack_position = commands
            .iter()
            .position(|command| *command == 10945)
            .unwrap();
        assert!(commands[..ack_position].contains(&1199));
        assert!(commands[ack_position + 1..].contains(&1199));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn accepted_gift_final_publication_cancel_keeps_attempted_mirror_and_reopen_fence() {
        post_ack_final_publication_case(true).await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn accepted_gift_same_day_final_publication_control_settles_once_with_wire_barriers() {
        post_ack_final_publication_case(false).await;
    }

    #[tokio::test]
    async fn advancing_native_clock_allows_slow_exchange_but_frozen_clock_is_not_sent() {
        for (fault, completed) in [(Fault::SlowClock, true), (Fault::FrozenClock, false)] {
            let folder = tempfile::tempdir().unwrap();
            let observed = run(
                folder.path(),
                new_journal(folder.path()),
                &["FIXTURE_ONE"],
                vec![accepted()],
                fault,
                NOW,
                "fixture",
            )
            .await;
            assert_eq!(
                observed.result.kind,
                if completed {
                    Kind::Completed
                } else {
                    Kind::Failed
                },
                "{}",
                observed.result.detail
            );
            assert_eq!(observed.result.done, usize::from(completed));
            assert_eq!(observed.writes.len(), usize::from(completed));
            assert_eq!(
                state(folder.path()),
                [if completed { "confirmed" } else { "not_sent" }]
            );
            assert_eq!(observed.result.evidence[0]["unknownWrite"], false);
            assert!(!receipt(folder.path()).with_extension("lock").exists());
            if !completed {
                assert_eq!(observed.result.evidence[1]["outcome"], "notSent");
                assert_eq!(saved(folder.path()), json!({}));
            }
        }
    }
    #[tokio::test]
    async fn attempted_transition_writer_wait_rechecks_scope_map_and_ack_window_before_wire() {
        for fault in [
            Fault::AttemptRole,
            Fault::AttemptDay,
            Fault::AttemptMap,
            Fault::AttemptAck,
            Fault::AttemptEvicted,
            Fault::AttemptCancel,
        ] {
            let folder = tempfile::tempdir().unwrap();
            let observed = run(
                folder.path(),
                new_journal(folder.path()),
                &["FIXTURE_ONE"],
                vec![accepted()],
                fault,
                NOW,
                "fixture",
            )
            .await;
            assert_eq!(observed.result.kind, Kind::Failed, "{fault:?}");
            assert!(
                observed.writes.is_empty(),
                "attempted-transition wait sent stale redemption for {fault:?}: {:?}",
                observed.writes,
            );
            if fault == Fault::AttemptMap {
                assert_eq!(state(folder.path()), ["attempted"]);
                assert!(observed.result.evidence[0]["unknownWrite"] == true);
                assert_eq!(saved(folder.path()), json!({}));
                assert!(receipt(folder.path()).with_extension("lock").exists());
            } else {
                assert_eq!(state(folder.path()), ["not_sent"], "{fault:?}");
                assert_eq!(saved(folder.path()), json!({}), "{fault:?}");
                assert!(!receipt(folder.path()).with_extension("lock").exists());
                assert!(observed.result.evidence[0]["unknownWrite"] == false);
                assert_eq!(observed.result.evidence[1]["outcome"], "notSent");
                assert_eq!(observed.result.evidence[1]["durableAttempted"], true);
            }
            assert_eq!(observed.result.done, 0);
        }
        let folder = tempfile::tempdir().unwrap();
        let observed = run(
            folder.path(),
            new_journal(folder.path()),
            &["FIXTURE_ONE"],
            vec![accepted()],
            Fault::AttemptStable,
            NOW,
            "fixture",
        )
        .await;
        assert_eq!(
            observed.result.kind,
            Kind::Completed,
            "{}",
            observed.result.detail
        );
        assert_eq!(observed.writes, ["FIXTURE_ONE"]);
        assert_eq!(observed.result.done, 1);
        assert_eq!(state(folder.path()), ["confirmed"]);
        assert_eq!(saved(folder.path()), json!({"FIXTURE_ONE":"accepted"}));
        assert!(!receipt(folder.path()).with_extension("lock").exists());
    }
    #[tokio::test]
    async fn actual_signed_tcp_acceptance_mirrors_and_lifetime_dedupes_next_day_alias() {
        let folder = tempfile::tempdir().unwrap();
        let run1 = run(
            folder.path(),
            new_journal(folder.path()),
            &["FIXTURE_ONE", "FIXTURE_TWO"],
            vec![accepted(), accepted()],
            Fault::None,
            NOW,
            "alias-a",
        )
        .await;
        assert_eq!(run1.result.kind, Kind::Completed, "{}", run1.result.detail);
        assert_eq!(run1.result.done, 2);
        assert_eq!(run1.result.observations.len(), 2);
        assert!(run1.result.observations.iter().all(|observation| {
            observation.state == ObservationState::Info
                && observation.detail.contains("服务端已受理")
                && !observation.detail.contains("10945")
        }));
        assert_eq!(run1.writes, ["FIXTURE_ONE", "FIXTURE_TWO"]);
        assert_eq!(run1.commands, [1199, 1199, 10945, 1199, 1199, 10945, 1199]);
        assert_eq!(
            saved(folder.path()),
            json!({
                "FIXTURE_ONE":"accepted","FIXTURE_TWO":"accepted",
            })
        );
        assert!(!receipt(folder.path()).with_extension("lock").exists());
        let run2 = run(
            folder.path(),
            run1.journal,
            &["FIXTURE_ONE", "FIXTURE_TWO"],
            vec![],
            Fault::None,
            NOW + 86400,
            "new-alias-channel-context",
        )
        .await;
        assert_eq!(run2.result.kind, Kind::Completed, "{}", run2.result.detail);
        assert_eq!(run2.result.done, 0);
        assert!(run2.writes.is_empty());
        assert_eq!(run2.result.evidence[0]["alreadyClaimed"], 2);
        assert!(run2.result.observations.iter().all(|observation| {
            observation.state == ObservationState::Info
                && observation.detail.contains("已有本地兑换记录")
        }));
        assert_eq!(run2.result.evidence[0]["rewardDeliveryVerified"], false);
        assert_eq!(state(folder.path()), ["confirmed", "confirmed"]);
    }
    #[tokio::test]
    async fn exact_original_already_messages_are_terminal_but_similar_text_is_rejected() {
        let contract: Value =
            serde_json::from_str(include_str!("../../../../data/giftcode-contract.json")).unwrap();
        for message in contract["alreadyClaimedMessages"].as_array().unwrap() {
            let folder = tempfile::tempdir().unwrap();
            let fixture = run(
                folder.path(),
                new_journal(folder.path()),
                &["FIXTURE_ONE"],
                vec![json!({"code":0,"msg":format!("\u{1c}{}。!！", message.as_str().unwrap())})],
                Fault::None,
                NOW,
                "fixture",
            )
            .await;
            assert_eq!(
                fixture.result.kind,
                Kind::Completed,
                "{}",
                fixture.result.detail
            );
            assert_eq!(fixture.result.done, 0);
            assert_eq!(fixture.result.evidence[0]["alreadyClaimed"], 1);
            assert_eq!(
                saved(folder.path()),
                json!({"FIXTURE_ONE":"alreadyClaimed"})
            );
        }
        let folder = tempfile::tempdir().unwrap();
        let fixture = run(
            folder.path(),
            new_journal(folder.path()),
            &["FIXTURE_ONE", "FIXTURE_TWO"],
            vec![
                json!({"code":0,"msg":"fixture 已经领取过该礼包 suffix"}),
                accepted(),
            ],
            Fault::None,
            NOW,
            "fixture",
        )
        .await;
        assert_eq!(fixture.result.kind, Kind::Failed);
        assert_eq!(fixture.result.done, 1);
        assert_eq!(fixture.result.evidence[0]["rejected"], 1);
        assert_eq!(
            fixture.result.observations[0].state,
            ObservationState::Failed
        );
        assert!(fixture.result.observations[0]
            .detail
            .contains("fixture 已经领取过该礼包 suffix"));
        assert_eq!(fixture.writes.len(), 2);
        assert_eq!(saved(folder.path()), json!({"FIXTURE_TWO":"accepted"}));
        assert!(!receipt(folder.path()).with_extension("lock").exists());
        let retry = run(
            folder.path(),
            fixture.journal,
            &["FIXTURE_ONE"],
            vec![accepted()],
            Fault::None,
            NOW + 86400,
            "fixture-next-request",
        )
        .await;
        assert_eq!(
            retry.result.kind,
            Kind::Completed,
            "{}",
            retry.result.detail
        );
        assert_eq!(retry.result.done, 1);
        assert_eq!(retry.writes, ["FIXTURE_ONE"]);
    }
    #[tokio::test]
    async fn original_python_positive_refusal_and_already_transcripts_match_native_results() {
        let contract: Value =
            serde_json::from_str(include_str!("../../../../data/giftcode-contract.json")).unwrap();
        for source in contract["cases"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|source| {
                let name = source["name"].as_str().unwrap();
                name == "accepted-and-local-repeat"
                    || name == "explicit-refusal-continues"
                    || name.starts_with("already-")
            })
        {
            let transcript = source["transcript"].as_array().unwrap();
            let codes = transcript
                .iter()
                .map(|entry| entry["values"]["card_id"].as_str().unwrap())
                .collect::<Vec<_>>();
            let replies = transcript
                .iter()
                .map(|entry| entry["reply"].clone())
                .collect();
            let folder = tempfile::tempdir().unwrap();
            let fixture = run(
                folder.path(),
                new_journal(folder.path()),
                &codes,
                replies,
                Fault::None,
                NOW,
                "original-transcript",
            )
            .await;
            let original = &source["pythonResult"];
            assert_eq!(
                fixture.result.kind != Kind::Failed,
                original["ok"],
                "{source}"
            );
            assert_eq!(json!(fixture.result.done), original["done"], "{source}");
            for counter in [
                "accepted",
                "alreadyClaimed",
                "rejected",
                "rewardDeliveryVerified",
            ] {
                assert_eq!(
                    fixture.result.evidence[0][counter], original["summary"][counter],
                    "{source}"
                );
            }
            assert_eq!(fixture.writes, codes, "{source}");
            let original_map = source["originalReceipts"]
                .as_object()
                .unwrap()
                .values()
                .next()
                .unwrap();
            assert_eq!(saved(folder.path()), *original_map, "{source}");
        }
    }
    #[tokio::test]
    async fn partial_success_then_eof_keeps_both_native_and_original_pending_fences() {
        let folder = tempfile::tempdir().unwrap();
        let fixture = run(
            folder.path(),
            new_journal(folder.path()),
            &["FIXTURE_ONE", "FIXTURE_TWO", "FIXTURE_THREE"],
            vec![accepted(), accepted()],
            Fault::SecondEof,
            NOW,
            "fixture",
        )
        .await;
        assert_eq!(fixture.result.kind, Kind::Failed);
        assert_eq!(fixture.result.done, 1);
        assert_eq!(fixture.writes, ["FIXTURE_ONE", "FIXTURE_TWO"]);
        assert_eq!(fixture.result.evidence[0]["unknownWrite"], true);
        assert_eq!(
            fixture.result.observations[1].state,
            ObservationState::Failed
        );
        assert!(fixture.result.observations[1].detail.contains("结果未知"));
        assert_eq!(
            fixture.result.observations[2].state,
            ObservationState::Pending
        );
        assert!(fixture.result.observations[2].detail.contains("本轮未处理"));
        assert_eq!(
            saved(folder.path()),
            json!({
                "FIXTURE_ONE":"accepted","FIXTURE_TWO":"pending",
            })
        );
        let original = std::fs::read(receipt(folder.path())).unwrap();
        let lock = receipt(folder.path()).with_extension("lock");
        let lock_bytes = std::fs::read(&lock).unwrap();
        assert!(Guard::acquire(folder.path(), 7, "ns_300").is_err());
        assert_eq!(std::fs::read(receipt(folder.path())).unwrap(), original);
        assert_eq!(std::fs::read(&lock).unwrap(), lock_bytes);
        let role = role_digest(7, "ns_300").unwrap();
        assert!(new_journal(folder.path())
            .ensure_clear(&role, "giftcode")
            .is_err());
        assert!(fixture
            .journal
            .ensure_clear(&identity("fixture"), "sign")
            .is_ok());
    }
    #[tokio::test]
    async fn malformed_duplicate_stale_and_lost_context_acknowledgements_remain_unknown() {
        for fault in [
            Fault::Eof,
            Fault::TailAck,
            Fault::BadAck,
            Fault::UnknownCode,
            Fault::DuplicateAck,
            Fault::CachedAckEof,
            Fault::RoleAfter,
            Fault::NameAfter,
            Fault::ServerAfter,
            Fault::BadRoleEvicted,
            Fault::DayAfter,
            Fault::CancelAfter,
            Fault::RejectChangedContext,
            Fault::ClockBack,
            Fault::RoleTailAfter,
            Fault::HugeWindow,
            Fault::AckAtBarrier,
        ] {
            let folder = tempfile::tempdir().unwrap();
            let fixture = run(
                folder.path(),
                new_journal(folder.path()),
                &["FIXTURE_ONE", "FIXTURE_TWO"],
                vec![accepted(), accepted()],
                fault,
                NOW,
                "fixture",
            )
            .await;
            assert_eq!(fixture.result.kind, Kind::Failed, "{fault:?}");
            assert_eq!(fixture.result.done, 0, "{fault:?}");
            assert_eq!(fixture.writes, ["FIXTURE_ONE"], "{fault:?}");
            assert_eq!(
                saved(folder.path()),
                json!({"FIXTURE_ONE":"pending"}),
                "{fault:?}"
            );
            assert_eq!(state(folder.path()), ["attempted"], "{fault:?}");
            assert!(
                receipt(folder.path()).with_extension("lock").exists(),
                "{fault:?}"
            );
        }
    }
    #[tokio::test]
    async fn cached_ack_is_never_reused_and_an_actual_new_exchange_is_required() {
        let folder = tempfile::tempdir().unwrap();
        let fixture = run(
            folder.path(),
            new_journal(folder.path()),
            &["FIXTURE_ONE"],
            vec![accepted()],
            Fault::CachedAck,
            NOW,
            "fixture",
        )
        .await;
        assert_eq!(
            fixture.result.kind,
            Kind::Completed,
            "{}",
            fixture.result.detail
        );
        assert_eq!(fixture.writes, ["FIXTURE_ONE"]);
        assert_eq!(fixture.result.done, 1);
    }
    #[tokio::test]
    async fn same_live_unsent_cancellation_is_audited_and_mirrored_without_wire() {
        for fault in [
            Fault::CancelBefore,
            Fault::RoleBefore,
            Fault::StaleBefore,
            Fault::EvictedBefore,
        ] {
            let folder = tempfile::tempdir().unwrap();
            let fixture = run(
                folder.path(),
                new_journal(folder.path()),
                &["FIXTURE_ONE"],
                vec![accepted()],
                fault,
                NOW,
                "fixture",
            )
            .await;
            assert_eq!(fixture.result.kind, Kind::Failed, "{fault:?}");
            assert!(fixture.writes.is_empty(), "{fault:?}");
            assert_eq!(state(folder.path()), ["not_sent"], "{fault:?}");
            assert_eq!(saved(folder.path()), json!({}), "{fault:?}");
            assert!(
                !receipt(folder.path()).with_extension("lock").exists(),
                "{fault:?}"
            );
            assert_eq!(fixture.result.evidence[0]["unknownWrite"], false);
        }
    }
    #[tokio::test]
    async fn reservation_pending_and_finalization_failures_preserve_original_order() {
        for fault in [
            Fault::MirrorPrepare,
            Fault::MirrorFinalize,
            Fault::JournalFinalize,
        ] {
            let folder = tempfile::tempdir().unwrap();
            let fixture = run(
                folder.path(),
                new_journal(folder.path()),
                &["FIXTURE_ONE", "FIXTURE_TWO"],
                vec![accepted(), accepted()],
                fault,
                NOW,
                "fixture",
            )
            .await;
            assert_eq!(fixture.result.kind, Kind::Failed, "{fault:?}");
            assert!(
                receipt(folder.path()).with_extension("lock").exists(),
                "{fault:?}"
            );
            if fault == Fault::MirrorPrepare {
                assert!(fixture.writes.is_empty());
                assert_eq!(state(folder.path()), ["reserved"]);
                assert!(!receipt(folder.path()).exists());
            } else {
                assert_eq!(fixture.writes, ["FIXTURE_ONE"]);
                assert_eq!(saved(folder.path()), json!({"FIXTURE_ONE":"pending"}));
                assert_eq!(
                    state(folder.path()),
                    [if fault == Fault::MirrorFinalize {
                        "confirmed"
                    } else {
                        "attempted"
                    },]
                );
                assert_eq!(
                    fixture.result.done,
                    usize::from(fault == Fault::MirrorFinalize)
                );
            }
        }
    }
    #[tokio::test]
    async fn external_map_drift_stops_without_overwriting_foreign_bytes() {
        let folder = tempfile::tempdir().unwrap();
        let fixture = run(
            folder.path(),
            new_journal(folder.path()),
            &["FIXTURE_ONE", "FIXTURE_TWO"],
            vec![accepted(), accepted()],
            Fault::MapDrift,
            NOW,
            "fixture",
        )
        .await;
        assert_eq!(fixture.result.kind, Kind::Failed);
        assert_eq!(fixture.writes, ["FIXTURE_ONE"]);
        assert_eq!(std::fs::read(receipt(folder.path())).unwrap(), b"{}");
        assert!(receipt(folder.path()).with_extension("lock").exists());
    }
    #[tokio::test]
    async fn old_terminal_imports_have_provenance_not_fabricated_current_attempts() {
        let folder = tempfile::tempdir().unwrap();
        let path = receipt(folder.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let original = b"{ \"FIXTURE_ONE\": \"accepted\", \"FIXTURE_TWO\": \"alreadyClaimed\" }";
        std::fs::write(&path, original).unwrap();
        let fixture = run(
            folder.path(),
            new_journal(folder.path()),
            &["FIXTURE_ONE", "FIXTURE_TWO"],
            vec![],
            Fault::None,
            NOW,
            "fixture",
        )
        .await;
        assert_eq!(
            fixture.result.kind,
            Kind::Completed,
            "{}",
            fixture.result.detail
        );
        assert!(fixture.writes.is_empty());
        assert_eq!(fixture.result.done, 0);
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let db = Connection::open(folder.path().join("gift.sqlite3")).unwrap();
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM free_reward_receipts WHERE task='giftcode'",
                [],
                |row| row.get::<_, usize>(0),
            )
            .unwrap(),
            0
        );
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM giftcode_lifetime_outcomes_v1 WHERE source='legacyReceipt'",
                [],
                |row| row.get::<_, usize>(0),
            )
            .unwrap(),
            2
        );
        std::fs::write(
            &path,
            br#"{"FIXTURE_ONE":"alreadyClaimed","FIXTURE_TWO":"alreadyClaimed"}"#,
        )
        .unwrap();
        let conflict = run(
            folder.path(),
            fixture.journal,
            &["FIXTURE_ONE"],
            vec![],
            Fault::None,
            NOW + 86400,
            "fixture",
        )
        .await;
        assert_eq!(conflict.result.kind, Kind::Failed);
        assert!(conflict.writes.is_empty());
        std::fs::write(&path, b"{}").unwrap();
        let missing_unselected = run(
            folder.path(),
            conflict.journal,
            &["FIXTURE_NEW"],
            vec![accepted()],
            Fault::None,
            NOW + 86400,
            "fixture",
        )
        .await;
        assert_eq!(missing_unselected.result.kind, Kind::Failed);
        assert!(missing_unselected.writes.is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), b"{}");
    }
}
