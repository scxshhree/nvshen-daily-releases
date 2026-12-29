use super::{Engine, Kind, ResultSummary};
use crate::{login::gateway::Role, receipts::FreeAction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug)]
enum Mode {
    Login,
    Month,
}
impl Mode {
    fn task(self) -> &'static str {
        match self {
            Self::Login => "7day",
            Self::Month => "yueka",
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Login => "七天登陸",
            Self::Month => "月卡",
        }
    }
    fn query(self) -> u16 {
        match self {
            Self::Login => 21100,
            Self::Month => 16705,
        }
    }
    fn identity(self) -> &'static str {
        match self {
            Self::Login => "day",
            Self::Month => "card_type",
        }
    }
    fn action(self, id: u8) -> FreeAction {
        match self {
            Self::Login => FreeAction::LoginDay(id),
            Self::Month => FreeAction::MonthCard(id),
        }
    }
}
#[derive(Deserialize)]
struct Login {
    #[serde(rename = "type")]
    kind: u8,
    status_list: Vec<Day>,
}
#[derive(Deserialize)]
struct Day {
    day: u8,
    status: u8,
}
#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
struct Card {
    is_reward: u8,
    end_time: u32,
    days: u16,
    acc: u16,
}
#[derive(Clone, Serialize, PartialEq, Eq)]
enum State {
    Login { kind: u8, rows: BTreeMap<u8, u8> },
    Month(BTreeMap<u8, Card>),
}
fn state(value: Value, mode: Mode) -> Result<State, String> {
    match mode {
        Mode::Login => {
            let value: Login = serde_json::from_value(value).map_err(|_| "七天登陸状态不完整")?;
            if value.kind > 1 {
                return Err("七天登陸活动类型未知".into());
            }
            let maximum = if value.kind == 1 { 8 } else { 7 };
            let mut rows = BTreeMap::new();
            for row in value.status_list {
                if row.day == 0
                    || row.day > maximum
                    || !(1..=3).contains(&row.status)
                    || rows.insert(row.day, row.status).is_some()
                {
                    return Err("七天登陸天数或领取状态无效".into());
                }
            }
            Ok(State::Login {
                kind: value.kind,
                rows,
            })
        }
        Mode::Month => {
            let mut rows = BTreeMap::new();
            for card in 1..=2 {
                let mut fields = serde_json::Map::new();
                for field in ["is_reward", "end_time", "days", "acc"] {
                    fields.insert(field.into(), value[format!("card{card}_{field}")].clone());
                }
                let row: Card = serde_json::from_value(Value::Object(fields))
                    .map_err(|_| "月卡状态、天数或累计值不完整")?;
                if row.is_reward > 2 {
                    return Err("月卡领取状态无效".into());
                }
                rows.insert(card, row);
            }
            Ok(State::Month(rows))
        }
    }
}
impl State {
    fn due(&self) -> Vec<u8> {
        match self {
            Self::Login { rows, .. } => rows
                .iter()
                .filter(|(_, status)| **status == 2)
                .map(|(id, _)| *id)
                .collect(),
            Self::Month(rows) => rows
                .iter()
                .filter(|(_, row)| row.is_reward == 1)
                .map(|(id, _)| *id)
                .collect(),
        }
    }
    fn cycle(&self, id: u8) -> String {
        match self {
            Self::Login { kind, .. } => format!("login-type-{kind}"),
            Self::Month(rows) => format!(
                "card-{id}-ends-{}-days-{}",
                rows[&id].end_time, rows[&id].days
            ),
        }
    }
    fn expected(&self, id: u8) -> Result<Self, String> {
        if !self.due().contains(&id) {
            return Err("当前登陆奖励不可领，未发送".into());
        }
        let mut next = self.clone();
        match &mut next {
            Self::Login { rows, .. } => {
                rows.insert(id, 3);
            }
            Self::Month(rows) => {
                let row = rows.get_mut(&id).unwrap();
                row.days = row
                    .days
                    .checked_add(1)
                    .ok_or("月卡领取天数已超出协议范围，未领取")?;
                row.is_reward = 2;
            }
        }
        Ok(next)
    }
}
impl Engine<'_> {
    pub async fn login_rewards(&self, dry: bool, role: &Role) -> ResultSummary {
        self.login_reward_loop(dry, Mode::Login, role).await
    }
    pub async fn month_cards(&self, dry: bool, role: &Role) -> ResultSummary {
        self.login_reward_loop(dry, Mode::Month, role).await
    }
    async fn login_reward_loop(&self, dry: bool, mode: Mode, role: &Role) -> ResultSummary {
        let mut result = ResultSummary::new(mode.task());
        let work = async {
            if !dry {
                self.receipt_journal().ensure_clear_with_approval(self.identity, mode.task(), self.full_approval)?;
            }
            let (scope, constraints) = self.basic_scope(role).await?;
            let mut current = state(
                self.basic_read(&scope, &constraints, mode.query()).await?,
                mode,
            )?;
            let mut checked = self.basic_guard(&scope, &constraints).await?;
            let due = current.due();
            result
                .evidence
                .push(json!({"command":mode.query(),"state":current,"claimable":due}));
            if dry {
                result.kind = Kind::Queried;
                result.detail = format!("{}可领 {} 项；仅查询", mode.name(), due.len());
                return Ok::<(), String>(());
            }
            for id in due {
                let expected = current.expected(id)?;
                let now = checked.server_time();
                let before = serde_json::to_value(&current).map_err(|_| "登陆奖励状态不可用")?;
                let action = mode.action(id);
                #[cfg(test)]
                tests::durable_boundary(false);
                let mut permit = self.receipt_journal().reserve(
                    self.identity,
                    action.clone(),
                    &current.cycle(id),
                    now,
                    &before,
                )?;
                #[cfg(test)]
                tests::durable_boundary(true);
                permit.prepare_send(now)?;
                let preflight = async {
                    let protected = state(
                        self.basic_read(&scope, &constraints, mode.query()).await?,
                        mode,
                    )?;
                    if protected != current || !protected.due().contains(&id) {
                        return Err("登陆奖励原定完整状态已变化，未发送".into());
                    }
                    let guard = self.basic_guard(&scope, &constraints).await?;
                    Ok::<_, String>((protected, guard))
                }
                .await;
                let (protected, guard) = match preflight {
                    Ok(checked) => checked,
                    Err(cause) => {
                        return Err(Self::basic_unsent(
                            &mut permit,
                            &mut result,
                            action.command(),
                            cause,
                        ))
                    }
                };
                result.evidence.push(
                    json!({"command":action.command(),"id":id,"attempted":true,"confirmed":false}),
                );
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
                let ack = Self::ack(packet)?;
                if ack[mode.identity()].as_u64() != Some(u64::from(id)) {
                    return Err("登陆奖励应答身份不符，未重发".into());
                }
                if ack["code"].as_u64() == Some(0) {
                    let fresh = state(
                        self.basic_read(&scope, &constraints, mode.query()).await?,
                        mode,
                    )?;
                    let observed = self.basic_guard(&scope, &constraints).await?;
                    if fresh != current {
                        return Err("登陆奖励拒绝后的原定状态未确认，保留发送记录".into());
                    }
                    permit.reject(&json!({"before":before,"preflight":protected,"ack":ack,
                        "after":fresh,"wireScope":observed.evidence()}))?;
                    return Err("登陆奖励领取被拒绝，未继续".into());
                }
                if ack["code"].as_u64() != Some(1) {
                    return Err("登陆奖励应答未确认，未重发".into());
                }
                let fresh = state(
                    self.basic_read(&scope, &constraints, mode.query()).await?,
                    mode,
                )?;
                checked = self.basic_guard(&scope, &constraints).await?;
                if fresh != expected {
                    return Err("登陆奖励新状态、类型或天数未确认，未继续".into());
                }
                permit.confirm(&json!({"before":before,"preflight":protected,"ack":ack,
                    "after":fresh,"wireScope":checked.evidence()}))?;
                *result.evidence.last_mut().unwrap() = json!({"command":action.command(),"id":id,
                    "attempted":true,"confirmed":true,"after":fresh});
                result.done += 1;
                current = fresh;
            }
            result.kind = if result.done > 0 {
                Kind::Completed
            } else {
                Kind::Ready
            };
            result.detail = format!("{}独立确认 {} 项；未购买或续费", mode.name(), result.done);
            Ok(())
        }
        .await;
        self.daily_end(mode.task(),work.is_ok());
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
            level: 70,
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
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Fault {
        None,
        NoProgress,
        Partial,
        WrongId,
        TypeChanged,
        PaidChanged,
        Eof,
        Reject,
        Overflow,
    }
    async fn fixture(
        mode: Mode,
        fault: Fault,
        dry: bool,
    ) -> (ResultSummary, Vec<u8>, tempfile::TempDir) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            let mut claims = vec![];
            let mut used = [0u8; 2];
            let anchor = std::time::Instant::now();
            let mut signature: Option<Value> = None;
            let mut index = 0;
            let mut initialized = false;
            while let Ok(size) = stream.read_u32().await {
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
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
                    index += 1;
                    assert_eq!(values["idx"], index);
                    assert!(signature.replace(values).is_none());
                    continue;
                }
                let signed = signature.take().expect("signed login/month native request");
                assert_eq!(
                    signed,
                    crate::transport::signing_fields(
                        command,
                        index,
                        signed["time"].as_u64().unwrap() as u32
                    )
                );
                if !initialized {
                    stream
                        .write_all(&frame(&codec, 10301, &role_data(&codec)))
                        .await
                        .unwrap();
                    initialized = true;
                }
                let value = if command == 1199 {
                    json!({"time":NOW+anchor.elapsed().as_secs() as u32})
                } else if command == mode.query() {
                    match mode {
                        Mode::Login => {
                            json!({"type":if fault==Fault::TypeChanged && !claims.is_empty() {1}else{0},
                                "status_list":[{"day":1,"status":if used[0]>0 {3}else{2}},
                                {"day":2,"status":if used[1]>0 {3}else{2}}]})
                        }
                        Mode::Month => json!({"card1_is_reward":if used[0]>0 {2}else{1},
                                "card1_days":if fault==Fault::Overflow {65535}else{u16::from(used[0])},
                                "card1_end_time":1793800000u32,"card1_acc":0,
                                "card2_is_reward":if used[1]>0 {2}else{1},"card2_days":used[1],
                                "card2_end_time":1793800000u32,
                                "card2_acc":if fault==Fault::PaidChanged && !claims.is_empty() {1}else{0}}),
                    }
                } else if command == mode.action(1).command() {
                    assert_eq!(bytes.len(), 3);
                    let id = bytes[2];
                    assert!((1..=2).contains(&id));
                    claims.push(id);
                    if fault == Fault::Eof {
                        break;
                    }
                    if fault != Fault::NoProgress
                        && fault != Fault::Reject
                        && !(fault == Fault::Partial && claims.len() > 1)
                    {
                        used[usize::from(id) - 1] += 1;
                    }
                    json!({"code":if fault==Fault::Reject {0}else{1},"msg":"",
                            (mode.identity()):if fault==Fault::WrongId {9}else{id}})
                } else {
                    panic!("unexpected command {command}")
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
        let engine = Engine::new(&session, &journal, &identity, &cancel).unwrap();
        let result = engine.login_reward_loop(dry, mode, &role()).await;
        session.close().await;
        (result, server.await.unwrap(), folder)
    }
    #[test]
    fn python_login_and_month_boundaries_match() {
        let fixtures: Vec<Value> =
            serde_json::from_str(include_str!("../../../../data/login-reward-fixtures.json"))
                .unwrap();
        for case in fixtures {
            let mode = if case["kind"] == "login" {
                Mode::Login
            } else {
                Mode::Month
            };
            assert_eq!(
                state(case["value"].clone(), mode).is_ok(),
                case["accepted"] == true,
                "{case}"
            );
        }
    }
    #[tokio::test]
    async fn two_free_reward_paths_confirm_all_ready_entries_without_purchase_commands() {
        for mode in [Mode::Login, Mode::Month] {
            let (result, claims, _) = fixture(mode, Fault::None, false).await;
            assert_eq!(result.kind, Kind::Completed);
            assert_eq!(result.done, 2);
            assert_eq!(claims, vec![1, 2]);
            let (result, claims, folder) = fixture(mode, Fault::None, true).await;
            assert_eq!(result.kind, Kind::Queried);
            assert!(claims.is_empty());
            assert!(!folder.path().join("receipts.sqlite3").exists());
        }
    }
    #[tokio::test]
    async fn partial_unknown_changed_activity_and_paid_fields_preserve_fences_without_replay() {
        for mode in [Mode::Login, Mode::Month] {
            let change = match mode {
                Mode::Login => Fault::TypeChanged,
                Mode::Month => Fault::PaidChanged,
            };
            for fault in [
                Fault::NoProgress,
                Fault::Partial,
                Fault::WrongId,
                Fault::Eof,
                Fault::Reject,
                change,
            ] {
                let (result, claims, folder) = fixture(mode, fault, false).await;
                assert_eq!(result.kind, Kind::Failed);
                assert_eq!(result.done, usize::from(fault == Fault::Partial));
                assert_eq!(claims.len(), if fault == Fault::Partial { 2 } else { 1 });
                let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
                assert_eq!(
                    Journal::new(&folder.path().join("receipts.sqlite3"))
                        .ensure_clear(&identity, mode.task())
                        .is_ok(),
                    fault == Fault::Reject
                );
            }
        }
    }
    #[tokio::test]
    async fn overflowing_month_day_never_starts_a_claim() {
        let (result, claims, folder) = fixture(Mode::Month, Fault::Overflow, false).await;
        assert_eq!(result.kind, Kind::Failed);
        assert!(claims.is_empty());
        assert!(!folder.path().join("receipts.sqlite3").exists());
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
        NativeTail,
        NativeShort,
        Cancel,
        MovingClock,
        FrozenClock,
        LoginKind,
        LoginDay,
        LoginStatus,
        LoginNewDay,
        LoginReorder,
        MonthField(u8, u8),
        MonthZero,
        MonthPast,
        Prefix,
        RefusalRole,
        RefusalNative,
        Reject,
        SecondNative,
        CancelPreflight,
        CancelSaveFail,
        QueuedRole,
        QueuedDay,
        QueuedCancel,
        CancelHandoff,
        CancelAfter,
    }
    fn identity() -> String {
        crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
    }
    fn native_state(mode: Mode, used: &[u8; 2], change: Change, changed: bool) -> Value {
        match mode {
            Mode::Login => {
                let mut value = json!({"type":0,"status_list":[
                    {"day":1,"status":if used[0]>0 {3}else{2}},
                    {"day":2,"status":if used[1]>0 {3}else{2}}]});
                if changed {
                    match change {
                        Change::LoginKind => value["type"] = json!(1),
                        Change::LoginDay => value["status_list"][0]["day"] = json!(3),
                        Change::LoginStatus => value["status_list"][0]["status"] = json!(1),
                        Change::LoginNewDay => value["status_list"]
                            .as_array_mut()
                            .unwrap()
                            .push(json!({"day":3,"status":2})),
                        Change::LoginReorder => {
                            value["status_list"].as_array_mut().unwrap().reverse()
                        }
                        _ => {}
                    }
                }
                value
            }
            Mode::Month => {
                let expiry = match change {
                    Change::MonthZero => 0,
                    Change::MonthPast => NOW - 1,
                    _ => NOW + 100_000,
                };
                let mut value = json!({
                    "card1_is_reward":if used[0]>0 {2}else{1},"card1_end_time":expiry,
                    "card1_days":used[0],"card1_acc":0,
                    "card2_is_reward":if used[1]>0 {2}else{1},"card2_end_time":expiry,
                    "card2_days":used[1],"card2_acc":0});
                if changed {
                    if let Change::MonthField(card, field) = change {
                        let key = format!(
                            "card{card}_{}",
                            ["is_reward", "end_time", "days", "acc"][usize::from(field)]
                        );
                        value[&key] = json!(if field == 0 {
                            0
                        } else {
                            value[&key].as_u64().unwrap() + 1
                        });
                    }
                }
                value
            }
        }
    }
    fn receipt_rows(
        path: &std::path::Path,
        own: bool,
    ) -> Vec<(String, String, String, String, i64)> {
        let db = rusqlite::Connection::open(path).unwrap();
        let query = if own {
            "SELECT state,before_json,COALESCE(after_json,''),cycle,day FROM free_reward_receipts WHERE identity=? ORDER BY id"
        } else {
            "SELECT state,before_json,COALESCE(after_json,''),cycle,day FROM free_reward_receipts WHERE identity<>? ORDER BY id"
        };
        let mut statement = db.prepare(query).unwrap();
        statement
            .query_map([identity()], |row| {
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
            .unwrap()
    }
    fn foreign_rows(path: &std::path::Path) -> Vec<Vec<rusqlite::types::Value>> {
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
    struct GuardRun {
        result: ResultSummary,
        claims: Vec<u8>,
        rows: Vec<(String, String, String, String, i64)>,
    }
    async fn guarded_fixture(mode: Mode, prepared: bool, change: Change) -> GuardRun {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let journal = Journal::new(&path);
        let foreign = crate::spending::identity("original", "gjx", 9, "ns_300").unwrap();
        let mut old = journal
            .reserve(
                &foreign,
                FreeAction::LoginDay(1),
                "original-cycle",
                NOW.into(),
                &json!({"original":"immutable-before"}),
            )
            .unwrap();
        old.prepare_send(NOW.into()).unwrap();
        drop(old);
        let original = foreign_rows(&path);
        if change == Change::CancelSaveFail {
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
            started.recv().unwrap();
            let db = rusqlite::Connection::open(lock_path).unwrap();
            db.execute_batch("BEGIN IMMEDIATE").unwrap();
            let owned: i64 = db
                .query_row(
                    "SELECT COUNT(*) FROM free_reward_receipts WHERE identity=?",
                    [identity()],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(owned, i64::from(prepared));
            if prepared {
                let stage: String = db
                    .query_row(
                        "SELECT state FROM free_reward_receipts WHERE identity=?",
                        [identity()],
                        |row| row.get(0),
                    )
                    .unwrap();
                assert_eq!(stage, "reserved");
            }
            ready.send(()).unwrap();
            notice.send(()).unwrap();
            released.recv().unwrap();
            db.execute_batch("COMMIT").unwrap();
        });
        let cancel = CancellationToken::new();
        let remote_cancel = cancel.clone();
        let (queue_ready, wait_queue) = std::sync::mpsc::channel();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            let anchor = std::time::Instant::now();
            let mut changed = false;
            let mut release = Some(release);
            let mut signature = None;
            let mut index = 0;
            let mut initialized = false;
            let mut claims = vec![];
            let mut used = [0u8; 2];
            let mut reads = 0;
            let mut last_clock: Option<(u32, std::time::Instant)> = None;
            let mut durable_clock_observed = false;
            loop {
                let len = tokio::select! {
                    incoming=stream.read_u32()=>match incoming {Ok(len)=>len,Err(_)=>break},
                    held=&mut noticed,if !changed=>{
                        held.unwrap(); tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                        changed=true;
                        let mut push=vec![];
                        match change {
                            Change::Rid|Change::Server|Change::Name=>{
                                let mut value=role_data(&codec);
                                match change {
                                    Change::Rid=>value["rid"]=json!(8),
                                    Change::Server=>value["srv_id"]=json!("ns_301"),
                                    _=>value["name"]=json!("OtherFixture"),
                                }
                                push.extend(frame(&codec,10301,&value));
                            },
                            Change::BadRole=>push.extend(codec::frame(10301,&[0]).unwrap()),
                            Change::TailRole=>{
                                let mut body=codec::encode_fields(&codec.schema.recv["10301"],&role_data(&codec),0).unwrap();
                                body.push(99); push.extend(codec::frame(10301,&body).unwrap());
                            },
                            Change::Day=>push.extend(frame(&codec,1199,&json!({"time":NOW+86400}))),
                            Change::ClockBack=>push.extend(frame(&codec,1199,&json!({"time":NOW-20}))),
                            Change::BadClock=>push.extend(codec::frame(1199,&[0]).unwrap()),
                            Change::Cancel|Change::CancelSaveFail=>remote_cancel.cancel(),
                            _=>{}
                        }
                        if !push.is_empty() {stream.write_all(&push).await.unwrap();}
                        tokio::time::sleep(if matches!(change,Change::FrozenClock|Change::MovingClock) {
                            std::time::Duration::from_millis(1100)
                        }else{std::time::Duration::from_millis(80)}).await;
                        if matches!(change,Change::FrozenClock|Change::MovingClock) {
                            let (previous,observed_at)=last_clock.expect("native login/month clock before SQL wait");
                            assert!(observed_at.elapsed()>=std::time::Duration::from_secs(1));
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
                        release.take().unwrap().send(()).unwrap(); continue;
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
                let signed = signature.take().unwrap();
                assert_eq!(
                    signed,
                    crate::transport::signing_fields(
                        command,
                        index,
                        signed["time"].as_u64().unwrap() as u32
                    )
                );
                if !initialized {
                    stream
                        .write_all(&frame(&codec, 10301, &role_data(&codec)))
                        .await
                        .unwrap();
                    initialized = true;
                }
                let refusal = matches!(
                    change,
                    Change::Reject | Change::RefusalRole | Change::RefusalNative
                );
                let value = if command == 1199 {
                    let time = if changed && change == Change::Day {
                        NOW + 86400
                    } else if changed && change == Change::ClockBack {
                        NOW - 20
                    } else if changed && change == Change::FrozenClock {
                        last_clock.expect("native login/month frozen sample").0
                    } else {
                        NOW + anchor.elapsed().as_secs() as u32
                    };
                    json!({"time":time})
                } else if command == 10905 {
                    queue_ready.send(()).unwrap();
                    tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                    match change {
                        Change::QueuedRole => {
                            let mut data = role_data(&codec);
                            data["rid"] = json!(8);
                            stream
                                .write_all(&frame(&codec, 10301, &data))
                                .await
                                .unwrap();
                        }
                        Change::QueuedDay => stream
                            .write_all(&frame(&codec, 1199, &json!({"time":NOW+86400})))
                            .await
                            .unwrap(),
                        Change::QueuedCancel => remote_cancel.cancel(),
                        _ => panic!("unexpected occupied queue {change:?}"),
                    }
                    json!({"world_lev":70})
                } else if command == mode.query() {
                    reads += 1;
                    if changed && change == Change::CancelPreflight {
                        remote_cancel.cancel();
                    }
                    let mut value = native_state(mode, &used, change, changed);
                    if (change == Change::SecondNative && reads >= 4)
                        || (change == Change::RefusalNative && !claims.is_empty())
                    {
                        match mode {
                            Mode::Login => value["type"] = json!(1),
                            Mode::Month => value["card2_acc"] = json!(1),
                        }
                    }
                    value
                } else if command == mode.action(1).command() {
                    let id = values[mode.identity()].as_u64().unwrap() as u8;
                    assert_eq!(values, json!({(mode.identity()):id}));
                    assert!((1..=2).contains(&id));
                    claims.push(id);
                    if change == Change::CancelAfter {
                        remote_cancel.cancel();
                        break;
                    }
                    if !refusal {
                        used[usize::from(id - 1)] += 1;
                    }
                    if change == Change::RefusalRole {
                        let mut value = role_data(&codec);
                        value["rid"] = json!(8);
                        stream
                            .write_all(&frame(&codec, 10301, &value))
                            .await
                            .unwrap();
                    }
                    json!({"code":if refusal {0}else{1},"msg":"",(mode.identity()):id})
                } else {
                    panic!("unexpected login/month command {command}")
                };
                let mut body =
                    codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
                        .unwrap();
                if changed
                    && command == mode.query()
                    && matches!(change, Change::NativeTail | Change::NativeShort)
                {
                    if change == Change::NativeTail {
                        body.push(99);
                    } else {
                        body.pop();
                    }
                }
                if changed && change == Change::BadClock && command == 1199 {
                    body.truncate(1);
                }
                let outgoing = codec::frame(command, &body).unwrap();
                if command == mode.action(1).command() && change == Change::Prefix {
                    stream
                        .write_all(&outgoing[..outgoing.len() - 1])
                        .await
                        .unwrap();
                    break;
                }
                if stream.write_all(&outgoing).await.is_err() {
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
                matches!(change, Change::FrozenClock | Change::MovingClock),
                "login/month native sample at the held SQL boundary"
            );
            claims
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
        let connection = Arc::clone(&session);
        let run_journal = journal.clone();
        let run_cancel = cancel.clone();
        let queued_session = Arc::clone(&session);
        let queued_cancel = cancel.clone();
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
            if matches!(
                change,
                Change::QueuedRole
                    | Change::QueuedDay
                    | Change::QueuedCancel
                    | Change::CancelHandoff
            ) {
                HANDOFF_BOUNDARY.with(|slot| {
                    *slot.borrow_mut() = Some(Box::new(move || {
                        if change == Change::CancelHandoff {
                            queued_cancel.cancel();
                            return;
                        }
                        tokio::runtime::Handle::current().spawn(async move {
                            let result = queued_session
                                .request(
                                    &Codec::new(crate::PROTOCOL).unwrap(),
                                    crate::transport::RequestSpec {
                                        command: 10905,
                                        expected: 10905,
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
                Engine::new(&connection, &run_journal, &identity(), &run_cancel)
                    .unwrap()
                    .login_reward_loop(false, mode, &role())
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
        let claims = server.await.unwrap();
        assert_eq!(foreign_rows(&path), original);
        let rows = receipt_rows(&path, true);
        let first = state(native_state(mode, &[0, 0], change, false), mode).unwrap();
        let second = first.expected(1).unwrap();
        for row in &rows {
            let before: Value = serde_json::from_str(&row.1).unwrap();
            if before == serde_json::to_value(&first).unwrap() {
                assert_eq!(row.3, first.cycle(1));
            } else {
                assert_eq!(before, serde_json::to_value(&second).unwrap());
                assert_eq!(row.3, second.cycle(2));
            }
            assert_eq!(row.4, crate::spending::server_day(NOW.into()).unwrap());
        }
        GuardRun {
            result,
            claims,
            rows,
        }
    }
    fn unsent(run: GuardRun, mode: Mode, change: Change) {
        assert_eq!(
            run.result.kind,
            Kind::Failed,
            "{mode:?} {change:?}: {}",
            run.result.detail
        );
        assert_eq!(run.result.done, 0);
        assert!(run.claims.is_empty(), "{mode:?} {change:?}");
        assert_eq!(run.rows.len(), 1);
        assert_eq!(run.rows[0].0, "not_sent", "{mode:?} {change:?}");
        assert!(run
            .result
            .evidence
            .iter()
            .any(|row| row["notSent"] == true && row["attempted"] == false));
    }
    #[tokio::test]
    async fn actual_sqlite_waits_pin_login_and_month_native_role_day_and_target() {
        for mode in [Mode::Login, Mode::Month] {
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
                    Change::NativeTail,
                    Change::NativeShort,
                    Change::Cancel,
                ] {
                    unsent(guarded_fixture(mode, prepared, change).await, mode, change);
                }
                let stable = guarded_fixture(mode, prepared, Change::Stable).await;
                assert_eq!(
                    stable.result.kind,
                    Kind::Completed,
                    "{:?}: {}",
                    mode,
                    stable.result.detail
                );
                assert_eq!(stable.claims, vec![1, 2]);
                assert_eq!(stable.result.done, 2);
                assert!(stable.rows.iter().all(|row| row.0 == "confirmed"));
            }
        }
    }
    #[tokio::test]
    async fn login_full_kind_day_status_map_is_pinned_but_order_is_not() {
        for prepared in [false, true] {
            for change in [
                Change::LoginKind,
                Change::LoginDay,
                Change::LoginStatus,
                Change::LoginNewDay,
            ] {
                unsent(
                    guarded_fixture(Mode::Login, prepared, change).await,
                    Mode::Login,
                    change,
                );
            }
            let run = guarded_fixture(Mode::Login, prepared, Change::LoginReorder).await;
            assert_eq!(run.result.kind, Kind::Completed, "{}", run.result.detail);
            assert_eq!(run.claims, vec![1, 2]);
        }
    }
    #[tokio::test]
    async fn both_month_cards_pin_every_field_without_inventing_expiry() {
        for prepared in [false, true] {
            for card in [1, 2] {
                for field in 0..4 {
                    let change = Change::MonthField(card, field);
                    unsent(
                        guarded_fixture(Mode::Month, prepared, change).await,
                        Mode::Month,
                        change,
                    );
                }
            }
            for change in [Change::MonthZero, Change::MonthPast] {
                let run = guarded_fixture(Mode::Month, prepared, change).await;
                assert_eq!(
                    run.result.kind,
                    Kind::Completed,
                    "{change:?}: {}",
                    run.result.detail
                );
                assert_eq!(run.claims, vec![1, 2]);
            }
        }
    }
    #[tokio::test]
    async fn login_month_clock_unknown_refusal_and_partial_outcomes_remain_distinct() {
        for mode in [Mode::Login, Mode::Month] {
            let moving = guarded_fixture(mode, true, Change::MovingClock).await;
            assert_eq!(
                moving.result.kind,
                Kind::Completed,
                "{}",
                moving.result.detail
            );
            unsent(
                guarded_fixture(mode, true, Change::FrozenClock).await,
                mode,
                Change::FrozenClock,
            );
            for change in [
                Change::Prefix,
                Change::RefusalRole,
                Change::RefusalNative,
                Change::CancelAfter,
            ] {
                let run = guarded_fixture(mode, true, change).await;
                assert_eq!(run.result.kind, Kind::Failed);
                assert_eq!(run.claims, vec![1]);
                assert_eq!(run.rows[0].0, "attempted");
            }
            let rejected = guarded_fixture(mode, true, Change::Reject).await;
            assert_eq!(rejected.claims, vec![1]);
            assert_eq!(rejected.rows[0].0, "rejected");
            let partial = guarded_fixture(mode, true, Change::SecondNative).await;
            assert_eq!(partial.result.done, 1);
            assert_eq!(partial.claims, vec![1]);
            assert_eq!(
                partial
                    .rows
                    .iter()
                    .filter(|row| row.0 == "confirmed")
                    .count(),
                1
            );
            assert_eq!(
                partial
                    .rows
                    .iter()
                    .filter(|row| row.0 == "not_sent")
                    .count(),
                1
            );
            unsent(
                guarded_fixture(mode, true, Change::CancelPreflight).await,
                mode,
                Change::CancelPreflight,
            );
            let abort = guarded_fixture(mode, true, Change::CancelSaveFail).await;
            assert_eq!(abort.result.kind, Kind::Failed);
            assert!(abort.claims.is_empty());
            assert_eq!(abort.rows[0].0, "attempted");
            assert!(abort.result.detail.contains("保存失败"));
        }
    }
    #[tokio::test]
    async fn login_month_actor_queues_and_final_cancellation_never_send_the_stale_action() {
        for mode in [Mode::Login, Mode::Month] {
            for prepared in [false, true] {
                for change in [
                    Change::QueuedRole,
                    Change::QueuedDay,
                    Change::QueuedCancel,
                    Change::CancelHandoff,
                ] {
                    unsent(guarded_fixture(mode, prepared, change).await, mode, change);
                }
            }
        }
    }
    #[tokio::test]
    async fn login_month_crash_fences_and_cancelled_runs_never_reach_native_reads() {
        for mode in [Mode::Login, Mode::Month] {
            for prepared in [false, true] {
                for next_day in [false, true] {
                    let folder = tempfile::tempdir().unwrap();
                    let path = folder.path().join("receipts.sqlite3");
                    let journal = Journal::new(&path);
                    let mut permit = journal
                        .reserve(
                            &identity(),
                            mode.action(1),
                            "original-cycle",
                            (NOW - if next_day { 86400 } else { 0 }).into(),
                            &json!({"original":true}),
                        )
                        .unwrap();
                    if prepared {
                        permit
                            .prepare_send((NOW - if next_day { 86400 } else { 0 }).into())
                            .unwrap();
                    }
                    drop(permit);
                    let before = receipt_rows(&path, true);
                    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                    let address = listener.local_addr().unwrap();
                    let server = tokio::spawn(async move {
                        let (mut stream, _) = listener.accept().await.unwrap();
                        let mut bytes = vec![];
                        stream.read_to_end(&mut bytes).await.unwrap();
                        bytes
                    });
                    let cancel = CancellationToken::new();
                    let session = Session::connect(
                        address,
                        Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
                        &cancel,
                    )
                    .await
                    .unwrap();
                    let result = Engine::new(&session, &Journal::new(&path), &identity(), &cancel)
                        .unwrap()
                        .login_reward_loop(false, mode, &role())
                        .await;
                    assert_eq!(result.kind, Kind::Failed);
                    session.close().await;
                    assert_eq!(server.await.unwrap(), crate::transport::PREAMBLE);
                    assert_eq!(receipt_rows(&path, true), before);
                }
            }
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("receipts.sqlite3");
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut bytes = vec![];
                stream.read_to_end(&mut bytes).await.unwrap();
                bytes
            });
            let cancel = CancellationToken::new();
            let session = Session::connect(
                address,
                Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
                &cancel,
            )
            .await
            .unwrap();
            cancel.cancel();
            let result = Engine::new(&session, &Journal::new(&path), &identity(), &cancel)
                .unwrap()
                .login_reward_loop(false, mode, &role())
                .await;
            assert_eq!(result.kind, Kind::Failed);
            session.close().await;
            assert_eq!(server.await.unwrap(), crate::transport::PREAMBLE);
            assert!(!path.exists());
        }
    }
}
