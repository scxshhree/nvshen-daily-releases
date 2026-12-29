use super::{Engine, Kind, Observation, ObservationState, ResultSummary};
use crate::{
    legacy_idle::Pool, login::gateway::Role, receipts::FreeAction, run_scope::WireAssetObservation,
    transport::Packet,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, time::Instant};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Acknowledgment {
    code: u8,
    msg: String,
}
fn reset_confirmed(
    before: &Pool,
    after: &Pool,
    elapsed: std::time::Duration,
) -> Result<bool, String> {
    let old = before.rewards()?;
    let fresh = after.rewards()?;
    Ok(after.hook_time < before.hook_time
        && f64::from(after.hook_time) <= elapsed.as_secs_f64() + 2.0
        && fresh
            .iter()
            .all(|(id, amount)| *amount <= old.get(id).copied().unwrap_or(0)))
}
fn amount(value: &Value, field: &str) -> Option<u32> {
    value[field]
        .as_u64()
        .and_then(|number| u32::try_from(number).ok())
}
fn energy(value: Option<&Value>) -> Result<(u32, u32), String> {
    value
        .filter(|value| crate::login::gateway::valid_assets(value))
        .and_then(|value| Some((amount(value, "energy")?, amount(value, "energy_max")?)))
        .filter(|(current, capacity)| *capacity > 0 && current <= capacity)
        .ok_or_else(|| "掛機獎勵当前情报余额或上限未确认，未领取".into())
}
fn accumulating(original: &Pool, fresh: &Pool, elapsed: std::time::Duration) -> Result<(), String> {
    let old = original.rewards()?;
    let current = fresh.rewards()?;
    let bound = elapsed.as_secs_f64() + 2.0;
    // There is no generation ID. A pool young enough to reset and regrow
    // during this observation gap cannot identify the original accumulation.
    if f64::from(original.hook_time) <= bound
        || fresh.hook_time < original.hook_time
        || f64::from(fresh.hook_time - original.hook_time) > bound
        || old
            .iter()
            .any(|(id, amount)| current.get(id).is_none_or(|fresh| fresh < amount))
    {
        return Err("掛機獎勵原奖励池已重置、回退或累积时间无法确认，未领取".into());
    }
    Ok(())
}
fn has_headroom(current: u32, capacity: u32, expected: u32, headroom: u32) -> bool {
    u64::from(current) + u64::from(expected) + u64::from(headroom) <= u64::from(capacity)
}
fn deferred(result: &mut ResultSummary, current: u32, capacity: u32, expected: u32, headroom: u32) {
    result.kind = Kind::Deferred;
    result.detail = format!(
        "情报空位不足，暂缓领取掛機獎勵：当前 {current}/{capacity}，待领 {expected}，预留 {headroom}"
    );
    result.observations[0].state = ObservationState::Pending;
    result.evidence.push(
        json!({"deferred":true,"energy":current,"energyMax":capacity,
        "expectedEnergy":expected,"headroom":headroom,"gameplayWrites":0}),
    );
}
fn credit(packets: &[Packet], wire: Option<&WireAssetObservation>, expected: u32) -> Value {
    let Some(wire) = wire else {
        return json!({"assetEvidence":"wire-baseline-not-observed","energyGain":null,
            "energyCreditVerified":false});
    };
    let baseline = wire
        .snapshot()
        .filter(|snapshot| snapshot.sequence <= wire.sequence());
    let Ok((before, capacity)) = energy(baseline.and_then(|snapshot| snapshot.data.as_ref())) else {
        return json!({"assetEvidence":"wire-baseline-invalid","energyGain":null,
            "energyCreditVerified":false,"assetBoundary":wire.sequence(),
            "wireAssetSequence":baseline.map(|snapshot|snapshot.sequence)});
    };
    let latest = packets
        .iter()
        .filter(|packet| packet.command == 10302 && packet.sequence > wire.sequence())
        .max_by_key(|packet| packet.sequence);
    let Some(packet) = latest else {
        return json!({"assetEvidence":"not-observed","energyGain":null,"energyCreditVerified":false});
    };
    let current = packet
        .data
        .as_ref()
        .filter(|value| packet.tail.is_empty() && crate::login::gateway::valid_assets(value));
    let Some(current) = current else {
        return json!({"assetEvidence":"invalid","energyGain":null,"energyCreditVerified":false,
            "assetSequence":packet.sequence});
    };
    let gain = amount(current, "energy").map(|after| i64::from(after) - i64::from(before));
    let room = capacity - before;
    let capped = expected > room && amount(current, "energy_max") == Some(capacity)
        && amount(current, "energy") == Some(capacity);
    json!({"assetEvidence":"valid","energyGain":gain,
        "energyCreditVerified":expected>0 && gain==Some(i64::from(expected)),
        "energyOverflow":capped.then(||expected-room),
        "assetSequence":packet.sequence,"assetBoundary":wire.sequence(),
        "wireAssetSequence":baseline.map(|snapshot|snapshot.sequence),
        "wireEnergy":before})
}
fn observation(pool: &Pool, rewards: &BTreeMap<u32, u32>) -> Observation {
    let positive = rewards.values().filter(|amount| **amount > 0).count();
    Observation {
        label: "掛機獎勵".into(),
        state: if positive > 0 {
            ObservationState::Ready
        } else {
            ObservationState::Info
        },
        detail: format!(
            "累积 {} 秒，{} 种奖励，待领情报 {}",
            pool.hook_time,
            positive,
            rewards.get(&7).copied().unwrap_or(0)
        ),
    }
}
impl Engine<'_> {
    pub async fn idle(
        &self,
        dry: bool,
        defer_intelligence: bool,
        intelligence_headroom: u32,
        role: &Role,
    ) -> ResultSummary {
        self.idle_observed(dry, defer_intelligence, intelligence_headroom, role)
            .await
            .0
    }
    pub(crate) async fn idle_observed(
        &self,
        dry: bool,
        defer_intelligence: bool,
        intelligence_headroom: u32,
        role: &Role,
    ) -> (ResultSummary, super::phase_facts::PhaseFacts) {
        let mut facts = super::phase_facts::PhaseFacts::new();
        let mut result = ResultSummary::new("hangji");
        let work = async {
            if intelligence_headroom > 100000 {
                return Err("掛機獎勵情报预留必须为0至100000".into());
            }
            if !dry {
                self.receipt_journal().ensure_clear_with_approval(self.identity, "hangji", self.full_approval)?;
            }
            let (scope, constraints) = self.basic_scope(role).await?;
            let original_at = Instant::now();
            let before = Pool::parse(self.basic_read(&scope, &constraints, 13017).await?)?;
            facts.observed_idle(before.clone(),self.identity,self.session.scope_nonce());
            self.basic_guard(&scope, &constraints).await?;
            let rewards = before.rewards()?;
            let expected_energy = rewards.get(&7).copied().unwrap_or(0);
            result.observations.push(observation(&before, &rewards));
            result.evidence.push(
                json!({"command":13017,"reply":before,"expectedRewards":rewards,
                "poolResetConfirmed":false,"energyCreditVerified":false}),
            );
            if !rewards.values().any(|amount| *amount > 0) {
                result.kind = if dry { Kind::Queried } else { Kind::Ready };
                result.detail = "掛機獎勵尚无可领取奖励".into();
                return Ok::<(), String>(());
            }
            if dry {
                result.kind = Kind::Queried;
                result.detail = format!(
                    "掛機獎勵可领 {} 种，情报 {expected_energy}；仅查询",
                    rewards.values().filter(|amount| **amount > 0).count()
                );
                return Ok(());
            }
            let assets = self.session.latest_assets().await;
            let before_assets = assets.as_ref().and_then(|snapshot| snapshot.data.as_ref());
            let (before_energy, before_capacity) = energy(before_assets)?;
            if defer_intelligence
                && !has_headroom(
                    before_energy,
                    before_capacity,
                    expected_energy,
                    intelligence_headroom,
                )
            {
                facts.deferred();
                deferred(
                    &mut result,
                    before_energy,
                    before_capacity,
                    expected_energy,
                    intelligence_headroom,
                );
                return Ok(());
            }
            let composite_inventory=self.composite_baseline(role).await?;
            let checked = self.basic_guard(&scope, &constraints).await?;
            let now = checked.server_time();
            let before_proof = json!({"pool":before,"assets":before_assets,
                "expectedRewards":rewards,"deferIntelligence":defer_intelligence,
                "intelligenceHeadroom":intelligence_headroom});
            let cycle = format!("pool-at-{now}-seconds-{}", before.hook_time);
            #[cfg(test)]
            tests::durable_boundary(false);
            self.prepare_dispatch_phase_receipts()?;
            let mut permit = self.receipt_journal().reserve(
                self.identity,
                FreeAction::IdleReward,
                &cycle,
                now,
                &before_proof,
            )?;
            facts.reserved();
            let original_custody = self.dispatch_receipts.clone()
                .or_else(|| self.receipt_journal().daily_idle_custody());
            let terminal_input = original_custody.map(|custody|
                permit.original_idle_terminal_input(&before_proof, &cycle, self.session.scope_nonce(), custody)
            ).transpose()?;
            #[cfg(test)]
            tests::durable_boundary(true);
            permit.prepare_send(now)?;
            let preflight = async {
                let protected_at = Instant::now();
                let protected = Pool::parse(self.basic_read(&scope, &constraints, 13017).await?)?;
                accumulating(&before, &protected, original_at.elapsed())?;
                let protected_rewards = protected.rewards()?;
                let assets = self.session.latest_assets().await;
                let protected_assets = assets.as_ref().and_then(|snapshot| snapshot.data.as_ref());
                let (protected_energy, capacity) = energy(protected_assets)?;
                let expected_energy = protected_rewards.get(&7).copied().unwrap_or(0);
                // Admission ends at handoff; the claim's own credit must not fail postproof.
                let mut send_constraints = crate::run_scope::Constraints::role_day();
                if defer_intelligence
                    && has_headroom(
                        protected_energy,
                        capacity,
                        expected_energy,
                        intelligence_headroom,
                    )
                {
                    send_constraints
                        .require_idle_headroom(expected_energy, intelligence_headroom)?;
                }
                let guard = self.basic_send_guard(&scope, &send_constraints).await?;
                Ok::<_, String>((
                    protected_at,
                    protected,
                    protected_rewards,
                    protected_assets.cloned(),
                    protected_energy,
                    capacity,
                    expected_energy,
                    guard,
                ))
            }
            .await;
            let (
                protected_at,
                protected,
                protected_rewards,
                protected_assets,
                protected_energy,
                capacity,
                expected_energy,
                guard,
            ) = match preflight {
                Ok(checked) => checked,
                Err(cause) => {
                    result.evidence.push(json!({"command":13018,"prepared":true,
                        "attempted":false,"confirmed":false,"notSent":true,"reason":cause}));
                    return Err(match permit.cancel_prepared_unsent() {
                        Ok(()) => {
                            facts.unsent_saved();
                            cause
                        }
                        Err(saved) => format!("{cause}；未发送凭据保存失败：{saved}"),
                    });
                }
            };
            if defer_intelligence
                && !has_headroom(
                    protected_energy,
                    capacity,
                    expected_energy,
                    intelligence_headroom,
                )
            {
                result
                    .evidence
                    .push(json!({"command":13018,"prepared":true,"attempted":false,
                    "confirmed":false,"notSent":true,"protectedPool":protected,
                    "protectedAssets":protected_assets,"expectedRewards":protected_rewards}));
                permit.cancel_prepared_unsent()?;
                facts.unsent_saved();
                facts.deferred();
                deferred(
                    &mut result,
                    protected_energy,
                    capacity,
                    expected_energy,
                    intelligence_headroom,
                );
                return Ok(());
            }
            result
                .evidence
                .push(json!({"command":13018,"attempted":true,"confirmed":false,
                "poolResetConfirmed":false,"energyCreditVerified":false,"assetBoundary":null,
                "protectedPool":protected,"protectedAssets":protected_assets,
                "expectedRewards":protected_rewards}));
            let index = result.evidence.len() - 1;
            #[cfg(test)]
            tests::handoff_boundary();
            let sent = permit
                .send_prepared_guarded(self.session, &guard, self.cancel)
                .await;
            let wire_assets = guard.wire_assets();
            let boundary = wire_assets.map(WireAssetObservation::sequence);
            let wire_assets_proof = wire_assets.map(|wire| {
                json!({
                    "receiveSequence":wire.sequence(),
                    "assetSequence":wire.snapshot().map(|snapshot|snapshot.sequence),
                    "assets":wire.snapshot().and_then(|snapshot|snapshot.data.as_ref()),
                })
            });
            result.evidence[index]["assetBoundary"] = json!(boundary);
            result.evidence[index]["wireAssets"] = json!(wire_assets_proof);
            let packet = match sent {
                Ok(packet) => packet,
                Err(cause) => {
                    result.evidence[index]["notSent"] = json!(cause.not_sent);
                    result.evidence[index]["attempted"] = json!(!cause.not_sent);
                    if cause.not_sent_saved {
                        facts.unsent_saved();
                    }
                    return Err(cause.detail);
                }
            };
            let composite_ack=packet.clone();
            let accepted = Self::ack(packet)?;
            let ack: Acknowledgment = serde_json::from_value(accepted.clone())
                .map_err(|_| "掛機獎勵领取应答不完整，未重发")?;
            if ack.code != 1 {
                return Err(format!(
                    "掛機獎勵领取未被确认，原请求保留待核实，未重发：{}",
                    ack.msg
                ));
            }
            let reader = super::dispatch_result::ResultReader::after_ack(self, &scope, &constraints)?;
            let mut after = Pool::parse(reader.idle_pool().await?)?;
            if after == protected {
                // An accepted claim can briefly return the pre-claim pool.
                // Re-read only; never issue another 13018.
                tokio::select! {
                    _ = self.cancel.cancelled() => return Err("挂机奖励复查已取消".into()),
                    _ = tokio::time::sleep(std::time::Duration::from_millis(500)) => {}
                }
                after = Pool::parse(reader.idle_pool().await?)?;
            }
            let observed = reader.guard().await?;
            let elapsed = protected_at.elapsed();
            if !reset_confirmed(&protected, &after, elapsed)? {
                return Err("掛機獎勵已受理，但奖励池重置未确认，未重发".into());
            }
            reader.check()?;
            let credit = credit(&self.session.cached().await, wire_assets, expected_energy);
            let composite_delivery=if let(Some(before),Some(track))=(&composite_inventory,&self.composite){
                let after=self.composite_inventory(track.scope(),role).await?;
                let awards=protected_rewards.iter().map(|(bid,amount)|(*bid,u64::from(*amount))).collect();
                let history=track.scope().native_history(before.cursor(),after.cursor())?;
                let windows=track.scope().completed_read_windows(before.cursor(),after.cursor())?;
                Some(before.confirmed_windows(&self.codec,&after,&composite_ack,&history,&awards,&windows)?)
            }else{None};
            reader.guard().await?;
            let mut proof = json!({"before":before_proof,"preflight":{"pool":protected,
                "assets":protected_assets,"expectedRewards":protected_rewards},
                "ack":accepted,"after":after,"wireScope":observed.evidence(),
                "wireAssets":wire_assets_proof,
                "elapsedSeconds":elapsed.as_secs_f64(),"poolResetConfirmed":true,"credit":credit});
            if let Some(delivery)=composite_delivery{proof["compositeDelivery"]=delivery;}
            result.done = 1;
            *result.evidence.last_mut().unwrap() = json!({"command":13018,"attempted":true,
                "confirmed":false,"receiptConfirmed":false,"poolResetConfirmed":true,"after":after,
                "elapsedSeconds":elapsed.as_secs_f64(),"credit":credit,
                "protectedPool":protected,"protectedAssets":protected_assets,
                "expectedRewards":protected_rewards,"assetBoundary":boundary,
                "wireAssets":wire_assets_proof});
            let terminal = match terminal_input {
                Some(input) => permit.confirm_idle_terminal_original(input, &proof).map(Some),
                None => permit.confirm(&proof).map(|()| None),
            }.map_err(|cause| {
                format!("掛機獎勵池重置已确认，但收据保存失败，原请求仍待核实：{cause}")
            })?;
            let evidence = result.evidence.last_mut().unwrap();
            evidence["receiptConfirmed"] = json!(true);
            evidence["confirmed"] = json!(true);
            facts.confirmed(1);
            if let Some(terminal) = terminal { facts.retain_idle(terminal)?; }
            result.kind = Kind::Completed;
            result.observations[0] = observation(&after, &after.rewards()?);
            result.detail = if credit["energyCreditVerified"] == true {
                format!("掛機獎勵池重置已确认；情报到账 +{expected_energy}")
            } else if let (Some(gain), Some(overflow)) = (credit["energyGain"].as_u64(), credit["energyOverflow"].as_u64()) {
                format!("掛機獎勵池重置已确认；情报到账 +{gain}，达到上限，溢出 {overflow}")
            } else {
                "掛機獎勵池重置已确认；情报到账未独立确认".into()
            };
            Ok(())
        }
        .await;
        self.daily_end("hangji",work.is_ok());
        match work {
            Ok(()) => {
                facts.succeeded();
                (result, facts)
            }
            Err(cause) => (result.failed(cause), facts),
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
    type DurableHook = Option<(bool, Box<dyn FnOnce()>)>;
    std::thread_local! {
        static DURABLE_BOUNDARY: std::cell::RefCell<DurableHook> =
            const { std::cell::RefCell::new(None) };
        static HANDOFF_BOUNDARY: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
            const { std::cell::RefCell::new(None) };
    }
    pub(super) fn durable_boundary(prepared: bool) {
        DURABLE_BOUNDARY.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.as_ref().is_some_and(|(wanted, _)| *wanted == prepared) {
                let (_, hook) = slot.take().unwrap();
                hook();
            }
        });
    }
    pub(super) fn handoff_boundary() {
        HANDOFF_BOUNDARY.with(|slot| {
            if let Some(hook) = slot.borrow_mut().take() {
                hook();
            }
        });
    }
    const NOW: u32 = 1793621877;
    fn role() -> Role {
        Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 100,
        }
    }
    fn role_data(codec: &Codec) -> Value {
        let mut value: Value = codec.schema.recv["10301"]
            .iter()
            .map(|field| {
                let value = match field.kind.as_str() {
                    "string" => json!(""),
                    "array" => json!([]),
                    _ => json!(0),
                };
                (field.name.clone(), value)
            })
            .collect();
        value["rid"] = json!(7);
        value["srv_id"] = json!("ns_300");
        value["name"] = json!("Fixture");
        value["lev"] = json!(100);
        value
    }
    fn packet(codec: &Codec, sequence: u64, command: u16, data: Value) -> Packet {
        let body =
            codec::encode_fields(&codec.schema.recv[&command.to_string()], &data, 0).unwrap();
        Packet {
            sequence,
            command,
            body: body.into(),
            data: Some(data),
            tail: vec![].into(),
        }
    }
    fn observed_assets(latest: Option<crate::assets::Snapshot>) -> crate::run_scope::SendGuard {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let role_packet = packet(&codec, 1, 10301, role_data(&codec));
        let clock_packet = packet(&codec, 2, 1199, json!({"time":NOW}));
        let clock = crate::run_scope::NativeClock::from_packet(&codec, &clock_packet);
        let nonce = crate::assets::SessionNonce::generate();
        let scope = crate::run_scope::RunScope::synthetic(&role(), NOW.into(), nonce).unwrap();
        let guard = scope
            .check(
                &codec,
                nonce,
                Some(&role_packet),
                Some(&clock),
                0,
                &crate::run_scope::Constraints::role_day(),
            )
            .unwrap();
        guard.record_wire_assets(5, latest.as_ref()).unwrap();
        guard
    }
    fn frame(codec: &Codec, command: u16, value: &Value) -> Vec<u8> {
        codec::frame(
            command,
            &codec::encode_fields(&codec.schema.recv[&command.to_string()], value, 0).unwrap(),
        )
        .unwrap()
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Fault {
        None,
        NoCredit,
        UnchangedCredit,
        InvalidCredit,
        ConfirmFailure,
        NoEnergyReward,
        Eof,
        CancelBefore,
        CancelAfter,
        NewDay,
        Reject,
        NoReset,
        DelayedReset,
        SlowReset,
        ExtraReward,
        Duplicate,
        Zero,
        Deferred,
        MissingCapacity,
    }
    fn pool(seconds: u32, energy: u32) -> Value {
        json!({"hook_time":seconds,"list":[{"bid":7,"num":energy}]})
    }
    async fn fixture(
        fault: Fault,
        dry: bool,
        defer: bool,
    ) -> (ResultSummary, Vec<u16>, tempfile::TempDir, Journal) {
        let folder = tempfile::tempdir().unwrap();
        let journal_path = folder.path().join("receipts.sqlite3");
        let fixture_journal_path = journal_path.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            let initial = json!({"lev":100,"coin":100,"activity":0,
                "energy":if fault==Fault::Deferred {27000}else{1000},
                "energy_max":if fault==Fault::MissingCapacity {0}else{27000}});
            let initial = codec::encode_fields(&codec.schema.recv["10302"], &initial, 0).unwrap();
            stream
                .write_all(&codec::frame(10302, &initial).unwrap())
                .await
                .unwrap();
            stream
                .write_all(&frame(&codec, 10301, &role_data(&codec)))
                .await
                .unwrap();
            let mut calls = vec![];
            let mut sent = false;
            let mut delayed = true;
            let anchor = Instant::now();
            let mut signature = None;
            let mut signature_index = 0;
            while let Ok(size) = stream.read_u32().await {
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                let mut at = 0;
                let values = codec::decode_fields(
                    &codec.schema.send[&command.to_string()],
                    &bytes[2..],
                    &mut at,
                    0,
                )
                .unwrap();
                assert_eq!(at, bytes.len() - 2);
                if command == 1197 {
                    signature_index += 1;
                    assert_eq!(values["idx"], signature_index);
                    assert!(signature.replace(values).is_none());
                    continue;
                }
                let signed = signature.take().expect("signed idle request");
                assert_eq!(
                    signed,
                    crate::transport::signing_fields(
                        command,
                        signature_index,
                        signed["time"].as_u64().unwrap() as u32
                    )
                );
                calls.push(command);
                let value = match command {
                    1199 => json!({"time":NOW+anchor.elapsed().as_secs() as u32}),
                    13017 if !sent => {
                        if fault == Fault::Duplicate {
                            json!({"hook_time":600,"list":[{"bid":7,"num":100},{"bid":7,"num":100}]})
                        } else if fault == Fault::NoEnergyReward {
                            json!({"hook_time":600,"list":[{"bid":5,"num":100}]})
                        } else {
                            pool(600, if fault == Fault::Zero { 0 } else { 100 })
                        }
                    }
                    13017 => match fault {
                        Fault::NoReset => pool(600, 100),
                        Fault::DelayedReset if delayed => {
                            delayed = false;
                            pool(600, 100)
                        }
                        Fault::SlowReset => pool(300, 50),
                        Fault::ExtraReward => {
                            json!({"hook_time":1,"list":[{"bid":99999,"num":500}]})
                        }
                        _ => pool(0, 0),
                    },
                    13018 => {
                        sent = true;
                        assert_eq!(bytes.len(), 2);
                        if fault == Fault::ConfirmFailure {
                            let db = rusqlite::Connection::open(&fixture_journal_path).unwrap();
                            db.execute_batch(
                                "CREATE TRIGGER fixture_fail_confirm BEFORE UPDATE
                                ON free_reward_receipts WHEN NEW.state='confirmed'
                                BEGIN SELECT RAISE(FAIL,'synthetic confirmation failure'); END;",
                            )
                            .unwrap();
                        }
                        if fault == Fault::Eof {
                            break;
                        }
                        if fault == Fault::CancelAfter {
                            server_cancel.cancel();
                            break;
                        }
                        if fault == Fault::NewDay {
                            stream
                                .write_all(
                                    &codec::frame(1199, &(NOW + 86400).to_be_bytes()).unwrap(),
                                )
                                .await
                                .unwrap();
                        }
                        if fault != Fault::NoCredit {
                            let assets = json!({"lev":100,"coin":100,"activity":0,
                                "energy":if [Fault::UnchangedCredit,Fault::NoEnergyReward].contains(&fault) {1000}else{1100},"energy_max":27000});
                            let mut body =
                                codec::encode_fields(&codec.schema.recv["10302"], &assets, 0)
                                    .unwrap();
                            if fault == Fault::InvalidCredit {
                                body.push(1);
                            }
                            stream
                                .write_all(&codec::frame(10302, &body).unwrap())
                                .await
                                .unwrap();
                        }
                        json!({"code":if fault==Fault::Reject {0}else{1},"msg":""})
                    }
                    _ => panic!("unexpected idle command {command}"),
                };
                let body =
                    codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
                        .unwrap();
                stream
                    .write_all(&codec::frame(command, &body).unwrap())
                    .await
                    .unwrap();
            }
            calls
        });
        let session = Session::connect(
            address,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        let journal = Journal::new(&journal_path);
        let identity = crate::spending::identity("fixture", "gjx", 7, "fixture").unwrap();
        let engine = Engine::new(&session, &journal, &identity, &cancel).unwrap();
        if fault == Fault::CancelBefore {
            cancel.cancel();
        }
        let result = engine.idle(dry, defer, 2000, &role()).await;
        if result.kind == Kind::Failed
            && ![
                Fault::Duplicate,
                Fault::MissingCapacity,
                Fault::CancelBefore,
            ]
            .contains(&fault)
        {
            let reopened = Journal::new(&folder.path().join("receipts.sqlite3"));
            let restart = Engine::new(&session, &reopened, &identity, &cancel)
                .unwrap()
                .idle(false, defer, 2000, &role())
                .await;
            assert_eq!(restart.kind, Kind::Failed);
            assert!(restart.detail.contains("未确认"));
        }
        session.close().await;
        (result, server.await.unwrap(), folder, journal)
    }
    #[test]
    fn bounded_reset_requires_real_elapsed_time_and_preserves_item_bounds() {
        let before = Pool::parse(pool(600, 100)).unwrap();
        assert!(reset_confirmed(
            &before,
            &Pool::parse(pool(2, 1)).unwrap(),
            std::time::Duration::ZERO
        )
        .unwrap());
        assert!(!reset_confirmed(
            &before,
            &Pool::parse(pool(3, 1)).unwrap(),
            std::time::Duration::ZERO
        )
        .unwrap());
        assert!(reset_confirmed(
            &before,
            &Pool::parse(pool(3, 1)).unwrap(),
            std::time::Duration::from_secs(1)
        )
        .unwrap());
        assert!(!reset_confirmed(
            &before,
            &Pool::parse(pool(600, 1)).unwrap(),
            std::time::Duration::from_secs(999)
        )
        .unwrap());
        assert!(!reset_confirmed(
            &before,
            &Pool::parse(pool(1, 101)).unwrap(),
            std::time::Duration::ZERO
        )
        .unwrap());
    }
    #[test]
    fn credit_requires_valid_actual_wire_baseline_and_later_full_snapshot() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let full = |sequence, current| {
            packet(
                &codec,
                sequence,
                10302,
                json!({
                    "lev":100,"coin":100,"activity":0,"energy":current,"energy_max":27000,
                }),
            )
        };
        let post = full(8, 1100);
        let no_wire = credit(std::slice::from_ref(&post), None, 100);
        assert_eq!(no_wire["energyCreditVerified"], false);
        assert!(no_wire["energyGain"].is_null());
        for latest in [
            None,
            Some(crate::assets::Snapshot {
                sequence: 4,
                data: None,
            }),
            Some(crate::assets::Snapshot::full(
                4,
                Some(json!({
                    "lev":100,"coin":100,"activity":0,"energy":true,"energy_max":27000,
                })),
            )),
            Some(crate::assets::Snapshot::full(
                4,
                Some(json!({
                    "lev":100,"coin":100,"activity":0,"energy":1000,
                })),
            )),
            Some(crate::assets::Snapshot::full(
                4,
                Some(json!({
                    "lev":100,"coin":100,"activity":0,"energy":1000,"energy_max":0,
                })),
            )),
        ] {
            let guard = observed_assets(latest);
            let proof = credit(std::slice::from_ref(&post), guard.wire_assets(), 100);
            assert_eq!(proof["energyCreditVerified"], false);
            assert!(proof["energyGain"].is_null());
        }
        let guard = observed_assets(Some(crate::assets::Snapshot::full(
            4,
            Some(json!({
                "lev":100,"coin":100,"activity":0,"energy":1100,"energy_max":27000,
            })),
        )));
        for (current, gain, verified) in [(1100, 0, false), (1200, 100, true)] {
            let proof = credit(&[full(8, current)], guard.wire_assets(), 100);
            assert_eq!(proof["wireEnergy"], 1100);
            assert_eq!(proof["energyGain"], gain);
            assert_eq!(proof["energyCreditVerified"], verified);
            assert_eq!(proof["assetBoundary"], 5);
            assert_eq!(proof["wireAssetSequence"], 4);
        }
        let old = credit(&[full(5, 1200)], guard.wire_assets(), 100);
        assert_eq!(old["energyCreditVerified"], false);
        assert!(old["energyGain"].is_null());
        let capped = credit(&[full(8, 27000)], guard.wire_assets(), 25926);
        assert_eq!(capped["energyGain"], 25900);
        assert_eq!(capped["energyOverflow"], 26);
        assert_eq!(capped["energyCreditVerified"], false);
        assert!(credit(&[full(8, 26999)], guard.wire_assets(), 25926)["energyOverflow"].is_null());
        let zero = observed_assets(Some(crate::assets::Snapshot::full(
            4,
            Some(json!({
                "lev":100,"coin":100,"activity":0,"energy":0,"energy_max":27000,
            })),
        )));
        let proof = credit(&[full(8, 100)], zero.wire_assets(), 100);
        assert_eq!(proof["energyGain"], 100);
        assert_eq!(proof["energyCreditVerified"], true);
    }
    #[tokio::test]
    async fn pool_reset_is_not_mislabeled_as_currency_credit() {
        for (fault, expected_credit) in [
            (Fault::None, true),
            (Fault::DelayedReset, true),
            (Fault::NoCredit, false),
            (Fault::UnchangedCredit, false),
            (Fault::InvalidCredit, false),
        ] {
            let (result, calls, _folder, _journal) = fixture(fault, false, true).await;
            assert_eq!(result.kind, Kind::Completed, "{}", result.detail);
            assert_eq!(result.done, 1);
            assert_eq!(calls.iter().filter(|id| **id == 13018).count(), 1);
            let proof = result.evidence.last().unwrap();
            assert_eq!(proof["poolResetConfirmed"], true);
            assert_eq!(proof["credit"]["energyCreditVerified"], expected_credit);
            assert!(!calls.contains(&10300));
        }
    }
    #[tokio::test]
    async fn preview_zero_invalid_or_deferred_never_claim_or_create_receipts() {
        for (fault, dry, kind) in [
            (Fault::None, true, Kind::Queried),
            (Fault::Zero, false, Kind::Ready),
            (Fault::Duplicate, false, Kind::Failed),
            (Fault::Deferred, false, Kind::Deferred),
            (Fault::MissingCapacity, false, Kind::Failed),
            (Fault::CancelBefore, false, Kind::Failed),
        ] {
            let (result, calls, folder, _) = fixture(fault, dry, true).await;
            assert_eq!(result.kind, kind, "{}", result.detail);
            assert_eq!(result.done, 0);
            assert!(!calls.contains(&13018));
            assert!(!folder.path().join("receipts.sqlite3").exists());
        }
        let (result, calls, _, _) = fixture(Fault::Deferred, false, false).await;
        assert_eq!(result.kind, Kind::Completed);
        assert_eq!(calls.iter().filter(|id| **id == 13018).count(), 1);
    }
    #[tokio::test]
    async fn unknowns_and_rejections_keep_durable_fence_and_never_repeat() {
        for fault in [
            Fault::Eof,
            Fault::CancelAfter,
            Fault::NewDay,
            Fault::Reject,
            Fault::NoReset,
            Fault::SlowReset,
            Fault::ExtraReward,
        ] {
            let (result, calls, folder, _) = fixture(fault, false, true).await;
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(result.done, 0);
            assert_eq!(calls.iter().filter(|id| **id == 13018).count(), 1);
            let reopened = Journal::new(&folder.path().join("receipts.sqlite3"));
            let identity = crate::spending::identity("fixture", "gjx", 7, "fixture").unwrap();
            assert!(reopened.ensure_clear(&identity, "hangji").is_err());
        }
    }
    #[tokio::test]
    async fn confirmed_reset_count_survives_failed_receipt_commit_without_unfencing() {
        let (result, calls, folder, _) = fixture(Fault::ConfirmFailure, false, true).await;
        assert_eq!(result.kind, Kind::Failed);
        assert_eq!(result.done, 1);
        assert_eq!(calls.iter().filter(|id| **id == 13018).count(), 1);
        let proof = result.evidence.last().unwrap();
        assert_eq!(proof["poolResetConfirmed"], true);
        assert_eq!(proof["receiptConfirmed"], false);
        assert!(result.basic_write_unresolved());
        let reopened = Journal::new(&folder.path().join("receipts.sqlite3"));
        let identity = crate::spending::identity("fixture", "gjx", 7, "fixture").unwrap();
        assert!(reopened.ensure_clear(&identity, "hangji").is_err());
    }
    #[tokio::test]
    async fn python_synthetic_claim_transcripts_match_typed_tcp_engine() {
        let contract: Value =
            serde_json::from_str(include_str!("../../../../data/idle-contract.json")).unwrap();
        for case in contract["cases"].as_array().unwrap() {
            let fault = match case["name"].as_str().unwrap() {
                "normal" | "preview" | "no-headroom" => Fault::None,
                "no-credit" => Fault::NoCredit,
                "unchanged-credit" => Fault::UnchangedCredit,
                "no-expected-energy" => Fault::NoEnergyReward,
                "empty" => Fault::Zero,
                "deferred" => Fault::Deferred,
                "missing-capacity" => Fault::MissingCapacity,
                "reject" => Fault::Reject,
                "no-reset" => Fault::NoReset,
                "decrease-not-reset" => Fault::SlowReset,
                "new-reward" => Fault::ExtraReward,
                "new-day" => Fault::NewDay,
                "stop-after-send" => Fault::CancelAfter,
                name => panic!("unknown fixture {name}"),
            };
            let (result, calls, _, _) = fixture(
                fault,
                case["dry"] == true,
                case["deferIntelligence"] == true,
            )
            .await;
            assert_eq!(
                result.kind != Kind::Failed,
                case["ok"] == true,
                "{}",
                case["name"]
            );
            assert_eq!(
                result.done,
                usize::from(case["confirmed"] == true),
                "{}",
                case["name"]
            );
            assert_eq!(
                result.kind == Kind::Deferred,
                case["deferred"] == true,
                "{}",
                case["name"]
            );
            let expected = case["transcript"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["command"].as_u64().unwrap() as u16)
                .collect::<Vec<_>>();
            assert_eq!(
                {
                    let mut adapted = calls
                        .into_iter()
                        .filter(|command| *command != 1199)
                        .collect::<Vec<_>>();
                    if let Some(at) = adapted.iter().position(|command| *command == 13018) {
                        assert_eq!(adapted[at - 1], 13017);
                        adapted.remove(at - 1);
                    }
                    adapted
                },
                expected,
                "{}",
                case["name"]
            );
            if result.done > 0 {
                assert_eq!(
                    result.evidence.last().unwrap()["credit"]["energyCreditVerified"],
                    case["energyCreditVerified"],
                    "{}",
                    case["name"]
                );
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Change {
        Stable,
        Grow,
        FullMapGrow,
        OverflowGrowth,
        FreshAssets,
        PreexistingCredit,
        PoolReset,
        PoolBack,
        PoolJump,
        RewardBack,
        DropReward,
        Duplicate,
        YoungAmbiguous,
        InvalidAssets,
        MissingCapacity,
        CapacityBelowEnergy,
        Rid,
        Server,
        Name,
        BadRole,
        TailRole,
        Day,
        ClockBack,
        BadClock,
        FrozenClock,
        MovingClock,
        NativeTail,
        NativeShort,
        Cancel,
        CancelSaveFailure,
        QueuedRole,
        QueuedDay,
        QueuedCancel,
        CancelHandoff,
        CancelHandoffSaveFailure,
        Eof,
        CancelAfter,
        ExactHeadroom,
        LateEnergyUnsafe,
        LateEnergyOverflow,
        LateCapacity,
        LateInvalidAssets,
        LateInvalidUpdate,
        LateEnergySafe,
        LateEnergyNoCredit,
        LateUnrelated,
        QueueEnergyUnsafe,
        QueueCapacity,
        QueueInvalidAssets,
        QueueEnergySafe,
        QueueEnergyNoCredit,
        QueueUnrelated,
    }
    impl Change {
        fn late_assets(self) -> bool {
            matches!(
                self,
                Self::LateEnergyUnsafe
                    | Self::LateEnergyOverflow
                    | Self::LateCapacity
                    | Self::LateInvalidAssets
                    | Self::LateInvalidUpdate
                    | Self::LateEnergySafe
                    | Self::LateEnergyNoCredit
                    | Self::LateUnrelated
            )
        }
        fn queued(self) -> bool {
            matches!(
                self,
                Self::QueuedRole
                    | Self::QueuedDay
                    | Self::QueuedCancel
                    | Self::QueueEnergyUnsafe
                    | Self::QueueCapacity
                    | Self::QueueInvalidAssets
                    | Self::QueueEnergySafe
                    | Self::QueueEnergyNoCredit
                    | Self::QueueUnrelated
            )
        }
    }
    fn guarded_identity() -> String {
        crate::spending::identity("guarded-idle", "gjx", 7, "ns_300").unwrap()
    }
    fn native_pool(change: Change, changed: bool) -> Value {
        let seconds = if change == Change::YoungAmbiguous {
            1
        } else {
            600
        };
        let mut value = pool(seconds, 100);
        if change == Change::FullMapGrow {
            value["list"]
                .as_array_mut()
                .unwrap()
                .push(json!({"bid":5,"num":200}));
        }
        if changed {
            match change {
                Change::Grow
                | Change::FullMapGrow
                | Change::OverflowGrowth
                | Change::FreshAssets => {
                    value["hook_time"] = json!(seconds + 1);
                    value["list"][0]["num"] = json!(120);
                    if change == Change::FullMapGrow {
                        value["list"][1]["num"] = json!(250);
                        value["list"]
                            .as_array_mut()
                            .unwrap()
                            .push(json!({"bid":6,"num":10}));
                    }
                }
                Change::PoolReset => value = pool(0, 0),
                Change::PoolBack => value["hook_time"] = json!(599),
                Change::PoolJump => value["hook_time"] = json!(660),
                Change::RewardBack => value["list"][0]["num"] = json!(99),
                Change::DropReward => value["list"] = json!([]),
                Change::Duplicate => value["list"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"bid":7,"num":100})),
                _ => {}
            }
        }
        value
    }
    fn native_assets(change: Change, changed: bool) -> Value {
        let current = if matches!(change, Change::OverflowGrowth | Change::ExactHeadroom) {
            24900
        } else if matches!(change, Change::LateEnergyUnsafe | Change::QueueEnergyUnsafe) {
            if changed {
                24901
            } else {
                24900
            }
        } else if change == Change::LateEnergyOverflow {
            if changed {
                26950
            } else {
                24900
            }
        } else if changed && change == Change::FreshAssets {
            1500
        } else if changed
            && matches!(
                change,
                Change::PreexistingCredit
                    | Change::LateEnergySafe
                    | Change::LateEnergyNoCredit
                    | Change::QueueEnergySafe
                    | Change::QueueEnergyNoCredit
            )
        {
            1100
        } else {
            1000
        };
        json!({"lev":100,"coin":100,"activity":0,"energy":current,
            "energy_max":if changed && change==Change::MissingCapacity {0}
                else if changed && matches!(change,Change::LateCapacity|Change::QueueCapacity) {3000}
                else if changed && change==Change::CapacityBelowEnergy {500}else{27000}})
    }
    fn late_asset_push(codec: &Codec, change: Change) -> Vec<u8> {
        match change {
            Change::LateEnergyUnsafe | Change::QueueEnergyUnsafe => {
                frame(codec, 10305, &json!({"assets":[{"label":7,"val":24901}]}))
            }
            Change::LateEnergyOverflow => {
                frame(codec, 10305, &json!({"assets":[{"label":7,"val":26950}]}))
            }
            Change::LateCapacity | Change::QueueCapacity => {
                frame(codec, 10302, &native_assets(change, true))
            }
            Change::LateInvalidAssets | Change::QueueInvalidAssets => {
                codec::frame(10302, &[0]).unwrap()
            }
            Change::LateInvalidUpdate => codec::frame(10305, &[0]).unwrap(),
            Change::LateEnergySafe
            | Change::LateEnergyNoCredit
            | Change::QueueEnergySafe
            | Change::QueueEnergyNoCredit => {
                frame(codec, 10305, &json!({"assets":[{"label":7,"val":1100}]}))
            }
            Change::LateUnrelated | Change::QueueUnrelated => {
                frame(codec, 10305, &json!({"assets":[{"label":3,"val":99}]}))
            }
            _ => panic!("not a late idle asset case {change:?}"),
        }
    }
    type Rows = Vec<(String, String, String, String, i64)>;
    fn rows(path: &std::path::Path) -> Rows {
        let db = rusqlite::Connection::open(path).unwrap();
        let mut statement=db.prepare(
            "SELECT state,before_json,COALESCE(after_json,''),cycle,day FROM free_reward_receipts WHERE identity=? ORDER BY id"
        ).unwrap();
        let output = statement
            .query_map([guarded_identity()], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        output
    }
    fn foreign_rows(path: &std::path::Path) -> Vec<Vec<rusqlite::types::Value>> {
        let db = rusqlite::Connection::open(path).unwrap();
        let mut statement = db
            .prepare("SELECT * FROM free_reward_receipts WHERE identity<>? ORDER BY id")
            .unwrap();
        let output = statement
            .query_map([guarded_identity()], |row| {
                (0..11)
                    .map(|index| row.get(index))
                    .collect::<Result<Vec<_>, _>>()
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        output
    }
    struct GuardRun {
        result: ResultSummary,
        facts: super::super::phase_facts::PhaseFacts,
        commands: Vec<u16>,
        rows: Rows,
    }
    async fn guarded_fixture(prepared: bool, change: Change) -> GuardRun {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("guarded.sqlite3");
        let journal = Journal::new(&path);
        let foreign = crate::spending::identity("original", "gjx", 8, "ns_300").unwrap();
        let mut old = journal
            .reserve(
                &foreign,
                FreeAction::Sign,
                "original-cycle",
                NOW.into(),
                &json!({"original":"immutable"}),
            )
            .unwrap();
        old.prepare_send(NOW.into()).unwrap();
        drop(old);
        let original = foreign_rows(&path);
        if matches!(
            change,
            Change::CancelSaveFailure | Change::CancelHandoffSaveFailure
        ) {
            rusqlite::Connection::open(&path).unwrap().execute_batch(
                "CREATE TRIGGER refuse_unsent BEFORE UPDATE OF state ON free_reward_receipts WHEN NEW.state='not_sent' BEGIN SELECT RAISE(ABORT,'test-save-fault'); END;"
            ).unwrap();
        }
        let (start, started) = std::sync::mpsc::channel();
        let (ready, wait_ready) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let (notice, mut noticed) = tokio::sync::oneshot::channel();
        let lock_path = path.clone();
        let lock = std::thread::spawn(move || {
            started
                .recv_timeout(std::time::Duration::from_secs(6))
                .expect("idle durable hook reached");
            let db = rusqlite::Connection::open(lock_path).unwrap();
            db.execute_batch("BEGIN IMMEDIATE").unwrap();
            let owned: i64 = db
                .query_row(
                    "SELECT COUNT(*) FROM free_reward_receipts WHERE identity=?",
                    [guarded_identity()],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(owned, i64::from(prepared));
            if prepared {
                let state: String = db
                    .query_row(
                        "SELECT state FROM free_reward_receipts WHERE identity=?",
                        [guarded_identity()],
                        |row| row.get(0),
                    )
                    .unwrap();
                assert_eq!(state, "reserved");
            }
            ready.send(()).unwrap();
            notice.send(()).unwrap();
            released
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("idle actual SQL wait released");
            db.execute_batch("COMMIT").unwrap();
        });
        let cancel = CancellationToken::new();
        let remote_cancel = cancel.clone();
        let (queue_ready, wait_queue) = std::sync::mpsc::channel();
        let clock_handoff = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let server_clock_handoff = Arc::clone(&clock_handoff);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            let anchor = Instant::now();
            let mut initialized = false;
            let mut changed = false;
            let mut release = Some(release);
            let mut signature = None;
            let mut index = 0;
            let mut commands = vec![];
            let mut sent = false;
            let mut last_clock = NOW;
            let mut last_clock_at = None;
            let mut resampled_clock = false;
            let mut pool_reads = 0;
            let mut late_reached = false;
            let mut queue_reached = false;
            loop {
                let len = tokio::select! {
                    incoming=stream.read_u32()=>match incoming {Ok(len)=>len,Err(_)=>break},
                    held=&mut noticed,if !changed=>{
                        held.expect("idle lock notification");
                        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                        changed=true;
                        let mut push=vec![];
                        match change {
                            Change::Rid|Change::Server|Change::Name=>{
                                let mut data=role_data(&codec);
                                match change {
                                    Change::Rid=>data["rid"]=json!(8),
                                    Change::Server=>data["srv_id"]=json!("ns_301"),
                                    _=>data["name"]=json!("Other"),
                                }
                                push.extend(frame(&codec,10301,&data));
                            }
                            Change::BadRole=>push.extend(codec::frame(10301,&[0]).unwrap()),
                            Change::TailRole=>{
                                let mut body=codec::encode_fields(&codec.schema.recv["10301"],&role_data(&codec),0).unwrap();
                                body.push(9);push.extend(codec::frame(10301,&body).unwrap());
                            }
                            Change::Day=>push.extend(frame(&codec,1199,&json!({"time":NOW+86400}))),
                            Change::ClockBack=>push.extend(frame(&codec,1199,&json!({"time":NOW-20}))),
                            Change::BadClock=>push.extend(codec::frame(1199,&[0]).unwrap()),
                            Change::FreshAssets|Change::PreexistingCredit|Change::MissingCapacity|Change::CapacityBelowEnergy=>
                                push.extend(frame(&codec,10302,&native_assets(change,true))),
                            Change::InvalidAssets=>push.extend(codec::frame(10302,&[0]).unwrap()),
                            Change::Cancel|Change::CancelSaveFailure=>remote_cancel.cancel(),
                            _=>{}
                        }
                        if !push.is_empty() {stream.write_all(&push).await.unwrap();}
                        tokio::time::sleep(if matches!(change,Change::FrozenClock|Change::MovingClock) {
                            std::time::Duration::from_millis(1200)
                        }else{std::time::Duration::from_millis(80)}).await;
                        if matches!(change,Change::FrozenClock|Change::MovingClock) {
                            let first_at:Instant=last_clock_at.expect("initial native idle clock reply");
                            assert!(first_at.elapsed()>=std::time::Duration::from_secs(1));
                            let next=if change==Change::FrozenClock {last_clock}
                                else {NOW+anchor.elapsed().as_secs() as u32};
                            if change==Change::MovingClock {assert!(next>last_clock);}
                            stream.write_all(&frame(&codec,1199,&json!({"time":next}))).await.unwrap();
                            resampled_clock=true;
                        }
                        release.take().unwrap().send(()).unwrap();
                        continue;
                    }
                };
                let mut bytes = vec![0; len as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                let mut at = 0;
                let values = codec::decode_fields(
                    &codec.schema.send[&command.to_string()],
                    &bytes[2..],
                    &mut at,
                    0,
                )
                .unwrap();
                assert_eq!(at, bytes.len() - 2);
                if command == 1197 {
                    index += 1;
                    assert_eq!(values["idx"], index);
                    assert!(signature.replace(values).is_none());
                    continue;
                }
                let signed = signature.take().expect("every idle command is signed");
                assert_eq!(
                    signed,
                    crate::transport::signing_fields(
                        command,
                        index,
                        signed["time"].as_u64().unwrap() as u32
                    )
                );
                commands.push(command);
                if !initialized {
                    stream
                        .write_all(&frame(&codec, 10301, &role_data(&codec)))
                        .await
                        .unwrap();
                    stream
                        .write_all(&frame(&codec, 10302, &native_assets(change, false)))
                        .await
                        .unwrap();
                    initialized = true;
                }
                let value = match command {
                    1199 => {
                        if pool_reads >= 2
                            && !sent
                            && change.late_assets()
                            && !late_reached
                            && server_clock_handoff.load(std::sync::atomic::Ordering::SeqCst)
                        {
                            late_reached = true;
                            queue_ready.send(()).unwrap();
                            stream
                                .write_all(&late_asset_push(&codec, change))
                                .await
                                .unwrap();
                            tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                        }
                        let time = if changed && change == Change::Day {
                            NOW + 86400
                        } else if changed && change == Change::ClockBack {
                            NOW - 20
                        } else if changed && change == Change::FrozenClock {
                            last_clock
                        } else {
                            NOW + anchor.elapsed().as_secs() as u32
                        };
                        last_clock = time;
                        json!({"time":time})
                    }
                    13017 => {
                        pool_reads += 1;
                        if sent {
                            pool(0, 0)
                        } else {
                            native_pool(change, changed)
                        }
                    }
                    10905 => {
                        queue_reached = true;
                        queue_ready.send(()).unwrap();
                        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                        match change {
                            Change::QueuedRole => {
                                let mut value = role_data(&codec);
                                value["rid"] = json!(8);
                                stream
                                    .write_all(&frame(&codec, 10301, &value))
                                    .await
                                    .unwrap();
                            }
                            Change::QueuedDay => stream
                                .write_all(&frame(&codec, 1199, &json!({"time":NOW+86400})))
                                .await
                                .unwrap(),
                            Change::QueuedCancel => remote_cancel.cancel(),
                            Change::QueueEnergyUnsafe
                            | Change::QueueCapacity
                            | Change::QueueInvalidAssets
                            | Change::QueueEnergySafe
                            | Change::QueueEnergyNoCredit
                            | Change::QueueUnrelated => stream
                                .write_all(&late_asset_push(&codec, change))
                                .await
                                .unwrap(),
                            _ => panic!("unexpected idle actor queue"),
                        }
                        json!({"world_lev":70})
                    }
                    13018 => {
                        assert_eq!(values, json!({}));
                        assert!(!sent);
                        sent = true;
                        if change == Change::Eof {
                            break;
                        }
                        if change == Change::CancelAfter {
                            remote_cancel.cancel();
                            break;
                        }
                        if change != Change::PreexistingCredit {
                            let mut assets = native_assets(change, true);
                            let expected = native_pool(change, true)["list"][0]["num"]
                                .as_u64()
                                .unwrap();
                            if !matches!(
                                change,
                                Change::LateEnergyNoCredit | Change::QueueEnergyNoCredit
                            ) {
                                assets["energy"] =
                                    json!(assets["energy"].as_u64().unwrap() + expected);
                            }
                            stream
                                .write_all(&frame(&codec, 10302, &assets))
                                .await
                                .unwrap();
                        }
                        json!({"code":1,"msg":""})
                    }
                    _ => panic!("unexpected guarded idle command {command}"),
                };
                let mut raw =
                    codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
                        .unwrap();
                if changed
                    && command == 13017
                    && matches!(change, Change::NativeTail | Change::NativeShort)
                {
                    if change == Change::NativeTail {
                        raw.push(9);
                    } else {
                        raw.pop();
                    }
                }
                if changed && command == 1199 && change == Change::BadClock {
                    raw.truncate(1);
                }
                if stream
                    .write_all(&codec::frame(command, &raw).unwrap())
                    .await
                    .is_err()
                {
                    break;
                }
                if command == 1199 {
                    last_clock_at = Some(Instant::now());
                }
            }
            assert!(signature.is_none(), "no orphan gameplay signature");
            (commands, late_reached, queue_reached, resampled_clock)
        });
        let session = Arc::new(
            Session::connect(
                address,
                Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
                &cancel,
            )
            .await
            .unwrap(),
        );
        let run_session = Arc::clone(&session);
        let queued_session = Arc::clone(&session);
        let run_cancel = cancel.clone();
        let queued_cancel = cancel.clone();
        let run_journal = journal.clone();
        let result = tokio::task::spawn_blocking(move || {
            DURABLE_BOUNDARY.with(|slot| {
                *slot.borrow_mut() = Some((
                    prepared,
                    Box::new(move || {
                        start.send(()).unwrap();
                        wait_ready.recv().unwrap();
                    }),
                ))
            });
            if change.queued()
                || change.late_assets()
                || matches!(
                    change,
                    Change::CancelHandoff | Change::CancelHandoffSaveFailure
                )
            {
                HANDOFF_BOUNDARY.with(|slot| {
                    *slot.borrow_mut() = Some(Box::new(move || {
                        if matches!(
                            change,
                            Change::CancelHandoff | Change::CancelHandoffSaveFailure
                        ) {
                            queued_cancel.cancel();
                            return;
                        }
                        if change.late_assets() {
                            clock_handoff.store(true, std::sync::atomic::Ordering::SeqCst);
                        }
                        tokio::runtime::Handle::current().spawn(async move {
                            let command = if change.late_assets() { 1199 } else { 10905 };
                            let result = queued_session
                                .request(
                                    &Codec::new(crate::PROTOCOL).unwrap(),
                                    crate::transport::RequestSpec {
                                        command,
                                        expected: command,
                                        effect: crate::transport::Effect::ReadOnly,
                                        timeout: std::time::Duration::from_secs(6),
                                    },
                                    &json!({}),
                                    &queued_cancel,
                                )
                                .await;
                            if change != Change::QueuedCancel {
                                result.unwrap();
                            }
                        });
                        wait_queue.recv().unwrap();
                    }))
                });
            }
            let result = tokio::runtime::Handle::current().block_on(async {
                Engine::new(&run_session, &run_journal, &guarded_identity(), &run_cancel)
                    .unwrap()
                    .idle_observed(false, true, 2000, &role())
                    .await
            });
            DURABLE_BOUNDARY.with(|slot| *slot.borrow_mut() = None);
            HANDOFF_BOUNDARY.with(|slot| *slot.borrow_mut() = None);
            result
        })
        .await
        .unwrap();
        session.close().await;
        lock.join().unwrap();
        let (commands, late_reached, queue_reached, resampled_clock) = server.await.unwrap();
        assert_eq!(
            resampled_clock,
            matches!(change, Change::FrozenClock | Change::MovingClock),
            "{change:?} did not publish its real later native clock"
        );
        if change.late_assets() {
            assert!(late_reached, "final clock asset barrier was not reached");
        }
        if change.queued() {
            assert!(queue_reached, "actual actor asset queue was not reached");
        }
        assert_eq!(foreign_rows(&path), original);
        let own = rows(&path);
        assert_eq!(own.len(), 1);
        let immutable: Value = serde_json::from_str(&own[0].1).unwrap();
        assert_eq!(immutable["pool"], native_pool(change, false));
        assert_eq!(immutable["expectedRewards"]["7"], 100);
        assert_eq!(own[0].4, crate::spending::server_day(NOW.into()).unwrap());
        assert!(own[0].3.ends_with(if change == Change::YoungAmbiguous {
            "-seconds-1"
        } else {
            "-seconds-600"
        }));
        GuardRun {
            result: result.0,
            facts: result.1,
            commands,
            rows: own,
        }
    }
    fn unsent(run: GuardRun, change: Change) {
        assert_eq!(
            run.result.kind,
            Kind::Failed,
            "{change:?}: {}",
            run.result.detail
        );
        assert_eq!(run.result.done, 0);
        assert!(!run.commands.contains(&13018), "{change:?}");
        assert_eq!(run.rows[0].0, "not_sent", "{change:?}");
        assert!(run
            .result
            .evidence
            .iter()
            .any(|row| row["notSent"] == true && row["attempted"] == false));
    }
    #[test]
    fn pool_continuity_uses_elapsed_and_full_nonregressing_rewards_without_generation_ids() {
        let before = Pool::parse(pool(600, 100)).unwrap();
        assert!(accumulating(
            &before,
            &Pool::parse(pool(601, 120)).unwrap(),
            std::time::Duration::ZERO
        )
        .is_ok());
        for fresh in [
            pool(0, 0),
            pool(599, 100),
            pool(603, 100),
            pool(600, 99),
            json!({"hook_time":600,"list":[]}),
        ] {
            assert!(accumulating(
                &before,
                &Pool::parse(fresh).unwrap(),
                std::time::Duration::ZERO
            )
            .is_err());
        }
        assert!(accumulating(&before, &before, std::time::Duration::from_secs(599)).is_err());
        assert!(!has_headroom(u32::MAX, u32::MAX, u32::MAX, 100000));
    }
    #[tokio::test]
    async fn actual_idle_sql_waits_recheck_role_clock_pool_and_complete_capacity_before_wire() {
        for prepared in [false, true] {
            for change in [
                Change::Rid,
                Change::Server,
                Change::Name,
                Change::BadRole,
                Change::TailRole,
                Change::Day,
                Change::ClockBack,
                Change::BadClock,
                Change::FrozenClock,
                Change::PoolReset,
                Change::PoolBack,
                Change::PoolJump,
                Change::RewardBack,
                Change::DropReward,
                Change::Duplicate,
                Change::YoungAmbiguous,
                Change::InvalidAssets,
                Change::MissingCapacity,
                Change::CapacityBelowEnergy,
                Change::NativeTail,
                Change::NativeShort,
                Change::Cancel,
            ] {
                unsent(guarded_fixture(prepared, change).await, change);
            }
        }
    }
    #[tokio::test]
    async fn idle_actual_sql_waits_allow_normal_growth_and_use_protected_pool_assets_and_boundaries(
    ) {
        for prepared in [false, true] {
            for change in [
                Change::Stable,
                Change::Grow,
                Change::FullMapGrow,
                Change::FreshAssets,
                Change::PreexistingCredit,
                Change::MovingClock,
            ] {
                let run = guarded_fixture(prepared, change).await;
                assert_eq!(
                    run.result.kind,
                    Kind::Completed,
                    "{change:?}: {}",
                    run.result.detail
                );
                assert_eq!(run.result.done, 1);
                assert_eq!(run.rows[0].0, "confirmed");
                assert_eq!(
                    run.commands
                        .iter()
                        .filter(|command| **command == 13018)
                        .count(),
                    1
                );
                let proof = run.result.evidence.last().unwrap();
                assert_eq!(proof["protectedPool"], native_pool(change, true));
                assert_eq!(
                    proof["credit"]["energyCreditVerified"],
                    change != Change::PreexistingCredit
                );
                if change == Change::FullMapGrow {
                    assert_eq!(proof["expectedRewards"]["5"], 250);
                    assert_eq!(proof["expectedRewards"]["6"], 10);
                }
            }
        }
    }
    #[tokio::test]
    async fn growth_that_fills_headroom_is_deferred_after_real_wait_and_proven_unsent() {
        for prepared in [false, true] {
            let run = guarded_fixture(prepared, Change::OverflowGrowth).await;
            assert_eq!(run.result.kind, Kind::Deferred, "{}", run.result.detail);
            assert_eq!(run.result.done, 0);
            assert!(!run.commands.contains(&13018));
            assert_eq!(run.rows[0].0, "not_sent");
            assert!(run
                .result
                .evidence
                .iter()
                .any(|row| row["expectedEnergy"] == 120 && row["deferred"] == true));
        }
    }
    #[tokio::test]
    async fn idle_queued_scope_changes_and_cancel_save_failures_do_not_consume_pool() {
        for change in [
            Change::QueuedRole,
            Change::QueuedDay,
            Change::QueuedCancel,
            Change::CancelHandoff,
        ] {
            unsent(guarded_fixture(true, change).await, change);
        }
        let run = guarded_fixture(true, Change::CancelSaveFailure).await;
        assert_eq!(run.result.kind, Kind::Failed);
        assert!(!run.commands.contains(&13018));
        assert_eq!(run.rows[0].0, "attempted");
        assert!(run.result.detail.contains("保存失败"));
    }
    #[tokio::test]
    async fn facts24_idle_unsent_receipt_failure_remains_unresolved_despite_zero_wire_writes() {
        for change in [Change::CancelSaveFailure, Change::CancelHandoffSaveFailure] {
            let run = guarded_fixture(true, change).await;
            assert_eq!(run.rows[0].0, "attempted");
            assert!(!run.commands.contains(&13018));
            assert_eq!(
                run.facts.outcome(),
                super::super::phase_facts::PhaseOutcome::Unresolved
            );
            assert!(!run.facts.can_continue());
        }
    }
    #[tokio::test]
    async fn facts24_idle_proven_unsent_and_confirmed_results_remain_distinct() {
        use super::super::phase_facts::PhaseOutcome;
        for (change, expected, count) in [
            (Change::QueuedRole, PhaseOutcome::FailedWithoutNewWrite, 0),
            (Change::Stable, PhaseOutcome::Complete, 1),
            (Change::OverflowGrowth, PhaseOutcome::Deferred, 0),
            (Change::Eof, PhaseOutcome::Unresolved, 0),
        ] {
            let run = guarded_fixture(true, change).await;
            assert_eq!(run.facts.outcome(), expected, "{change:?}");
            assert_eq!(run.facts.confirmed_count(), count, "{change:?}");
            assert_eq!(
                run.facts.can_continue(),
                matches!(expected, PhaseOutcome::Complete | PhaseOutcome::Deferred)
            );
        }
    }
    #[tokio::test]
    async fn idle_wire_unknowns_remain_attempted_after_real_prepared_wait() {
        for change in [Change::Eof, Change::CancelAfter] {
            let run = guarded_fixture(true, change).await;
            assert_eq!(run.result.kind, Kind::Failed);
            assert_eq!(run.result.done, 0);
            assert_eq!(run.rows[0].0, "attempted");
            assert_eq!(
                run.commands
                    .iter()
                    .filter(|command| **command == 13018)
                    .count(),
                1
            );
        }
    }
    #[tokio::test]
    async fn idle_crash_reserved_and_prepared_rows_still_block_reopen_and_next_day() {
        for prepared in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("crash.sqlite3");
            let journal = Journal::new(&path);
            let mut permit = journal
                .reserve(
                    &guarded_identity(),
                    FreeAction::IdleReward,
                    "pool-at-original-seconds-600",
                    NOW.into(),
                    &json!({"pool":pool(600,100)}),
                )
                .unwrap();
            if prepared {
                permit.prepare_send(NOW.into()).unwrap();
            }
            drop(permit);
            let original = rows(&path);
            let reopened = Journal::new(&path);
            assert!(reopened
                .ensure_clear(&guarded_identity(), "hangji")
                .is_err());
            assert!(reopened
                .reserve(
                    &guarded_identity(),
                    FreeAction::IdleReward,
                    "different-next-day",
                    i64::from(NOW) + 86400,
                    &json!({"pool":pool(900,200)})
                )
                .is_err());
            assert_eq!(rows(&path), original);
        }
    }
    #[tokio::test]
    async fn idle_latest_assets_during_final_clock_and_actual_queue_refuse_before_any_claim_signature(
    ) {
        for change in [
            Change::LateEnergyUnsafe,
            Change::LateEnergyOverflow,
            Change::LateCapacity,
            Change::LateInvalidAssets,
            Change::LateInvalidUpdate,
            Change::QueueEnergyUnsafe,
            Change::QueueCapacity,
            Change::QueueInvalidAssets,
        ] {
            unsent(guarded_fixture(true, change).await, change);
        }
    }
    #[tokio::test]
    async fn idle_handoff_accepts_safe_late_assets_and_own_claim_credit_does_not_reapply_headroom()
    {
        for change in [
            Change::ExactHeadroom,
            Change::LateEnergySafe,
            Change::LateUnrelated,
            Change::QueueEnergySafe,
            Change::QueueUnrelated,
        ] {
            let run = guarded_fixture(true, change).await;
            assert_eq!(
                run.result.kind,
                Kind::Completed,
                "{change:?}: {}",
                run.result.detail
            );
            assert_eq!(run.result.done, 1);
            assert_eq!(run.rows[0].0, "confirmed");
            assert_eq!(
                run.commands
                    .iter()
                    .filter(|command| **command == 13018)
                    .count(),
                1
            );
            assert_eq!(
                run.result.evidence.last().unwrap()["poolResetConfirmed"],
                true
            );
            assert_eq!(
                run.result.evidence.last().unwrap()["credit"]["energyCreditVerified"],
                true
            );
        }
    }
    #[tokio::test]
    async fn idle_credit_uses_actual_wire_energy_after_held_clock_and_occupied_actor_queue() {
        for prepared in [false, true] {
            for change in [
                Change::LateEnergyNoCredit,
                Change::QueueEnergyNoCredit,
                Change::LateEnergySafe,
                Change::QueueEnergySafe,
            ] {
                let run = guarded_fixture(prepared, change).await;
                assert_eq!(
                    run.result.kind,
                    Kind::Completed,
                    "{change:?}: {}",
                    run.result.detail
                );
                assert_eq!(run.result.done, 1);
                assert_eq!(run.rows[0].0, "confirmed");
                assert_eq!(
                    run.commands
                        .iter()
                        .filter(|command| **command == 13018)
                        .count(),
                    1
                );
                let proof = run.result.evidence.last().unwrap();
                let credited = matches!(change, Change::LateEnergySafe | Change::QueueEnergySafe);
                assert_eq!(proof["poolResetConfirmed"], true);
                assert_eq!(proof["receiptConfirmed"], true);
                assert_eq!(proof["protectedAssets"]["energy"], 1000);
                assert_eq!(proof["wireAssets"]["assets"]["energy"], 1100);
                assert_eq!(
                    proof["wireAssets"]["receiveSequence"],
                    proof["assetBoundary"]
                );
                assert!(
                    proof["wireAssets"]["assetSequence"].as_u64().unwrap()
                        <= proof["assetBoundary"].as_u64().unwrap()
                );
                assert_eq!(proof["credit"]["wireEnergy"], 1100);
                assert_eq!(
                    proof["credit"]["energyGain"],
                    if credited { 100 } else { 0 }
                );
                assert_eq!(proof["credit"]["energyCreditVerified"], credited);
                let receipt: Value = serde_json::from_str(&run.rows[0].2).unwrap();
                assert_eq!(receipt["credit"]["energyCreditVerified"], credited);
                assert_eq!(receipt["wireAssets"], proof["wireAssets"]);
                if credited {
                    assert!(run.result.detail.contains("情报到账 +100"));
                } else {
                    assert!(run.result.detail.contains("情报到账未独立确认"));
                }
            }
        }
    }
}

pub(crate) fn validate_idle_terminal_raw(before:&Value,after:&Value)->Result<(),String>{
    let original=Pool::parse(before.get("pool").cloned().ok_or("Original idle pool missing")?)?;
    let protected=Pool::parse(after["preflight"]["pool"].clone())?;let final_pool=Pool::parse(after["after"].clone())?;
    let expected=original.rewards()?;let current=protected.rewards()?;
    let ack:Acknowledgment=serde_json::from_value(after["ack"].clone()).map_err(|_|"Original idle terminal ACK changed")?;
    if before["expectedRewards"]!=json!(expected)||after["preflight"]["expectedRewards"]!=json!(current)||after["before"]!=*before
        ||after["poolResetConfirmed"]!=true||ack.code!=1{return Err("Original idle terminal raw inputs changed".into());}
    let elapsed=after["elapsedSeconds"].as_f64().filter(|value|value.is_finite()&&*value>=0.0&&*value<=86400.0).ok_or("Invalid original idle elapsed time")?;
    if protected.hook_time<original.hook_time||expected.iter().any(|(bid,amount)|current.get(bid).is_none_or(|fresh|fresh<amount))
        ||!reset_confirmed(&protected,&final_pool,std::time::Duration::from_secs_f64(elapsed))?{return Err("Original idle pool reset lacks original whole evidence".into());}Ok(())
}
