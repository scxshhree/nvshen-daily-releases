use super::{Engine, Kind, ResultSummary};
use crate::{
    login::gateway::Role,
    receipts::FreeAction,
    run_scope::{Constraints, RunScope},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Market {
    list: Vec<Product>,
}
#[derive(Deserialize, Serialize)]
struct Product {
    id: u32,
    status: u8,
    expire_time: u32,
}
#[derive(Deserialize)]
struct Catalog {
    ids: Vec<Entry>,
}
#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
struct Entry {
    id: u32,
    status: u8,
    show: u8,
}
#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
struct Fund {
    id: u32,
    current_day: u16,
    group_id: u16,
    endtime: u32,
    status: u8,
}
fn catalog(value: Value) -> Result<BTreeMap<u32, Entry>, String> {
    let value: Catalog = serde_json::from_value(value).map_err(|_| "成長基金目录不完整")?;
    let mut rows = BTreeMap::new();
    for row in value.ids {
        if row.id == 0 || row.status > 3 || row.show > 1 || rows.insert(row.id, row).is_some() {
            return Err("成長基金目录身份、状态或显示标志无效".into());
        }
    }
    if rows.len() > 50 {
        return Err("成長基金目录超出本轮核查上限".into());
    }
    Ok(rows)
}
fn detail(value: Value, id: u32) -> Result<Fund, String> {
    let row: Fund = serde_json::from_value(value).map_err(|_| "成長基金详情不完整")?;
    if row.id == 0
        || row.id != id
        || row.status > 3
        || [1, 2].contains(&row.status)
            && (row.group_id == 0 || row.current_day == 0 || row.endtime == 0)
    {
        return Err("成長基金身份、期数、天数或领取状态无效".into());
    }
    Ok(row)
}
fn market(value: Value) -> Result<BTreeMap<u32, Product>, String> {
    let value: Market = serde_json::from_value(value).map_err(|_| "特權商城商品状态不完整")?;
    let mut rows = BTreeMap::new();
    for row in value.list {
        if row.id == 0 || row.status > 1 || rows.insert(row.id, row).is_some() {
            return Err("特權商城商品身份或购买状态无效".into());
        }
    }
    Ok(rows)
}
impl Engine<'_> {
    pub async fn privilege_market(&self) -> ResultSummary {
        let mut result = ResultSummary::new("vipgift");
        match self.read(24502).await.and_then(market) {
            Ok(rows) => {
                result.kind = Kind::Queried;
                result.detail = format!("特權商城确认 {} 项；仅查询，不购买或领取", rows.len());
                result
                    .evidence
                    .push(json!({"command":24502,"products":rows.values().collect::<Vec<_>>()}));
                result
            }
            Err(cause) => result.failed(cause),
        }
    }
    pub async fn funds(&self, dry: bool, maximum: u8, role: &Role) -> ResultSummary {
        let mut result = ResultSummary::new("fund");
        let work = async {
            if maximum > 50 {
                return Err("成長基金每轮领取上限必须为0至50".into());
            }
            let preview = dry || maximum == 0;
            if !preview {
                self.journal.ensure_clear_with_approval(self.identity, "fund", self.full_approval)?;
            }
            let (scope, base_constraints) = self.basic_scope(role).await?;
            let entries = catalog(self.basic_read(&scope, &base_constraints, 24700).await?)?;
            self.basic_guard(&scope, &base_constraints).await?;
            let mut remaining = vec![];
            let mut checked = 0;
            result
                .evidence
                .push(json!({"command":24700,"entries":entries.values().collect::<Vec<_>>()}));
            for id in entries.keys() {
                let selected = catalog(self.basic_read(&scope, &base_constraints, 24700).await?)?;
                if !selected.keys().eq(entries.keys()) {
                    return Err("成長基金原定目录已变化，已确认部分保留".into());
                }
                let selected_entry = selected[id].clone();
                let before = self.fund_detail(&scope, &base_constraints, *id).await?;
                let initial = self.basic_guard(&scope, &base_constraints).await?;
                checked += 1;
                result
                    .evidence
                    .push(json!({"command":24701,"reply":before}));
                if before.status != 1 {
                    continue;
                }
                let now = initial.server_time();
                if i64::from(before.endtime) <= now {
                    return Err("成長基金奖励期已结束但仍显示可领，未提交".into());
                }
                if preview || result.done >= usize::from(maximum) {
                    remaining.push(*id);
                    continue;
                }
                let mut constraints = Constraints::role_day();
                constraints.bound_absolute_expiry(before.endtime)?;
                let cycle = format!(
                    "group-{}-day-{}-ends-{}",
                    before.group_id, before.current_day, before.endtime
                );
                #[cfg(test)]
                tests::durable_boundary(false);
                let mut permit = self.journal.reserve(
                    self.identity,
                    FreeAction::Fund(*id),
                    &cycle,
                    now,
                    &serde_json::to_value(&before).map_err(|_| "成長基金状态不可用")?,
                )?;
                #[cfg(test)]
                tests::durable_boundary(true);
                permit.prepare_send(now)?;
                let preflight = async {
                    let fresh_catalog =
                        catalog(self.basic_read(&scope, &constraints, 24700).await?)?;
                    let protected = self.fund_detail(&scope, &constraints, *id).await?;
                    if !fresh_catalog.keys().eq(entries.keys())
                        || fresh_catalog.get(id) != Some(&selected_entry)
                        || protected != before
                        || protected.status != 1
                    {
                        return Err("成長基金原定条目、期数或目录已变化，未发送".into());
                    }
                    let guard = self.basic_guard(&scope, &constraints).await?;
                    if i64::from(before.endtime) <= guard.server_time() {
                        return Err("成長基金原定奖励期已结束，未发送".into());
                    }
                    Ok::<_, String>((fresh_catalog, protected, guard))
                }
                .await;
                let (protected_catalog, protected, guard) = match preflight {
                    Ok(checked) => checked,
                    Err(cause) => {
                        return Err(Self::basic_unsent(&mut permit, &mut result, 24702, cause))
                    }
                };
                result
                    .evidence
                    .push(json!({"command":24702,"id":id,"attempted":true,"confirmed":false}));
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
                let code = ack["code"].as_u64();
                if !matches!(code, Some(0 | 1)) {
                    return Err("成長基金领取应答未确认，未重发".into());
                }
                let after = self.fund_detail(&scope, &base_constraints, *id).await?;
                let after_catalog =
                    catalog(self.basic_read(&scope, &base_constraints, 24700).await?)?;
                let observed = self.basic_guard(&scope, &base_constraints).await?;
                if code == Some(0) {
                    if after != before
                        || !after_catalog.keys().eq(entries.keys())
                        || after_catalog.get(id) != Some(&selected_entry)
                    {
                        return Err("成長基金拒绝后的原定上下文未确认，保留发送记录".into());
                    }
                    permit.reject(&json!({"before":before,"preflight":protected,
                        "preflightCatalog":protected_catalog,"ack":ack,"after":after,
                        "afterCatalog":after_catalog,"wireScope":observed.evidence()}))?;
                    return Err("成長基金领取被拒绝，未重发或继续".into());
                }
                let mut expected = before.clone();
                expected.status = 2;
                if after != expected {
                    return Err("成長基金新状态、期数或天数未确认，未继续".into());
                }
                permit.confirm(&json!({"before":before,"preflight":protected,
                    "preflightCatalog":protected_catalog,"ack":ack,"after":after,
                    "afterCatalog":after_catalog,"wireScope":observed.evidence()}))?;
                *result.evidence.last_mut().unwrap() = json!({"command":24702,"id":id,
                    "attempted":true,"confirmed":true,"after":after});
                result.done += 1;
                if !after_catalog.keys().eq(entries.keys()) {
                    return Err("成長基金领取后目录已变化，已确认部分保留".into());
                }
            }
            if result.done > 0 {
                let fresh = catalog(self.basic_read(&scope, &base_constraints, 24700).await?)?;
                self.basic_guard(&scope, &base_constraints).await?;
                if !fresh.keys().eq(entries.keys()) {
                    return Err("成長基金领取后目录已变化，已确认部分保留".into());
                }
            }
            result
                .evidence
                .push(json!({"remainingReady":remaining,"checked":checked}));
            result.kind = if preview {
                Kind::Queried
            } else if result.done > 0 {
                Kind::Completed
            } else {
                Kind::Ready
            };
            result.detail = format!(
                "成長基金确认领取 {} 项，检查 {checked} 项；不购买基金",
                result.done
            );
            if !remaining.is_empty() {
                result.remaining_rewards = remaining.len();
                if !preview {
                    result.kind = Kind::Pending;
                }
                result.detail.push_str(&format!(
                    "；仍有 {} 项可领（{}）",
                    remaining.len(),
                    if preview { "仅查询" } else { "本轮上限" }
                ));
            }
            Ok(())
        }
        .await;
        match work {
            Ok(()) => result,
            Err(cause) => result.failed(cause),
        }
    }
    async fn fund_detail(
        &self,
        scope: &RunScope,
        constraints: &Constraints,
        id: u32,
    ) -> Result<Fund, String> {
        self.mutation_guard(scope, constraints).await?;
        detail(self.read_values(24701, json!({"id":id})).await?, id)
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
        ChangedPeriod,
        Partial,
        Expired,
        CatalogChanged,
        Eof,
        Reject,
        Unpurchased,
    }
    async fn fixture(
        fault: Fault,
        dry: bool,
        maximum: u8,
        shop: bool,
    ) -> (ResultSummary, Vec<u16>, tempfile::TempDir) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            let mut commands = vec![];
            let mut count = 0;
            let mut claimed = vec![];
            let mut signature: Option<Value> = None;
            let mut index = 0;
            let anchor = std::time::Instant::now();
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
                let signed = signature.take().expect("signed fund native request");
                assert_eq!(
                    signed,
                    crate::transport::signing_fields(
                        command,
                        index,
                        signed["time"].as_u64().unwrap() as u32
                    )
                );
                commands.push(command);
                if commands.len() == 1 && command == 1199 {
                    stream
                        .write_all(&frame(&codec, 10301, &role_data(&codec)))
                        .await
                        .unwrap();
                }
                let value = match command {
                    1199 => json!({"time":NOW+anchor.elapsed().as_secs() as u32}),
                    24502 => json!({"list":[{"id":1,"status":0,"expire_time":0}]}),
                    24700 => {
                        let ids = if fault == Fault::CatalogChanged && count > 0 {
                            vec![101]
                        } else {
                            vec![101, 102]
                        };
                        json!({"ids":ids.into_iter().map(|id|json!({"id":id,"status":1,"show":1})).collect::<Vec<_>>()})
                    }
                    24701 => {
                        let id = u32::from_be_bytes(bytes[2..6].try_into().unwrap());
                        json!({"id":id,"status":if fault==Fault::Unpurchased {0}else if claimed.contains(&id) {2}else{1},
                            "current_day":6,"group_id":if fault==Fault::ChangedPeriod && count>0 {4}else{3},
                            "endtime":if fault==Fault::Expired {1793621800u32}else{1793800000u32}})
                    }
                    24702 => {
                        let id = u32::from_be_bytes(bytes[2..6].try_into().unwrap());
                        count += 1;
                        if fault == Fault::Eof {
                            break;
                        }
                        if fault != Fault::NoProgress
                            && fault != Fault::Reject
                            && !(fault == Fault::Partial && count > 1)
                        {
                            claimed.push(id);
                        }
                        json!({"code":if fault==Fault::Reject {0}else{1},"msg":""})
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
        let journal = Journal::new(&folder.path().join("receipts.sqlite3"));
        let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
        let engine = Engine::new(&session, &journal, &identity, &cancel).unwrap();
        let result = if shop {
            engine.privilege_market().await
        } else {
            engine.funds(dry, maximum, &role()).await
        };
        session.close().await;
        (result, server.await.unwrap(), folder)
    }
    #[tokio::test]
    async fn fund_claims_are_bounded_by_saved_limit_and_only_claim_ready_items() {
        for (dry, maximum, expected) in [(false, 5, 2), (false, 1, 1), (true, 5, 0), (false, 0, 0)]
        {
            let (result, commands, folder) = fixture(Fault::None, dry, maximum, false).await;
            assert_ne!(result.kind, Kind::Failed);
            assert_eq!(result.done, expected);
            if !dry && maximum == 1 {
                assert_eq!(result.kind, Kind::Pending);
                assert_eq!(result.remaining_rewards, 1);
            }
            assert_eq!(
                commands.iter().filter(|cmd| **cmd == 24702).count(),
                expected
            );
            if expected == 0 {
                assert!(!folder.path().join("receipts.sqlite3").exists());
            }
        }
        let (result, commands, folder) = fixture(Fault::Unpurchased, false, 5, false).await;
        assert_eq!(result.kind, Kind::Ready);
        assert!(!commands.contains(&24702));
        assert!(!folder.path().join("receipts.sqlite3").exists());
    }
    #[tokio::test]
    async fn unknown_claims_and_period_changes_stop_and_never_replay() {
        for fault in [
            Fault::NoProgress,
            Fault::ChangedPeriod,
            Fault::Partial,
            Fault::Expired,
            Fault::CatalogChanged,
            Fault::Eof,
            Fault::Reject,
        ] {
            let (result, commands, folder) = fixture(fault, false, 5, false).await;
            assert_eq!(result.kind, Kind::Failed);
            let count = match fault {
                Fault::Expired => 0,
                Fault::Partial => 2,
                _ => 1,
            };
            assert_eq!(commands.iter().filter(|cmd| **cmd == 24702).count(), count);
            // The unchanged transcript changes the catalog after the first claim.
            let done = usize::from(matches!(fault, Fault::Partial | Fault::CatalogChanged));
            assert_eq!(result.done, done);
            let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
            assert_eq!(
                Journal::new(&folder.path().join("receipts.sqlite3"))
                    .ensure_clear(&identity, "fund")
                    .is_ok(),
                matches!(
                    fault,
                    Fault::Expired | Fault::CatalogChanged | Fault::Reject
                )
            );
        }
    }
    #[tokio::test]
    async fn privilege_market_is_readonly_even_without_a_preview_setting() {
        let (result, commands, folder) = fixture(Fault::None, false, 5, true).await;
        assert_eq!(result.kind, Kind::Queried);
        assert_eq!(result.done, 0);
        assert_eq!(commands, vec![24502]);
        assert!(!folder.path().join("receipts.sqlite3").exists());
    }
    #[test]
    fn malformed_fund_and_market_rows_are_rejected() {
        for value in [
            json!({}),
            json!({"ids":null}),
            json!({"ids":[{"id":0,"status":1,"show":1}]}),
            json!({"ids":[{"id":1,"status":4,"show":1}]}),
            json!({"ids":[{"id":1,"status":1,"show":1},{"id":1,"status":1,"show":1}]}),
        ] {
            assert!(catalog(value).is_err());
        }
        let valid =
            json!({"id":101,"current_day":6,"group_id":3,"endtime":1793800000u32,"status":1});
        assert!(detail(valid.clone(), 101).is_ok());
        for (key, value) in [
            ("id", json!(102)),
            ("current_day", json!(0)),
            ("group_id", json!(0)),
            ("endtime", json!(0)),
            ("status", json!(4)),
            ("current_day", json!(true)),
        ] {
            let mut bad = valid.clone();
            bad[key] = value;
            assert!(detail(bad, 101).is_err());
        }
        assert!(market(json!({"list":[]})).is_ok());
        for value in [
            json!({}),
            json!({"list":[{"id":1,"status":2,"expire_time":0}]}),
            json!({"list":[{"id":1,"status":0,"expire_time":0},{"id":1,"status":0,"expire_time":0}]}),
        ] {
            assert!(market(value).is_err());
        }
    }
    #[test]
    fn python_fund_and_market_boundaries_match() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../../../../data/fund-fixtures.json")).unwrap();
        for case in cases {
            let accepted = match case["kind"].as_str().unwrap() {
                "catalog" => catalog(case["value"].clone()).is_ok(),
                "detail" => detail(case["value"].clone(), 101).is_ok(),
                "market" => market(case["value"].clone()).is_ok(),
                _ => panic!("unknown fixture"),
            };
            assert_eq!(accepted, case["accepted"] == true, "{case}");
        }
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
        CatalogIds,
        EntryStatus,
        EntryShow,
        FundField(u8),
        UnrelatedEntry,
        CatalogOrder,
        ExpireWait,
        Renewal,
        QueueExpiry,
        SeparateDeadlines,
        SetupDelay,
        FrozenAfterSlowSetup,
        StartupFrozenSlowSetup,
        Prefix,
        Eof,
        CodeUnknown,
        RefusalRole,
        RefusalNative,
        RefusalCatalog,
        Reject,
        SecondNative,
        CancelPreflight,
        CancelSaveFail,
        CancelAfter,
        CancelHandoff,
    }
    fn identity() -> String {
        crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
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
        writes: Vec<u32>,
        rows: Vec<(String, String, String, String, i64)>,
    }
    async fn guarded_fixture(prepared: bool, change: Change) -> GuardRun {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let journal = Journal::new(&path);
        let foreign = crate::spending::identity("original", "gjx", 9, "ns_300").unwrap();
        let mut old = journal
            .reserve(
                &foreign,
                FreeAction::Fund(9),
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
            if started.recv().is_err() {
                return false;
            }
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
            let released = released.recv().is_ok();
            db.execute_batch("COMMIT").unwrap();
            assert!(released, "actual Fund SQLite lock lost its release signal");
            true
        });
        let (queue_ready, wait_queue) = std::sync::mpsc::channel();
        let cancel = CancellationToken::new();
        let remote_cancel = cancel.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            let anchor = std::time::Instant::now();
            let mut changed = false;
            let mut release = Some(release);
            let mut initialized = false;
            let mut signature = None;
            let mut index = 0;
            let mut writes = vec![];
            let mut claimed = vec![];
            let mut details = 0;
            let mut separate_waited = false;
            let mut short_expiry = None;
            let mut last_clock = NOW;
            let mut frozen_clock = (change == Change::StartupFrozenSlowSetup).then_some(NOW);
            let mut actor_queue_reached = false;
            let mut durable_clock_observed = false;
            let mut setup_clock_observed = false;
            let mut expiry_clock_observed = false;
            loop {
                let len = tokio::select! {
                    incoming=stream.read_u32()=>match incoming {Ok(len)=>len,Err(_)=>break},
                    held=&mut noticed,if !changed=>{
                        if held.is_err() {break;}
                        if matches!(change,Change::FrozenClock|Change::FrozenAfterSlowSetup) {
                            frozen_clock=Some(last_clock);
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                        changed=true;let mut push=vec![];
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
                                body.push(99);push.extend(codec::frame(10301,&body).unwrap());
                            },
                            Change::Day=>push.extend(frame(&codec,1199,&json!({"time":NOW+86400}))),
                            Change::ClockBack=>push.extend(frame(&codec,1199,&json!({"time":NOW-20}))),
                            Change::BadClock=>push.extend(codec::frame(1199,&[0]).unwrap()),
                            Change::Cancel|Change::CancelSaveFail=>remote_cancel.cancel(),
                            _=>{}
                        }
                        if !push.is_empty(){stream.write_all(&push).await.unwrap();}
                        let delay=if matches!(change,Change::MovingClock|Change::FrozenClock|Change::FrozenAfterSlowSetup) {
                            std::time::Duration::from_millis(1100)
                        }else if change==Change::ExpireWait {
                            let expiry=short_expiry.expect("expiry pinned by original Fund detail");
                            std::time::Duration::from_secs(u64::from(expiry-NOW))
                                .saturating_sub(anchor.elapsed())
                                +std::time::Duration::from_millis(1050)
                        }else{std::time::Duration::from_millis(80)};
                        tokio::time::sleep(delay).await;
                        if matches!(change,Change::MovingClock|Change::FrozenClock|Change::FrozenAfterSlowSetup) {
                            let next=frozen_clock.unwrap_or_else(||NOW+anchor.elapsed().as_secs() as u32);
                            if change==Change::MovingClock {assert!(next>last_clock);}
                            else {assert_eq!(next,last_clock);}
                            stream.write_all(&frame(&codec,1199,&json!({"time":next}))).await.unwrap();
                            last_clock=next;
                            durable_clock_observed=true;
                        }
                        release.take().unwrap().send(()).unwrap();continue;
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
                    Change::Reject
                        | Change::RefusalRole
                        | Change::RefusalNative
                        | Change::RefusalCatalog
                );
                let value = match command {
                    1199 => {
                        let time =
                            frozen_clock.unwrap_or_else(|| NOW + anchor.elapsed().as_secs() as u32);
                        json!({"time":if changed && change==Change::Day {NOW+86400}
                            else if changed && change==Change::ClockBack {NOW-20}else{time}})
                    }
                    10905 => {
                        assert_eq!(change, Change::QueueExpiry);
                        actor_queue_reached = true;
                        queue_ready.send(()).unwrap();
                        let expiry = short_expiry.expect("original Fund detail pins queue expiry");
                        let delay = std::time::Duration::from_secs(u64::from(expiry - NOW))
                            .saturating_sub(anchor.elapsed())
                            + std::time::Duration::from_millis(1050);
                        tokio::time::sleep(delay).await;
                        json!({"world_lev":70})
                    }
                    24700 => {
                        let mut ids = vec![
                            json!({"id":101,"status":1,"show":1}),
                            json!({"id":102,"status":1,"show":1}),
                        ];
                        if changed {
                            match change {
                                Change::CatalogIds => {
                                    ids.push(json!({"id":103,"status":1,"show":1}))
                                }
                                Change::EntryStatus => ids[0]["status"] = json!(0),
                                Change::EntryShow => ids[0]["show"] = json!(0),
                                Change::UnrelatedEntry => ids[1]["status"] = json!(0),
                                Change::CatalogOrder => ids.reverse(),
                                Change::RefusalCatalog if !writes.is_empty() => {
                                    ids[0]["show"] = json!(0)
                                }
                                _ => {}
                            }
                        }
                        json!({"ids":ids})
                    }
                    24701 => {
                        let id = values["id"].as_u64().unwrap() as u32;
                        assert_eq!(values, json!({"id":id}));
                        details += 1;
                        if changed && change == Change::CancelPreflight {
                            remote_cancel.cancel();
                        }
                        if details == 1
                            && matches!(
                                change,
                                Change::FrozenAfterSlowSetup | Change::StartupFrozenSlowSetup
                            )
                        {
                            tokio::time::sleep(std::time::Duration::from_millis(2300)).await;
                            let next = frozen_clock
                                .unwrap_or_else(|| NOW + anchor.elapsed().as_secs() as u32);
                            if change == Change::StartupFrozenSlowSetup {
                                assert_eq!(next, last_clock);
                            } else {
                                assert!(next > last_clock);
                            }
                            stream
                                .write_all(&frame(&codec, 1199, &json!({"time":next})))
                                .await
                                .unwrap();
                            last_clock = next;
                            setup_clock_observed = true;
                        }
                        if id == 101
                            && short_expiry.is_none()
                            && matches!(
                                change,
                                Change::ExpireWait
                                    | Change::QueueExpiry
                                    | Change::SeparateDeadlines
                                    | Change::SetupDelay
                            )
                        {
                            if change == Change::SetupDelay {
                                tokio::time::sleep(std::time::Duration::from_millis(2300)).await;
                                setup_clock_observed = true;
                            }
                            let next = NOW + anchor.elapsed().as_secs() as u32;
                            if change == Change::SetupDelay {
                                assert!(next > last_clock);
                            }
                            stream
                                .write_all(&frame(&codec, 1199, &json!({"time":next})))
                                .await
                                .unwrap();
                            last_clock = next;
                            expiry_clock_observed = true;
                            short_expiry = Some(next + 2);
                        }
                        if change == Change::SeparateDeadlines
                            && !writes.is_empty()
                            && !separate_waited
                        {
                            separate_waited = true;
                            let expiry = short_expiry.expect("first Fund expiry is immutable");
                            let delay = std::time::Duration::from_secs(u64::from(expiry - NOW))
                                .saturating_sub(anchor.elapsed())
                                + std::time::Duration::from_millis(1050);
                            tokio::time::sleep(delay).await;
                            assert!(NOW + anchor.elapsed().as_secs() as u32 >= expiry);
                        }
                        let expiry = if id == 101 {
                            short_expiry.unwrap_or(NOW + 100_000)
                        } else {
                            NOW + 100_000
                        };
                        let mut value = json!({"id":id,"current_day":6,"group_id":3,"endtime":expiry,
                            "status":if claimed.contains(&id) {2}else{1}});
                        if changed && id == 101 {
                            match change {
                                Change::FundField(field) => {
                                    let key =
                                        ["id", "current_day", "group_id", "endtime", "status"]
                                            [usize::from(field)];
                                    value[key] = json!(if field == 4 {
                                        0
                                    } else {
                                        value[key].as_u64().unwrap() + 1
                                    });
                                }
                                Change::Renewal => value["endtime"] = json!(NOW + 200_000),
                                Change::RefusalNative if !writes.is_empty() => {
                                    value["group_id"] = json!(4)
                                }
                                _ => {}
                            }
                        }
                        if change == Change::SecondNative && id == 102 && details >= 5 {
                            value["group_id"] = json!(4);
                        }
                        value
                    }
                    24702 => {
                        let id = values["id"].as_u64().unwrap() as u32;
                        assert_eq!(values, json!({"id":id}));
                        writes.push(id);
                        if change == Change::Eof {
                            break;
                        }
                        if change == Change::CancelAfter {
                            remote_cancel.cancel();
                            break;
                        }
                        if !refusal {
                            claimed.push(id);
                        }
                        if change == Change::RefusalRole {
                            let mut data = role_data(&codec);
                            data["rid"] = json!(8);
                            stream
                                .write_all(&frame(&codec, 10301, &data))
                                .await
                                .unwrap();
                        }
                        json!({"code":if refusal {0}else if change==Change::CodeUnknown {2}else{1},"msg":""})
                    }
                    _ => panic!("unexpected fund command {command}"),
                };
                let mut body =
                    codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
                        .unwrap();
                if changed
                    && command == 24701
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
                if command == 24702 && change == Change::Prefix {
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
                    last_clock = value["time"].as_u64().unwrap() as u32;
                }
            }
            (
                writes,
                short_expiry,
                actor_queue_reached,
                separate_waited,
                durable_clock_observed,
                setup_clock_observed,
                expiry_clock_observed,
            )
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
            if matches!(change, Change::QueueExpiry | Change::CancelHandoff) {
                HANDOFF_BOUNDARY.with(|slot| {
                    *slot.borrow_mut() = Some(Box::new(move || {
                        if change == Change::CancelHandoff {
                            queued_cancel.cancel();
                            return;
                        }
                        tokio::runtime::Handle::current().spawn(async move {
                            queued_session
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
                                .await
                                .unwrap();
                        });
                        wait_queue.recv().unwrap();
                    }))
                });
            }
            let result = tokio::runtime::Handle::current().block_on(async {
                Engine::new(&connection, &run_journal, &identity(), &run_cancel)
                    .unwrap()
                    .funds(false, 5, &role())
                    .await
            });
            DURABLE_BOUNDARY.with(|slot| *slot.borrow_mut() = None);
            HANDOFF_BOUNDARY.with(|slot| *slot.borrow_mut() = None);
            result
        })
        .await
        .unwrap();
        session.close().await;
        let lock_reached = lock.join().unwrap_or_else(|cause| {
            panic!("Fund {change:?} prepared={prepared} lock thread failed: {cause:?}; kind={:?}; detail={}; evidence={:?}",
                result.kind,result.detail,result.evidence)
        });
        let (writes, short_expiry, actor_queue_reached, separate_waited,
            durable_clock_observed, setup_clock_observed, expiry_clock_observed) = server.await.unwrap_or_else(|cause| {
            panic!("Fund {change:?} prepared={prepared} native server failed: {cause}; kind={:?}; detail={}; evidence={:?}",
                result.kind,result.detail,result.evidence)
        });
        assert_eq!(
            durable_clock_observed,
            matches!(
                change,
                Change::MovingClock | Change::FrozenClock | Change::FrozenAfterSlowSetup
            )
        );
        assert_eq!(
            setup_clock_observed,
            matches!(
                change,
                Change::SetupDelay | Change::FrozenAfterSlowSetup | Change::StartupFrozenSlowSetup
            )
        );
        assert_eq!(
            expiry_clock_observed,
            matches!(
                change,
                Change::ExpireWait
                    | Change::QueueExpiry
                    | Change::SeparateDeadlines
                    | Change::SetupDelay
            )
        );
        if change == Change::QueueExpiry {
            assert!(actor_queue_reached,
                "Fund queue-expiry never occupied its actual actor; kind={:?}; detail={}; evidence={:?}",
                result.kind,result.detail,result.evidence);
        }
        if change == Change::SeparateDeadlines {
            assert!(
                separate_waited,
                "Fund second-action control never crossed the first expiry; detail={}",
                result.detail
            );
        }
        if change == Change::StartupFrozenSlowSetup {
            assert!(
                !lock_reached,
                "startup-frozen diagnostic must fail before its SQL hook"
            );
            eprintln!("startup-frozen diagnostic: change={change:?}; prepared={prepared}; actualSqliteWait={lock_reached}; kind={:?}; detail={}; evidence={:?}",
                result.kind,result.detail,result.evidence);
        } else {
            assert!(lock_reached,
                "Fund {change:?} prepared={prepared} never reached its real SQLite wait; kind={:?}; detail={}; evidence={:?}",
                result.kind,result.detail,result.evidence);
        }
        assert_eq!(foreign_rows(&path), original);
        let rows = receipt_rows(&path, true);
        for row in &rows {
            let before: Value = serde_json::from_str(&row.1).unwrap();
            let id = before["id"].as_u64().unwrap() as u32;
            assert!([101, 102].contains(&id));
            let expiry = if id == 101 {
                short_expiry.unwrap_or(NOW + 100_000)
            } else {
                NOW + 100_000
            };
            assert_eq!(
                before,
                json!({"id":id,"current_day":6,"group_id":3,"endtime":expiry,"status":1})
            );
            assert_eq!(row.3, format!("group-3-day-6-ends-{expiry}"));
            assert_eq!(row.4, crate::spending::server_day(NOW.into()).unwrap());
        }
        GuardRun {
            result,
            writes,
            rows,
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
        assert!(run.writes.is_empty(), "{change:?}: {:?}", run.writes);
        assert_eq!(run.rows.len(), 1);
        assert_eq!(
            run.rows[0].0, "not_sent",
            "{change:?}: {}",
            run.result.detail
        );
        assert!(run
            .result
            .evidence
            .iter()
            .any(|row| row["notSent"] == true && row["attempted"] == false));
    }
    #[tokio::test]
    async fn actual_sqlite_fund_waits_pin_selected_role_day_catalog_and_details() {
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
                Change::CatalogIds,
                Change::EntryStatus,
                Change::EntryShow,
                Change::Renewal,
            ] {
                unsent(guarded_fixture(prepared, change).await, change);
            }
            for field in 0..5 {
                unsent(
                    guarded_fixture(prepared, Change::FundField(field)).await,
                    Change::FundField(field),
                );
            }
            for change in [Change::Stable, Change::UnrelatedEntry, Change::CatalogOrder] {
                let run = guarded_fixture(prepared, change).await;
                assert_eq!(
                    run.result.kind,
                    Kind::Completed,
                    "{change:?}: {}",
                    run.result.detail
                );
                assert_eq!(run.writes, vec![101, 102]);
                assert_eq!(run.result.done, 2);
                assert!(run.rows.iter().all(|row| row.0 == "confirmed"));
            }
        }
    }
    #[tokio::test]
    async fn fund_expiry_is_absolute_at_both_sql_waits_and_queued_actor_handoff() {
        for prepared in [false, true] {
            unsent(
                guarded_fixture(prepared, Change::ExpireWait).await,
                Change::ExpireWait,
            );
        }
        unsent(
            guarded_fixture(true, Change::QueueExpiry).await,
            Change::QueueExpiry,
        );
        let run = guarded_fixture(true, Change::SeparateDeadlines).await;
        assert_eq!(run.result.kind, Kind::Completed, "{}", run.result.detail);
        assert_eq!(run.writes, vec![101, 102]);
        assert_eq!(run.result.done, 2);
    }
    #[tokio::test]
    async fn fund_slow_setup_pins_expiry_and_freezes_only_at_the_real_durable_boundary() {
        for prepared in [false, true] {
            let run = guarded_fixture(prepared, Change::SetupDelay).await;
            assert_eq!(run.result.kind, Kind::Completed, "{}", run.result.detail);
            assert_eq!(run.writes, vec![101, 102]);
            assert_eq!(run.result.done, 2);
            let first: Value = run
                .rows
                .iter()
                .map(|row| serde_json::from_str::<Value>(&row.1).unwrap())
                .find(|before| before["id"] == 101)
                .unwrap();
            assert!(first["endtime"].as_u64().unwrap() > u64::from(NOW + 2));
            assert!(run.rows.iter().all(|row| row.0 == "confirmed"));
            unsent(
                guarded_fixture(prepared, Change::FrozenAfterSlowSetup).await,
                Change::FrozenAfterSlowSetup,
            );
        }
        let original_fault = guarded_fixture(true, Change::StartupFrozenSlowSetup).await;
        assert_eq!(original_fault.result.kind, Kind::Failed);
        assert_eq!(
            original_fault.result.detail,
            crate::transport::Cause::ScopeChanged.to_string()
        );
        assert!(original_fault.writes.is_empty());
        assert!(original_fault.rows.is_empty());
    }
    #[tokio::test]
    async fn fund_unknown_no_id_refusals_partial_and_cancel_save_faults_preserve_originals() {
        for change in [
            Change::Prefix,
            Change::Eof,
            Change::CodeUnknown,
            Change::RefusalRole,
            Change::CancelAfter,
            Change::RefusalNative,
            Change::RefusalCatalog,
        ] {
            let run = guarded_fixture(true, change).await;
            assert_eq!(run.result.kind, Kind::Failed);
            assert_eq!(run.writes, vec![101]);
            assert_eq!(
                run.rows[0].0, "attempted",
                "{change:?}: {}",
                run.result.detail
            );
        }
        let reject = guarded_fixture(true, Change::Reject).await;
        assert_eq!(reject.writes, vec![101]);
        assert_eq!(reject.rows[0].0, "rejected");
        let partial = guarded_fixture(true, Change::SecondNative).await;
        assert_eq!(partial.result.done, 1);
        assert_eq!(partial.writes, vec![101]);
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
            guarded_fixture(true, Change::CancelPreflight).await,
            Change::CancelPreflight,
        );
        unsent(
            guarded_fixture(true, Change::CancelHandoff).await,
            Change::CancelHandoff,
        );
        let abort = guarded_fixture(true, Change::CancelSaveFail).await;
        assert_eq!(abort.result.kind, Kind::Failed);
        assert!(abort.writes.is_empty());
        assert_eq!(abort.rows[0].0, "attempted");
        assert!(abort.result.detail.contains("保存失败"));
        let moving = guarded_fixture(true, Change::MovingClock).await;
        assert_eq!(
            moving.result.kind,
            Kind::Completed,
            "{}",
            moving.result.detail
        );
        unsent(
            guarded_fixture(true, Change::FrozenClock).await,
            Change::FrozenClock,
        );
    }
    #[tokio::test]
    async fn fund_crashes_cancel_and_invalid_options_do_not_read_or_reset_receipts() {
        for prepared in [false, true] {
            for next_day in [false, true] {
                let folder = tempfile::tempdir().unwrap();
                let path = folder.path().join("receipts.sqlite3");
                let journal = Journal::new(&path);
                let old_time = NOW - if next_day { 86400 } else { 0 };
                let mut permit = journal
                    .reserve(
                        &identity(),
                        FreeAction::Fund(101),
                        "original-cycle",
                        old_time.into(),
                        &json!({"original":true}),
                    )
                    .unwrap();
                if prepared {
                    permit.prepare_send(old_time.into()).unwrap();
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
                    .funds(false, 5, &role())
                    .await;
                assert_eq!(result.kind, Kind::Failed);
                session.close().await;
                assert_eq!(server.await.unwrap(), crate::transport::PREAMBLE);
                assert_eq!(receipt_rows(&path, true), before);
            }
        }
        for cancelled in [false, true] {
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
            if cancelled {
                cancel.cancel();
            }
            let result = Engine::new(&session, &Journal::new(&path), &identity(), &cancel)
                .unwrap()
                .funds(false, if cancelled { 5 } else { 51 }, &role())
                .await;
            assert_eq!(result.kind, Kind::Failed);
            session.close().await;
            assert_eq!(server.await.unwrap(), crate::transport::PREAMBLE);
            assert!(!path.exists());
        }
    }
}
