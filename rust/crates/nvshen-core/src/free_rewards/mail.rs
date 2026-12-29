use super::{Engine, Kind, ResultSummary};
use crate::login::gateway::Role;
use crate::receipts::FreeAction;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

type Identity = (u32, String);
#[derive(Deserialize, Serialize)]
struct Mail {
    id: u32,
    srv_id: String,
    status: u8,
    has_items: u8,
}
#[derive(Deserialize)]
struct Mailbox {
    mail: Vec<Mail>,
}
#[derive(Deserialize)]
struct Acknowledged {
    id: u32,
    srv_id: String,
}
#[derive(Deserialize)]
struct Claim {
    ids: Vec<Acknowledged>,
}
fn mailbox(value: Value) -> Result<BTreeMap<Identity, Mail>, String> {
    let value: Mailbox = serde_json::from_value(value).map_err(|_| "邮件列表不完整")?;
    let mut rows = BTreeMap::new();
    for row in value.mail {
        if row.id == 0 || row.srv_id.is_empty() || row.status > 2 || row.has_items > 1 {
            return Err("邮件身份或附件状态无效，未领取".into());
        }
        if rows.insert((row.id, row.srv_id.clone()), row).is_some() {
            return Err("邮件身份重复，未领取".into());
        }
    }
    Ok(rows)
}
fn acknowledged(value: Value) -> Result<BTreeSet<Identity>, String> {
    let claim: Claim = serde_json::from_value(value).map_err(|_| "邮件领取应答不完整")?;
    let mut ids = BTreeSet::new();
    for row in claim.ids {
        if row.id == 0 || row.srv_id.is_empty() || !ids.insert((row.id, row.srv_id)) {
            return Err("邮件领取应答身份无效或重复，未重发".into());
        }
    }
    Ok(ids)
}
fn evidence(rows: &BTreeMap<Identity, Mail>) -> Value {
    // Keep only the attachment boundary, never subjects, senders or message bodies.
    json!({"mail":rows.values().collect::<Vec<_>>()})
}
fn pending(rows: &BTreeMap<Identity, Mail>) -> BTreeSet<Identity> {
    rows.iter()
        .filter(|(_, row)| row.status < 2 && row.has_items == 1)
        .map(|(id, _)| id.clone())
        .collect()
}
fn same_boundary(
    original: &BTreeMap<Identity, Mail>,
    selected: &BTreeSet<Identity>,
    fresh: &BTreeMap<Identity, Mail>,
) -> bool {
    pending(fresh) == *selected
        && selected.iter().all(|id| {
            original
                .get(id)
                .zip(fresh.get(id))
                .is_some_and(|(old, new)| {
                    old.has_items == 1
                        && new.has_items == 1
                        && old.status <= new.status
                        && new.status < 2
                })
        })
}
impl Engine<'_> {
    pub async fn mail(&self, dry_run: bool, role: &Role) -> ResultSummary {
        let mut result = ResultSummary::new("mail");
        let work = async {
            if !dry_run {
                self.receipt_journal().ensure_clear_with_approval(self.identity, "mail", self.full_approval)?;
            }
            let (scope, constraints) = self.basic_scope(role).await?;
            let rows = mailbox(self.basic_read(&scope, &constraints, 10800).await?)?;
            let checked = self.basic_guard(&scope, &constraints).await?;
            let before = evidence(&rows);
            let pending = pending(&rows);
            result
                .evidence
                .push(json!({"command":10800,"reply":before,"pending":pending.len()}));
            if pending.is_empty() {
                result.detail = format!("检查 {} 封，无待领附件", rows.len());
                return Ok::<(), String>(());
            }
            if dry_run {
                result.kind = Kind::Queried;
                result.detail = format!("有 {} 封待领附件；仅查询", pending.len());
                return Ok(());
            }
            let now = checked.server_time();
            let cycle = format!(
                "mail-{:x}",
                Sha256::digest(serde_json::to_vec(&pending).map_err(|_| "邮件身份不可用")?)
            );
            #[cfg(test)]
            tests::durable_boundary(false);
            let mut permit =
                self.receipt_journal()
                    .reserve(self.identity, FreeAction::MailAll, &cycle, now, &before)?;
            #[cfg(test)]
            tests::durable_boundary(true);
            permit.prepare_send(now)?;
            let preflight = async {
                let fresh = mailbox(self.basic_read(&scope, &constraints, 10800).await?)?;
                if !same_boundary(&rows, &pending, &fresh) {
                    return Err("邮件原定待领附件或阅读状态已变化，未发送一键领取".into());
                }
                let guard = self.basic_send_guard(&scope, &constraints).await?;
                Ok::<_, String>((evidence(&fresh), guard))
            }
            .await;
            let (protected, guard) = match preflight {
                Ok(checked) => checked,
                Err(cause) => {
                    return Err(Self::basic_unsent(&mut permit, &mut result, 10802, cause))
                }
            };
            result
                .evidence
                .push(json!({"command":10802,"attempted":true,"confirmed":false,
                "pending":pending.len()}));
            let index = result.evidence.len() - 1;
            #[cfg(test)]
            tests::handoff_boundary();
            let packet = match permit
                .send_prepared_guarded(self.session, &guard, self.cancel)
                .await
            {
                Ok(packet) => packet,
                Err(cause) => {
                    result.evidence[index]["notSent"] = json!(cause.not_sent);
                    result.evidence[index]["attempted"] = json!(!cause.not_sent);
                    return Err(cause.detail);
                }
            };
            let reply = Self::ack(packet)?;
            let ack = acknowledged(reply)?;
            let after_rows = mailbox(self.basic_read(&scope, &constraints, 10800).await?)?;
            let observed = self.basic_guard(&scope, &constraints).await?;
            let confirmed = pending
                .intersection(&ack)
                .filter(|id| {
                    after_rows
                        .get(*id)
                        .is_some_and(|row| row.status == 2 && row.has_items == 0)
                })
                .count();
            let after = evidence(&after_rows);
            result.done = confirmed;
            *result.evidence.last_mut().unwrap() = json!({
                "command":10802,"attempted":true,"confirmed":false,
                "pending":pending.len(),"acknowledged":ack.len(),"confirmedMails":confirmed,
                "after":after});
            if confirmed != pending.len() {
                return Err(format!(
                    "待领 {} 封，独立确认 {} 封；其余结果未确认，未重发",
                    pending.len(),
                    confirmed
                ));
            }
            permit.confirm(&json!({"before":before,"preflight":protected,
                "acknowledged":ack,"after":after,"wireScope":observed.evidence()}))?;
            result.evidence[index]["confirmed"] = json!(true);
            result.kind = Kind::Completed;
            result.detail = format!("邮件附件独立确认领取 {confirmed} 封");
            Ok(())
        }
        .await;
        self.daily_end("mail",work.is_ok());
        match work {
            Ok(()) => result,
            Err(cause) => result.failed(cause),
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
        transport::{Effect, RequestSpec},
    };
    use std::{sync::Arc, time::Duration};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    use tokio_util::sync::CancellationToken;

    const NOW: u32 = 1793621877;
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
    fn role() -> Role {
        Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 1,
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
        value["lev"] = json!(70);
        value
    }
    fn frame(codec: &Codec, command: u16, value: &Value) -> Vec<u8> {
        codec::frame(
            command,
            &codec::encode_fields(&codec.schema.recv[&command.to_string()], value, 0).unwrap(),
        )
        .unwrap()
    }
    fn request(
        codec: &Codec,
        bytes: &[u8],
        signature: &mut Option<Value>,
        signature_index: &mut u32,
    ) -> Option<(u16, Value)> {
        let command = u16::from_be_bytes([bytes[0], bytes[1]]);
        let mut position = 0;
        let values = codec::decode_fields(
            &codec.schema.send[&command.to_string()],
            &bytes[2..],
            &mut position,
            0,
        )
        .unwrap();
        assert_eq!(position, bytes.len() - 2);
        if command == 1197 {
            *signature_index += 1;
            assert_eq!(values["idx"], *signature_index);
            assert!(signature.replace(values).is_none());
            return None;
        }
        let signature = signature.take().expect("signed native request");
        assert_eq!(
            signature,
            crate::transport::signing_fields(
                command,
                *signature_index,
                signature["time"].as_u64().unwrap() as u32
            )
        );
        Some((command, values))
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Fault {
        None,
        Partial,
        NoProgress,
        WrongServer,
        DuplicateAck,
        MissingMail,
        Empty,
        Eof,
        EmptyAck,
        AckTail,
        AckPrefix,
        PostRole,
        PostDay,
        CancelBefore,
        CancelAfter,
        ConfirmFailure,
        ArrivalAfter,
    }
    fn mail(id: u32, status: u8, has_items: u8) -> Value {
        json!({"id":id,"srv_id":"ns_300","status":status,"has_items":has_items,
            "subject":"private-subject","from_name":"private-sender"})
    }
    fn identity() -> String {
        crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
    }
    type StoredRows = Vec<Vec<rusqlite::types::Value>>;
    fn foreign_rows(path: &std::path::Path) -> StoredRows {
        let db = rusqlite::Connection::open(path).unwrap();
        let mut statement = db
            .prepare("SELECT * FROM free_reward_receipts WHERE identity<>? ORDER BY id")
            .unwrap();
        statement
            .query_map([identity()], |row| {
                (0..11)
                    .map(|index| row.get(index))
                    .collect::<Result<Vec<_>, _>>()
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }
    fn receipt_states(path: &std::path::Path, identity: &str) -> Vec<String> {
        let db = rusqlite::Connection::open(path).unwrap();
        let mut statement = db
            .prepare("SELECT state FROM free_reward_receipts WHERE identity=? ORDER BY id")
            .unwrap();
        statement
            .query_map([identity], |row| row.get(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Change {
        Stable,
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
        NewAttachment,
        RemovedTarget,
        TargetServer,
        AttachmentLost,
        ReadRegression,
        NativeTail,
        NativeTruncated,
        ReadForward,
        NewUnrelated,
        RemovedUnrelated,
        Reordered,
        ForeignServer,
        Cancel,
        CancelPreflight,
        CancelSaveFail,
        CancelHandoff,
        QueuedRole,
        QueuedDay,
        QueuedCancel,
    }
    fn guard_rows(change: Change, changed: bool, sent: bool) -> Vec<Value> {
        let mut rows = vec![mail(1, 0, 1), mail(2, 1, 1), mail(9, 0, 0)];
        if change == Change::ForeignServer {
            let mut row = mail(1, 1, 1);
            row["srv_id"] = json!("ns_301");
            rows.push(row);
        }
        if changed {
            match change {
                Change::NewAttachment => rows.push(mail(3, 0, 1)),
                Change::RemovedTarget => {
                    rows.remove(0);
                }
                Change::TargetServer => rows[0]["srv_id"] = json!("ns_301"),
                Change::AttachmentLost => rows[0]["has_items"] = json!(0),
                Change::ReadRegression => rows[1]["status"] = json!(0),
                Change::ReadForward => {
                    rows[0]["status"] = json!(1);
                    rows[0]["read_time"] = json!(NOW);
                    rows[0]["time_out"] = json!(1);
                }
                Change::NewUnrelated => {
                    rows.push(mail(3, 0, 0));
                    rows.push(mail(4, 2, 0));
                }
                Change::RemovedUnrelated => {
                    rows.remove(2);
                }
                Change::Reordered => rows.reverse(),
                _ => {}
            }
        }
        if sent {
            for row in &mut rows {
                if row["has_items"] == 1 {
                    row["status"] = json!(2);
                    row["has_items"] = json!(0);
                }
            }
        }
        rows
    }
    struct GuardRun {
        result: ResultSummary,
        commands: Vec<u16>,
        folder: tempfile::TempDir,
        before: Value,
        cycle: String,
        prepared: bool,
    }
    async fn guarded_fixture(prepared: bool, change: Change) -> GuardRun {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let journal = Journal::new(&path);
        let original_identity = crate::spending::identity("original", "gjx", 9, "ns_300").unwrap();
        let mut original = journal
            .reserve(
                &original_identity,
                FreeAction::DailyGift,
                "original-cycle",
                NOW.into(),
                &json!({"original":"opaque original proof"}),
            )
            .unwrap();
        original.prepare_send(NOW.into()).unwrap();
        drop(original);
        let saved_original = foreign_rows(&path);
        if change == Change::CancelSaveFail {
            rusqlite::Connection::open(&path).unwrap().execute_batch(
                "CREATE TRIGGER reject_mail_not_sent BEFORE UPDATE OF state ON free_reward_receipts WHEN NEW.state='not_sent' BEGIN SELECT RAISE(ABORT,'synthetic mail cancellation save fault'); END;",
            ).unwrap();
        }
        let before = evidence(&mailbox(json!({"mail":guard_rows(change, false, false)})).unwrap());
        let selected = pending(&mailbox(before.clone()).unwrap());
        let cycle = format!(
            "mail-{:x}",
            Sha256::digest(serde_json::to_vec(&selected).unwrap())
        );
        let (start_lock, started_lock) = std::sync::mpsc::channel();
        let (lock_ready, wait_ready) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let (notify, mut notified) = tokio::sync::oneshot::channel();
        let lock_path = path.clone();
        let lock_thread = std::thread::spawn(move || {
            started_lock.recv().unwrap();
            let db = rusqlite::Connection::open(&lock_path).unwrap();
            db.execute_batch("BEGIN IMMEDIATE").unwrap();
            let stage = receipt_states(&lock_path, &identity());
            lock_ready.send(()).unwrap();
            let held_at = std::time::Instant::now();
            notify.send(()).unwrap();
            released.recv().unwrap();
            assert!(held_at.elapsed() >= Duration::from_millis(150));
            db.execute_batch("COMMIT").unwrap();
            stage
        });
        let cancel = CancellationToken::new();
        let remote_cancel = cancel.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (busy_notice, busy_seen) = std::sync::mpsc::channel();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            let anchor = std::time::Instant::now();
            let mut changed = false;
            let mut signature = None;
            let mut signature_index = 0;
            let mut commands = vec![];
            let mut sent = false;
            let mut release = Some(release);
            let mut busy_notice = Some(busy_notice);
            let mut last_clock: Option<(u32, std::time::Instant)> = None;
            let mut durable_clock_observed = false;
            loop {
                let size = tokio::select! {
                    incoming=stream.read_u32()=>match incoming {
                        Ok(size)=>size,
                        Err(_)=>break,
                    },
                    held=&mut notified,if !changed=>{
                        held.unwrap();
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        changed=true;
                        let mut pushes=vec![];
                        match change {
                            Change::Rid|Change::Server|Change::Name=>{
                                let mut data=role_data(&codec);
                                match change {
                                    Change::Rid=>data["rid"]=json!(8),
                                    Change::Server=>data["srv_id"]=json!("ns_301"),
                                    _=>data["name"]=json!("OtherFixture"),
                                }
                                pushes.extend(frame(&codec,10301,&data));
                            }
                            Change::BadRole=>pushes.extend(codec::frame(10301,&[0]).unwrap()),
                            Change::TailRole=>{
                                let mut body=codec::encode_fields(&codec.schema.recv["10301"],&role_data(&codec),0).unwrap();
                                body.push(99);
                                pushes.extend(codec::frame(10301,&body).unwrap());
                            }
                            Change::Day=>pushes.extend(frame(&codec,1199,&json!({"time":NOW+86400}))),
                            Change::ClockBack=>pushes.extend(frame(&codec,1199,&json!({"time":NOW-20}))),
                            Change::BadClock=>pushes.extend(codec::frame(1199,&[0]).unwrap()),
                            Change::Cancel|Change::CancelSaveFail=>remote_cancel.cancel(),
                            _=>{}
                        }
                        if !pushes.is_empty() {
                            pushes.extend(frame(&codec,12741,&json!({"msg":"mail wait drift"})));
                            stream.write_all(&pushes).await.unwrap();
                        }
                        tokio::time::sleep(
                            if [Change::FrozenClock,Change::MovingClock].contains(&change) {
                                Duration::from_millis(1100)
                            } else {
                                Duration::from_millis(80)
                            }
                        ).await;
                        if [Change::FrozenClock,Change::MovingClock].contains(&change) {
                            let (previous,observed_at)=last_clock.expect("native mail clock before SQL wait");
                            assert!(observed_at.elapsed()>=Duration::from_secs(1));
                            let time=if change==Change::FrozenClock {
                                previous
                            }else{
                                NOW+anchor.elapsed().as_secs() as u32
                            };
                            if change==Change::MovingClock {assert!(time>previous);}
                            else {assert_eq!(time,previous);}
                            stream.write_all(&frame(&codec,1199,&json!({"time":time}))).await.unwrap();
                            last_clock=Some((time,std::time::Instant::now()));
                            durable_clock_observed=true;
                        }
                        release.take().unwrap().send(()).unwrap();
                        continue;
                    }
                };
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let Some((command, values)) =
                    request(&codec, &bytes, &mut signature, &mut signature_index)
                else {
                    continue;
                };
                assert_eq!(values, json!({}));
                commands.push(command);
                if command == 1199 && commands.len() == 1 {
                    stream
                        .write_all(&frame(&codec, 10301, &role_data(&codec)))
                        .await
                        .unwrap();
                }
                let value = match command {
                    1199 => {
                        let time = if changed && change == Change::Day {
                            NOW + 86400
                        } else if changed && change == Change::ClockBack {
                            NOW - 20
                        } else if changed && change == Change::FrozenClock {
                            last_clock.expect("native mail frozen sample").0
                        } else {
                            NOW + anchor.elapsed().as_secs() as u32
                        };
                        json!({"time":time})
                    }
                    10800 => {
                        if changed && change == Change::CancelPreflight {
                            remote_cancel.cancel();
                        }
                        json!({"mail":guard_rows(change, changed, sent)})
                    }
                    10802 => {
                        assert!(!sent, "mail one-key request must not be replayed");
                        let rows =
                            mailbox(json!({"mail":guard_rows(change, changed, false)})).unwrap();
                        let ids = pending(&rows)
                            .into_iter()
                            .map(|(id, srv_id)| json!({"id":id,"srv_id":srv_id,"read_time":NOW}))
                            .collect::<Vec<_>>();
                        sent = true;
                        json!({"ids":ids,"msg":""})
                    }
                    10926 => {
                        busy_notice.take().unwrap().send(()).unwrap();
                        tokio::time::sleep(Duration::from_millis(180)).await;
                        match change {
                            Change::QueuedRole => {
                                let mut data = role_data(&codec);
                                data["rid"] = json!(8);
                                stream
                                    .write_all(&frame(&codec, 10301, &data))
                                    .await
                                    .unwrap();
                            }
                            Change::QueuedDay => {
                                stream
                                    .write_all(&frame(&codec, 1199, &json!({"time":NOW+86400})))
                                    .await
                                    .unwrap();
                            }
                            Change::QueuedCancel => remote_cancel.cancel(),
                            _ => panic!("unexpected queue control"),
                        }
                        json!({"time":0,"list":[]})
                    }
                    _ => panic!("unexpected mail guarded command {command}"),
                };
                let mut body =
                    codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
                        .unwrap();
                if changed && command == 10800 {
                    if change == Change::NativeTail {
                        body.push(99);
                    } else if change == Change::NativeTruncated {
                        body.truncate(body.len() - 1);
                    }
                }
                if changed && change == Change::BadClock && command == 1199 {
                    body.truncate(1);
                }
                if stream
                    .write_all(&codec::frame(command, &body).unwrap())
                    .await
                    .is_err()
                {
                    break;
                }
                if command == 1199 {
                    last_clock = Some((
                        value["time"].as_u64().unwrap() as u32,
                        std::time::Instant::now(),
                    ));
                }
            }
            assert_eq!(
                durable_clock_observed,
                [Change::FrozenClock, Change::MovingClock].contains(&change),
                "mail native sample at the held SQL boundary"
            );
            commands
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
        let run_journal = journal.clone();
        let run_cancel = cancel.clone();
        let busy_task = Arc::new(std::sync::Mutex::new(None));
        let run_busy_task = Arc::clone(&busy_task);
        let result = tokio::task::spawn_blocking(move || {
            DURABLE_BOUNDARY.with(|slot| {
                *slot.borrow_mut() = Some((
                    prepared,
                    Box::new(move || {
                        start_lock.send(()).unwrap();
                        wait_ready.recv().unwrap();
                    }),
                ));
            });
            if change == Change::CancelHandoff {
                let cancelled = run_cancel.clone();
                HANDOFF_BOUNDARY.with(|slot| {
                    *slot.borrow_mut() = Some(Box::new(move || cancelled.cancel()));
                });
            } else if [Change::QueuedRole, Change::QueuedDay, Change::QueuedCancel]
                .contains(&change)
            {
                let busy_session = Arc::clone(&run_session);
                let busy_cancel = run_cancel.clone();
                HANDOFF_BOUNDARY.with(|slot| {
                    *slot.borrow_mut() = Some(Box::new(move || {
                        let task = tokio::runtime::Handle::current().spawn(async move {
                            let codec = Codec::new(crate::PROTOCOL).unwrap();
                            busy_session
                                .request(
                                    &codec,
                                    RequestSpec {
                                        command: 10926,
                                        expected: 10926,
                                        effect: Effect::ReadOnly,
                                        timeout: Duration::from_secs(3),
                                    },
                                    &json!({}),
                                    &busy_cancel,
                                )
                                .await
                        });
                        *run_busy_task.lock().unwrap() = Some(task);
                        busy_seen.recv_timeout(Duration::from_secs(3)).unwrap();
                    }));
                });
            }
            let result = tokio::runtime::Handle::current().block_on(async {
                let identity = identity();
                let engine =
                    Engine::new(&run_session, &run_journal, &identity, &run_cancel).unwrap();
                engine.mail(false, &role()).await
            });
            DURABLE_BOUNDARY.with(|slot| *slot.borrow_mut() = None);
            HANDOFF_BOUNDARY.with(|slot| *slot.borrow_mut() = None);
            result
        })
        .await
        .unwrap();
        let task = busy_task.lock().unwrap().take();
        if let Some(task) = task {
            let _ = task.await.unwrap();
        }
        session.close().await;
        let stage = lock_thread.join().unwrap();
        assert_eq!(stage, if prepared { vec!["reserved"] } else { vec![] });
        let commands = server.await.unwrap();
        assert_eq!(
            foreign_rows(&path),
            saved_original,
            "original foreign proof bytes changed"
        );
        GuardRun {
            result,
            commands,
            folder,
            before,
            cycle,
            prepared,
        }
    }
    fn assert_preserved_boundary(run: &GuardRun) {
        let path = run.folder.path().join("receipts.sqlite3");
        let db = rusqlite::Connection::open(&path).unwrap();
        let (before, cycle, day): (String, String, i64) = db
            .query_row(
                "SELECT before_json,cycle,day FROM free_reward_receipts WHERE identity=?",
                [identity()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(before, serde_json::to_string(&run.before).unwrap());
        assert_eq!(cycle, run.cycle);
        assert_eq!(day, crate::spending::server_day(NOW.into()).unwrap());
        assert!(!before.contains("private-"));
        assert!(run
            .commands
            .iter()
            .all(|command| [1199, 10800, 10802, 10926].contains(command)));
        assert!(
            run.commands
                .iter()
                .filter(|command| **command == 10802)
                .count()
                <= 1
        );
        assert!(!serde_json::to_string(&run.result)
            .unwrap()
            .contains("private-"));
    }
    fn assert_unsent(run: &GuardRun, change: Change) {
        assert_eq!(
            run.result.kind,
            Kind::Failed,
            "{change:?}: {}",
            run.result.detail
        );
        assert_eq!(run.result.done, 0, "{change:?}");
        assert!(!run.commands.contains(&10802), "{change:?}");
        assert_eq!(
            receipt_states(&run.folder.path().join("receipts.sqlite3"), &identity()),
            if change == Change::CancelSaveFail {
                vec!["attempted"]
            } else {
                vec!["not_sent"]
            },
            "{change:?}: prepared={}",
            run.prepared,
        );
        assert!(run
            .result
            .evidence
            .iter()
            .any(|row| row["notSent"] == true && row["attempted"] == false));
        assert_preserved_boundary(run);
    }
    async fn fixture(fault: Fault, dry: bool) -> (ResultSummary, Vec<u16>, tempfile::TempDir) {
        let cancel = CancellationToken::new();
        let remote_cancel = cancel.clone();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let peer_path = path.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            let anchor = std::time::Instant::now();
            let mut signature = None;
            let mut signature_index = 0;
            let mut commands = vec![];
            let mut sent = false;
            let mut post_day_observed = false;
            while let Ok(size) = stream.read_u32().await {
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let Some((command, values)) =
                    request(&codec, &bytes, &mut signature, &mut signature_index)
                else {
                    continue;
                };
                assert_eq!(values, json!({}));
                commands.push(command);
                if command == 1199 && commands.len() == 1 {
                    stream
                        .write_all(&frame(&codec, 10301, &role_data(&codec)))
                        .await
                        .unwrap();
                }
                let value = match command {
                    1199 => json!({"time":NOW+anchor.elapsed().as_secs() as u32+
                        if sent && fault==Fault::PostDay {86400}else{0}}),
                    10800 => {
                        if fault == Fault::Empty || sent && fault == Fault::MissingMail {
                            json!({"mail":[]})
                        } else {
                            let first = sent && fault != Fault::NoProgress;
                            let second = first && fault != Fault::Partial;
                            let mut rows = vec![
                                mail(1, if first { 2 } else { 0 }, u8::from(!first)),
                                mail(2, if second { 2 } else { 1 }, u8::from(!second)),
                            ];
                            if sent && fault == Fault::ArrivalAfter {
                                rows.push(mail(3, 0, 1));
                            }
                            json!({"mail":rows})
                        }
                    }
                    10802 => {
                        assert_eq!(bytes.len(), 2);
                        assert!(!sent);
                        sent = true;
                        if fault == Fault::ConfirmFailure {
                            rusqlite::Connection::open(&peer_path).unwrap().execute_batch(
                                "CREATE TRIGGER reject_mail_confirm BEFORE UPDATE OF state ON free_reward_receipts \
                                 WHEN NEW.state='confirmed' BEGIN SELECT RAISE(ABORT,'synthetic mail commit fault'); END;",
                            ).unwrap();
                        }
                        if fault == Fault::Eof {
                            break;
                        }
                        let id = json!({"id":1,"srv_id":if fault==Fault::WrongServer {"ns_other"}else{"ns_300"},"read_time":123});
                        let ids = if fault == Fault::EmptyAck {
                            vec![]
                        } else if fault == Fault::DuplicateAck {
                            vec![id.clone(), id]
                        } else {
                            vec![id, json!({"id":2,"srv_id":"ns_300","read_time":123})]
                        };
                        json!({"ids":ids,"msg":""})
                    }
                    _ => panic!("unexpected command {command}"),
                };
                let mut body =
                    codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
                        .unwrap();
                if sent && fault == Fault::PostRole && command == 10802 {
                    let mut data = role_data(&codec);
                    data["rid"] = json!(8);
                    stream
                        .write_all(&frame(&codec, 10301, &data))
                        .await
                        .unwrap();
                }
                if fault == Fault::PostDay && command == 10802 {
                    stream
                        .write_all(&frame(
                            &codec,
                            1199,
                            &json!({"time":NOW+86400+anchor.elapsed().as_secs() as u32}),
                        ))
                        .await
                        .unwrap();
                    post_day_observed = true;
                }
                if command == 10802 && fault == Fault::AckTail {
                    body.push(99);
                }
                let outgoing = codec::frame(command, &body).unwrap();
                if command == 10802 && fault == Fault::AckPrefix {
                    stream
                        .write_all(&outgoing[..outgoing.len() - 1])
                        .await
                        .unwrap();
                    break;
                }
                stream.write_all(&outgoing).await.unwrap();
                if command == 10802 && fault == Fault::CancelAfter {
                    remote_cancel.cancel();
                }
            }
            assert_eq!(post_day_observed, fault == Fault::PostDay && !dry);
            commands
        });
        let session = Session::connect(
            address,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        let journal = Journal::new(&path);
        let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
        let engine = Engine::new(&session, &journal, &identity, &cancel).unwrap();
        if fault == Fault::CancelBefore {
            cancel.cancel();
        }
        let result = engine.mail(dry, &role()).await;
        session.close().await;
        let commands = tokio::time::timeout(Duration::from_secs(2), server)
            .await
            .unwrap()
            .unwrap();
        (result, commands, folder)
    }
    #[tokio::test]
    async fn mail_requires_ids_and_fresh_attachment_states_and_preserves_partial_counts() {
        for fault in [
            Fault::None,
            Fault::Partial,
            Fault::NoProgress,
            Fault::WrongServer,
            Fault::DuplicateAck,
            Fault::MissingMail,
            Fault::Eof,
        ] {
            let (result, commands, folder) = fixture(fault, false).await;
            assert_eq!(
                result.kind,
                if fault == Fault::None {
                    Kind::Completed
                } else {
                    Kind::Failed
                }
            );
            let expected = match fault {
                Fault::None => 2,
                Fault::Partial | Fault::WrongServer => 1,
                _ => 0,
            };
            assert_eq!(result.done, expected);
            assert_eq!(commands.iter().filter(|cmd| **cmd == 10802).count(), 1);
            let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
            let journal = Journal::new(&folder.path().join("receipts.sqlite3"));
            assert_eq!(
                journal.ensure_clear(&identity, "mail").is_ok(),
                fault == Fault::None
            );
            let report = serde_json::to_string(&result).unwrap();
            assert!(!report.contains("private-"));
        }
    }
    #[tokio::test]
    async fn preview_and_empty_mailbox_have_no_claims_or_persistent_receipts() {
        for (fault, dry) in [(Fault::None, true), (Fault::Empty, false)] {
            let (result, commands, folder) = fixture(fault, dry).await;
            assert_eq!(result.done, 0);
            assert_ne!(result.kind, Kind::Failed);
            assert!(!commands.contains(&10802));
            assert!(!folder.path().join("receipts.sqlite3").exists());
        }
    }
    #[tokio::test]
    async fn possible_mail_writes_never_become_unsent_or_rejected_without_exact_proof() {
        for fault in [
            Fault::EmptyAck,
            Fault::AckTail,
            Fault::AckPrefix,
            Fault::PostRole,
            Fault::PostDay,
            Fault::CancelAfter,
        ] {
            let (result, commands, folder) = fixture(fault, false).await;
            assert_eq!(result.kind, Kind::Failed, "{}", result.detail);
            assert_eq!(result.done, 0);
            assert_eq!(commands.iter().filter(|cmd| **cmd == 10802).count(), 1);
            assert!(!result.evidence.iter().any(|row| row["notSent"] == true));
            let states = receipt_states(&folder.path().join("receipts.sqlite3"), &identity());
            assert_eq!(states, ["attempted"]);
        }
        let (result, commands, folder) = fixture(Fault::CancelBefore, false).await;
        assert_eq!(result.kind, Kind::Failed);
        assert!(commands.is_empty());
        assert!(!folder.path().join("receipts.sqlite3").exists());
    }
    #[tokio::test]
    async fn known_mail_attachments_keep_counts_when_receipt_is_not_committed() {
        let (result, commands, folder) = fixture(Fault::ConfirmFailure, false).await;
        assert_eq!(result.kind, Kind::Failed, "{}", result.detail);
        assert_eq!(result.done, 2, "{}", result.detail);
        assert!(result.basic_write_unresolved());
        assert_eq!(commands.iter().filter(|cmd| **cmd == 10802).count(), 1);
        assert_eq!(receipt_states(&folder.path().join("receipts.sqlite3"), &identity()), ["attempted"]);
    }
    #[tokio::test]
    async fn arrival_after_handoff_does_not_expand_original_confirmed_count() {
        let (result, commands, folder) = fixture(Fault::ArrivalAfter, false).await;
        assert_eq!(result.kind, Kind::Completed, "{}", result.detail);
        assert_eq!(result.done, 2);
        assert_eq!(commands.iter().filter(|cmd| **cmd == 10802).count(), 1);
        let db = rusqlite::Connection::open(folder.path().join("receipts.sqlite3")).unwrap();
        let proof: String = db
            .query_row("SELECT after_json FROM free_reward_receipts", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(!proof.contains("private-"));
        let proof: Value = serde_json::from_str(&proof).unwrap();
        assert_eq!(proof["before"]["mail"].as_array().unwrap().len(), 2);
        assert_eq!(proof["after"]["mail"].as_array().unwrap().len(), 3);
        assert_eq!(proof["acknowledged"].as_array().unwrap().len(), 2);
    }
    #[tokio::test]
    async fn sqlite_mail_reserve_and_attempted_waits_revalidate_original_native_boundary() {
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
                Change::NewAttachment,
                Change::RemovedTarget,
                Change::TargetServer,
                Change::AttachmentLost,
                Change::ReadRegression,
                Change::NativeTail,
                Change::NativeTruncated,
            ] {
                let run = guarded_fixture(prepared, change).await;
                assert_unsent(&run, change);
            }
        }
    }
    #[tokio::test]
    async fn sqlite_mail_stable_and_natural_waits_confirm_only_the_original_attachments() {
        for prepared in [false, true] {
            for change in [
                Change::Stable,
                Change::MovingClock,
                Change::ReadForward,
                Change::NewUnrelated,
                Change::RemovedUnrelated,
                Change::Reordered,
                Change::ForeignServer,
            ] {
                let run = guarded_fixture(prepared, change).await;
                assert_eq!(
                    run.result.kind,
                    Kind::Completed,
                    "{change:?}: {}",
                    run.result.detail
                );
                assert_eq!(
                    run.result.done,
                    if change == Change::ForeignServer {
                        3
                    } else {
                        2
                    }
                );
                assert_eq!(
                    run.commands
                        .iter()
                        .filter(|command| **command == 10802)
                        .count(),
                    1
                );
                assert_eq!(
                    receipt_states(&run.folder.path().join("receipts.sqlite3"), &identity()),
                    ["confirmed"],
                );
                assert_preserved_boundary(&run);
                let db =
                    rusqlite::Connection::open(run.folder.path().join("receipts.sqlite3")).unwrap();
                let proof: String = db
                    .query_row(
                        "SELECT after_json FROM free_reward_receipts WHERE identity=?",
                        [identity()],
                        |row| row.get(0),
                    )
                    .unwrap();
                assert!(!proof.contains("private-"));
                let proof: Value = serde_json::from_str(&proof).unwrap();
                assert_eq!(proof["wireScope"]["rid"], 7);
                let original = mailbox(proof["before"].clone()).unwrap();
                let protected = mailbox(proof["preflight"].clone()).unwrap();
                assert!(same_boundary(&original, &pending(&original), &protected));
            }
        }
    }
    #[tokio::test]
    async fn mail_cancellation_at_durable_preflight_and_handoff_boundaries_preserves_capabilities()
    {
        for prepared in [false, true] {
            for change in [
                Change::Cancel,
                Change::CancelPreflight,
                Change::CancelSaveFail,
                Change::CancelHandoff,
            ] {
                let run = guarded_fixture(prepared, change).await;
                assert_unsent(&run, change);
                let journal = Journal::new(&run.folder.path().join("receipts.sqlite3"));
                assert_eq!(
                    journal.ensure_clear(&identity(), "mail").is_ok(),
                    change != Change::CancelSaveFail,
                );
            }
        }
    }
    #[tokio::test]
    async fn mail_actor_queue_rechecks_the_selected_scope_before_actual_handoff() {
        for prepared in [false, true] {
            for change in [Change::QueuedRole, Change::QueuedDay, Change::QueuedCancel] {
                let run = guarded_fixture(prepared, change).await;
                assert_unsent(&run, change);
                assert!(
                    run.commands.contains(&10926),
                    "actual actor queue was not occupied"
                );
                if change != Change::QueuedCancel {
                    assert!(
                        run.result.detail.contains("NotSent"),
                        "{}",
                        run.result.detail
                    );
                }
            }
        }
    }
    #[test]
    fn mail_pending_boundary_allows_only_unread_to_read_and_unrelated_changes() {
        let original = mailbox(json!({"mail":guard_rows(Change::Stable,false,false)})).unwrap();
        let selected = pending(&original);
        for change in [
            Change::Stable,
            Change::ReadForward,
            Change::NewUnrelated,
            Change::RemovedUnrelated,
            Change::Reordered,
        ] {
            let fresh = mailbox(json!({"mail":guard_rows(change,true,false)})).unwrap();
            assert!(same_boundary(&original, &selected, &fresh), "{change:?}");
        }
        for change in [
            Change::NewAttachment,
            Change::RemovedTarget,
            Change::TargetServer,
            Change::AttachmentLost,
            Change::ReadRegression,
            Change::ForeignServer,
        ] {
            let fresh = mailbox(json!({"mail":guard_rows(change,true,false)})).unwrap();
            assert!(!same_boundary(&original, &selected, &fresh), "{change:?}");
        }
    }
    #[test]
    fn crashed_mail_reserved_and_prepared_proofs_survive_reopen_and_next_server_day() {
        for prepared in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("receipts.sqlite3");
            let journal = Journal::new(&path);
            let before =
                evidence(&mailbox(json!({"mail":guard_rows(Change::Stable,false,false)})).unwrap());
            let mut permit = journal
                .reserve(
                    &identity(),
                    FreeAction::MailAll,
                    "original-mail-cycle",
                    NOW.into(),
                    &before,
                )
                .unwrap();
            if prepared {
                permit.prepare_send(NOW.into()).unwrap();
                assert!(permit.prepare_send(NOW.into()).is_err());
                assert!(permit.cancel_unsent().is_err());
            }
            drop(permit);
            drop(journal);
            let saved: StoredRows = {
                let db = rusqlite::Connection::open(&path).unwrap();
                let mut statement = db
                    .prepare("SELECT * FROM free_reward_receipts ORDER BY id")
                    .unwrap();
                statement
                    .query_map([], |row| {
                        (0..11)
                            .map(|index| row.get(index))
                            .collect::<Result<Vec<_>, _>>()
                    })
                    .unwrap()
                    .collect::<Result<Vec<_>, _>>()
                    .unwrap()
            };
            let reopened = Journal::new(&path);
            assert!(reopened.ensure_clear(&identity(), "mail").is_err());
            for now in [NOW, NOW + 86400] {
                assert!(reopened
                    .reserve(
                        &identity(),
                        FreeAction::MailAll,
                        "new-cycle",
                        now.into(),
                        &before,
                    )
                    .is_err());
            }
            let current: StoredRows = {
                let db = rusqlite::Connection::open(&path).unwrap();
                let mut statement = db
                    .prepare("SELECT * FROM free_reward_receipts ORDER BY id")
                    .unwrap();
                statement
                    .query_map([], |row| {
                        (0..11)
                            .map(|index| row.get(index))
                            .collect::<Result<Vec<_>, _>>()
                    })
                    .unwrap()
                    .collect::<Result<Vec<_>, _>>()
                    .unwrap()
            };
            assert_eq!(current, saved);
            assert_eq!(
                receipt_states(&path, &identity()),
                if prepared {
                    vec!["attempted"]
                } else {
                    vec!["reserved"]
                },
            );
        }
    }
    #[test]
    fn mail_prepared_live_cancellation_cannot_be_reused() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let journal = Journal::new(&path);
        let mut permit = journal
            .reserve(
                &identity(),
                FreeAction::MailAll,
                "original-mail-cycle",
                NOW.into(),
                &json!({"mail":[mail(1,0,1)]}),
            )
            .unwrap();
        assert!(permit.cancel_prepared_unsent().is_err());
        permit.prepare_send(NOW.into()).unwrap();
        assert!(permit.prepare_send(NOW.into()).is_err());
        permit.cancel_prepared_unsent().unwrap();
        assert!(permit.cancel_prepared_unsent().is_err());
        assert!(permit.prepare_send(NOW.into()).is_err());
        assert!(permit.confirm(&json!({"unproved":true})).is_err());
        assert!(permit.reject(&json!({"unproved":true})).is_err());
        assert_eq!(receipt_states(&path, &identity()), ["not_sent"]);
    }
    #[test]
    fn mail_id_scope_and_invalid_states_match_python_rules() {
        let mut other = mail(1, 1, 1);
        other["srv_id"] = json!("ns_301");
        assert_eq!(
            mailbox(json!({"mail":[mail(1,0,1),other]})).unwrap().len(),
            2
        );
        for value in [
            json!({}),
            json!({"mail":null}),
            json!({"mail":[mail(1,0,1),mail(1,0,1)]}),
            json!({"mail":[mail(0,0,1)]}),
            json!({"mail":[mail(1,3,1)]}),
            json!({"mail":[mail(1,0,2)]}),
            json!({"mail":[{"id":true,"srv_id":"ns_300","status":0,"has_items":1}]}),
        ] {
            assert!(mailbox(value).is_err());
        }
        for value in [
            json!({}),
            json!({"ids":[{"id":0,"srv_id":"ns_300"}]}),
            json!({"ids":[{"id":1,"srv_id":""}]}),
            json!({"ids":[{"id":1,"srv_id":"ns_300"},{"id":1,"srv_id":"ns_300"}]}),
        ] {
            assert!(acknowledged(value).is_err());
        }
    }
    #[test]
    fn python_mail_boundary_fixtures_match() {
        let fixtures: Vec<Value> =
            serde_json::from_str(include_str!("../../../../data/mail-fixtures.json")).unwrap();
        for case in fixtures {
            assert_eq!(
                mailbox(case["value"].clone()).is_ok(),
                case["accepted"] == true,
                "{case}"
            );
        }
    }
}
