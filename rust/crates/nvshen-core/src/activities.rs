//! Current activity discovery, with no claims, matching, purchases or detail-route guesses.
pub mod details;
pub mod discovery;
use crate::{
    codec::Codec,
    cycle_groups::{classify_cadence, Cadence},
    login::gateway::Role,
    run_scope::{Constraints, NativeTime, RunScope},
    transport::{Effect, RequestSpec, Session},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub role: Role,
    pub generation: u64,
    pub epoch: u64,
    pub server_time: u32,
    pub observed_at: String,
    pub activities: Vec<Activity>,
    pub cadence_by_bid: BTreeMap<u32, Cadence>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discovery: Option<discovery::Report>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discovery_error: Option<String>,
    #[serde(skip)]
    discovery_catalog: discovery::Catalog,
    #[serde(skip)]
    cadence_rows: Vec<(u32, u32, u32)>,
    #[serde(skip)]
    cadence_time: u32,
    #[serde(skip)]
    scope: RunScope,
}

impl Snapshot {
    /// Record a fresh, successfully validated observation under the pinned role's channel.
    pub fn record_discovery(
        mut self,
        app_data: &std::path::Path,
        legacy_source: Option<&std::path::Path>,
        channel: crate::login::Channel,
    ) -> Self {
        let recorded = discovery::record(
            app_data,
            legacy_source,
            channel,
            &self.role,
            self.server_time,
            &self.discovery_catalog,
        );
        match recorded {
            Ok(report) => self.discovery = Some(report),
            Err(error) => self.discovery_error = Some(error),
        }
        self
    }

    pub fn with_saved_cadence(mut self, store: &crate::settings::Store) -> Self {
        match store.activity_cadence_override() {
            Ok(None) => {}
            Ok(Some(cadence)) => {
                self.cadence_by_bid =
                    cadence_map(&cadence, self.cadence_time, &self.cadence_rows).unwrap_or_default();
            }
            Err(_) => self.cadence_by_bid.clear(),
        }
        self
    }
}

fn cadence_map(
    data: &Value,
    at: u32,
    rows: &[(u32, u32, u32)],
) -> Result<BTreeMap<u32, Cadence>, String> {
    Ok(classify_cadence(data, at, rows.iter().copied())?.into_iter().collect())
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub bid: u32,
    pub camp_id: u32,
    pub panel_type: u8,
    pub cli_type: u32,
    pub title: String,
    pub subtitle: String,
    pub rule: String,
    pub time_label: String,
    pub reward_title: String,
    pub ends_at: Option<u32>,
    pub remaining_seconds: u32,
    pub claimable: u8,
    pub detail_route: details::Route,
}

#[derive(Deserialize)]
struct Directory {
    holiday_list: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    bid: u32,
    camp_id: u32,
    panel_type: u8,
    cli_type: u32,
    title: String,
    title2: String,
    rule_str: String,
    time_str: String,
    #[serde(default)]
    reward_title: String,
    remain_sec: u32,
}
#[derive(Deserialize)]
struct Ends {
    status: Vec<End>,
}
#[derive(Deserialize)]
struct End {
    bid: u32,
    code: u8,
    end_time: u32,
}
#[derive(Deserialize)]
struct Rewards {
    holiday_list: Vec<Reward>,
}
#[derive(Deserialize)]
struct Reward {
    bid: u32,
    can_get_num: u8,
}

pub(crate) struct Cache {
    pub snapshot: Snapshot,
    stored: Instant,
}
impl Cache {
    pub fn new(snapshot: Snapshot) -> Self {
        Self {
            snapshot,
            stored: Instant::now(),
        }
    }
    pub fn current(&self, generation: u64, role: &Role, epoch: u64) -> bool {
        let elapsed = self.stored.elapsed().as_secs();
        let now = u64::from(self.snapshot.server_time).saturating_add(elapsed);
        self.snapshot.generation == generation
            && self.snapshot.role == *role
            && self.snapshot.epoch == epoch
            && elapsed < 120
            && crate::spending::server_day(now as i64).ok()
                == crate::spending::server_day(self.snapshot.server_time.into()).ok()
            && !self.snapshot.activities.iter().any(|row| {
                row.ends_at.is_some_and(|end| u64::from(end) <= now)
                    || (row.ends_at.is_none()
                        && row.remaining_seconds > 0
                        && u64::from(row.remaining_seconds) <= elapsed)
            })
    }
    pub fn server_now(&self) -> u32 {
        self.snapshot
            .server_time
            .saturating_add(self.stored.elapsed().as_secs() as u32)
    }
}

fn unique(ids: impl Iterator<Item = u32>) -> Result<HashSet<u32>, String> {
    let mut seen = HashSet::new();
    for id in ids {
        if id == 0 || !seen.insert(id) {
            return Err("活动身份无效或重复，未应用部分目录".into());
        }
    }
    Ok(seen)
}
pub(crate) fn plain(text: &str) -> String {
    scraper::Html::parse_fragment(text)
        .root_element()
        .text()
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}
async fn request(
    session: &Session,
    codec: &Codec,
    command: u16,
    values: Value,
    cancel: &CancellationToken,
) -> Result<Value, String> {
    let packet = session
        .request(
            codec,
            RequestSpec {
                command,
                expected: command,
                effect: Effect::ReadOnly,
                timeout: Duration::from_secs(6),
            },
            &values,
            cancel,
        )
        .await
        .map_err(|e| {
            format!(
                "{}读取失败：{e}",
                match command {
                    1199 => "活动服务时间",
                    16601 => "活动目录",
                    16605 => "活动结束时间",
                    16602 => "活动可领数量",
                    _ => "活动数据",
                }
            )
        })?;
    if !packet.tail.is_empty() {
        return Err("活动回包结构已变化，请更新后读取".into());
    }
    packet.data.ok_or("活动回包不完整".into())
}
async fn clock(session: &Session, cancel: &CancellationToken) -> Result<u32, String> {
    let observation = session
        .observe_clock(cancel)
        .await
        .map_err(|cause| format!("活动服务时间读取失败：{cause}"))?;
    let time = observation
        .server_time(session)
        .map_err(|cause| cause.to_string())?;
    u32::try_from(time).map_err(|_| "活动服务端时间未确认".into())
}

async fn publication_time(
    session: &Session,
    scope: &RunScope,
    constraints: &Constraints,
    cancel: &CancellationToken,
) -> Result<u32, String> {
    let observation = session
        .observe_clock(cancel)
        .await
        .map_err(|cause| format!("活动结果时间核验失败：{cause}"))?;
    #[cfg(test)]
    let observation = {
        let mut observation = observation;
        tests::publication_boundary(&mut observation);
        observation
    };
    checked_time(session, scope, constraints, &observation, cancel).await
}

async fn checked_time(
    session: &Session,
    scope: &RunScope,
    constraints: &Constraints,
    observation: &NativeTime,
    cancel: &CancellationToken,
) -> Result<u32, String> {
    let checked = scope
        .prepare(session, constraints, cancel)
        .await
        .map_err(|cause| format!("活动结果角色、日期或批次已变化：{cause}"))?;
    let now = checked
        .publication_time(session, observation, cancel)
        .map_err(|cause| cause.to_string())?;
    if cancel.is_cancelled()
        || !session.is_connected()
        || crate::spending::server_day(now).map_err(|cause| cause.to_string())?
            != checked.service_day()
    {
        return Err("活动结果在返回前已跨日、取消或断线".into());
    }
    u32::try_from(now).map_err(|_| "活动服务端时间未确认".into())
}

struct CountdownOrigin {
    server_time: u32,
    at: Instant,
}

impl CountdownOrigin {
    fn new(server_time: u32) -> Self {
        Self {
            server_time,
            at: Instant::now(),
        }
    }

    fn expiry(&self, seconds: u32) -> Result<u32, String> {
        self.server_time
            .checked_add(seconds)
            .ok_or("活动倒计时超出范围".into())
    }

    fn deadline(&self, expiry: u32) -> Result<Instant, String> {
        let seconds = expiry
            .checked_sub(self.server_time)
            .filter(|seconds| *seconds > 0)
            .ok_or("活动已到结束时间")?;
        self.at
            .checked_add(Duration::from_secs(u64::from(seconds)))
            .ok_or("活动倒计时超出范围".into())
    }

    fn remaining(&self, original: u32, expiry: u32, now: u32) -> Result<u32, String> {
        if Instant::now() >= self.deadline(expiry)? || now >= expiry {
            return Err("活动在读取期间已到结束时间".into());
        }
        let elapsed = self.at.elapsed();
        let elapsed = elapsed
            .as_secs()
            .saturating_add(u64::from(elapsed.subsec_nanos() > 0));
        let elapsed = u32::try_from(elapsed).unwrap_or(u32::MAX);
        Ok(original.saturating_sub(elapsed).min(expiry - now))
    }
}

fn merge(
    entries: Vec<Entry>,
    ends: HashMap<u32, End>,
    rewards: Vec<Reward>,
) -> Result<Vec<Activity>, String> {
    let ids = unique(entries.iter().map(|r| r.bid))?;
    unique(rewards.iter().map(|r| r.bid))?;
    if ends.keys().copied().collect::<HashSet<_>>() != ids
        || rewards
            .iter()
            .any(|r| r.can_get_num > 0 && !ids.contains(&r.bid))
    {
        return Err("活动目录、结束时间或可领列表不一致，请重新发现".into());
    }
    let rewards: HashMap<_, _> = rewards
        .into_iter()
        .map(|r| (r.bid, r.can_get_num))
        .collect();
    entries
        .into_iter()
        .map(|row| {
            let title = plain(&row.title);
            if title.is_empty() {
                return Err("活动名称为空，未应用部分目录".into());
            }
            let end = &ends[&row.bid];
            let _code = end.code; // Native status codes do not distinguish permanent activities.
            let mut activity = Activity {
                bid: row.bid,
                camp_id: row.camp_id,
                panel_type: row.panel_type,
                cli_type: row.cli_type,
                title,
                subtitle: plain(&row.title2),
                rule: plain(&row.rule_str),
                time_label: plain(&row.time_str),
                reward_title: plain(&row.reward_title),
                ends_at: (end.end_time > 0).then_some(end.end_time),
                remaining_seconds: row.remain_sec,
                claimable: rewards.get(&row.bid).copied().unwrap_or(0),
                detail_route: details::Route::Unavailable,
            };
            activity.detail_route = details::route(&activity);
            Ok(activity)
        })
        .collect()
}

pub(crate) async fn snapshot(
    session: &Session,
    role: Role,
    generation: u64,
    cancel: &CancellationToken,
) -> Result<Snapshot, String> {
    let codec = Codec::new(crate::PROTOCOL).map_err(|_| "协议目录不可用")?;
    let started = clock(session, cancel).await?;
    let epoch = session.activity_epoch();
    let scope = RunScope::new(session, &role, i64::from(started))?;
    let mut constraints = Constraints::role_day();
    constraints.pin_catalog(epoch)?;
    scope
        .prepare(session, &constraints, cancel)
        .await
        .map_err(|cause| cause.to_string())?;
    // Use the query's earlier origin so a delayed reply cannot extend a native countdown.
    let directory_origin = CountdownOrigin::new(started);
    let directory: Directory =
        serde_json::from_value(request(session, &codec, 16601, json!({}), cancel).await?)
            .map_err(|_| "活动目录结构不完整")?;
    if directory.holiday_list.len() > 5000 {
        return Err("活动目录超出读取上限".into());
    }
    unique(directory.holiday_list.iter().map(|r| r.bid))?;
    let mut ends = HashMap::new();
    for batch in directory.holiday_list.chunks(20) {
        let values =
            json!({"bid_list":batch.iter().map(|r|json!({"bid":r.bid})).collect::<Vec<_>>()});
        let reply: Ends =
            serde_json::from_value(request(session, &codec, 16605, values, cancel).await?)
                .map_err(|_| "活动结束时间不完整")?;
        let received = unique(reply.status.iter().map(|r| r.bid))?;
        if received != batch.iter().map(|r| r.bid).collect() {
            return Err("活动结束时间缺项，未猜测常驻状态".into());
        }
        ends.extend(reply.status.into_iter().map(|r| (r.bid, r)));
    }
    let rewards: Rewards =
        serde_json::from_value(request(session, &codec, 16602, json!({}), cancel).await?)
            .map_err(|_| "活动可领数量不完整")?;
    // The local diff uses native values, not display text or adjusted countdowns.
    let discovery_catalog = directory
        .holiday_list
        .iter()
        .map(|row| (row, &ends[&row.bid]))
        .map(|(row, end)| (row.bid, discovery::Row::new(row, end)))
        .collect();
    let mut activities = merge(directory.holiday_list, ends, rewards.holiday_list)?;
    // Keep the catalog's original countdown and native end, before adjusting for elapsed time.
    let cadence_rows: Vec<_> = activities
        .iter()
        .map(|row| (row.bid, row.remaining_seconds, row.ends_at.unwrap_or(0)))
        .collect();
    let cadence = serde_json::from_str(include_str!("cycle_groups_cadence.json"))
        .map_err(|_| "活动周期配置不可用")?;
    let cadence_by_bid = cadence_map(&cadence, started, &cadence_rows)?;
    for row in &mut activities {
        if row.remaining_seconds > 0 {
            let relative = directory_origin.expiry(row.remaining_seconds)?;
            row.ends_at = Some(
                row.ends_at
                    .map_or(relative, |absolute| absolute.min(relative)),
            );
        }
        if let Some(expiry) = row.ends_at {
            constraints.bound_absolute_expiry(expiry)?;
            constraints.bound_deadline(tokio::time::Instant::from_std(
                directory_origin.deadline(expiry)?,
            ));
        }
    }
    #[cfg(test)]
    tests::catalog_boundary(&scope);
    let server_time = publication_time(session, &scope, &constraints, cancel).await?;
    if started > server_time
        || crate::spending::server_day(started.into()).map_err(|e| e.to_string())?
            != crate::spending::server_day(server_time.into()).map_err(|e| e.to_string())?
        || epoch != session.activity_epoch()
        || cancel.is_cancelled()
        || !session.is_connected()
    {
        return Err("活动目录、服务日期或连接在读取中变化，未应用混合快照".into());
    }
    for row in &mut activities {
        if let Some(expiry) = row.ends_at {
            if row.remaining_seconds > 0 {
                row.remaining_seconds =
                    directory_origin.remaining(row.remaining_seconds, expiry, server_time)?;
                if row.remaining_seconds == 0 {
                    return Err("活动目录倒计时已不足一秒，请重新发现".into());
                }
            } else if server_time >= expiry
                || Instant::now() >= directory_origin.deadline(expiry)?
            {
                return Err("活动在读取期间已到结束时间".into());
            }
        }
    }
    Ok(Snapshot {
        role,
        generation,
        epoch,
        server_time,
        observed_at: chrono::Utc::now().to_rfc3339(),
        activities,
        cadence_by_bid,
        discovery: None,
        discovery_error: None,
        discovery_catalog,
        cadence_rows,
        cadence_time: started,
        scope,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    type PublicationHook = Box<dyn FnOnce(&mut crate::run_scope::NativeTime) + Send>;
    type CatalogHook = Box<dyn FnOnce(&RunScope) + Send>;
    std::thread_local! {
        static PUBLICATION_HOOK: std::cell::RefCell<Option<PublicationHook>> =
            const { std::cell::RefCell::new(None) };
        static CATALOG_HOOK: std::cell::RefCell<Option<CatalogHook>> =
            const { std::cell::RefCell::new(None) };
    }
    pub(super) fn set_publication_hook(hook: Option<PublicationHook>) {
        PUBLICATION_HOOK.with(|slot| *slot.borrow_mut() = hook);
    }
    pub(super) fn publication_boundary(observation: &mut crate::run_scope::NativeTime) {
        let hook = PUBLICATION_HOOK.with(|slot| slot.borrow_mut().take());
        if let Some(hook) = hook {
            hook(observation);
        }
    }
    pub(super) fn set_catalog_hook(hook: Option<CatalogHook>) {
        CATALOG_HOOK.with(|slot| *slot.borrow_mut() = hook);
    }
    pub(super) fn catalog_boundary(scope: &RunScope) {
        let hook = CATALOG_HOOK.with(|slot| slot.borrow_mut().take());
        if let Some(hook) = hook {
            hook(scope);
        }
    }
    pub(super) fn role_value(codec: &Codec, rid: u32) -> Value {
        let mut value: Value = codec.schema.recv["10301"]
            .iter()
            .map(|field| {
                (
                    field.name.clone(),
                    match field.kind.as_str() {
                        "string" => json!(""),
                        "array" => json!([]),
                        _ => json!(0),
                    },
                )
            })
            .collect();
        value["rid"] = json!(rid);
        value["srv_id"] = json!("ns_300");
        value["name"] = json!("Fixture");
        value["lev"] = json!(1);
        value
    }
    fn frame(codec: &Codec, command: u16, value: &Value) -> Vec<u8> {
        crate::codec::frame(
            command,
            &crate::codec::encode_fields(&codec.schema.recv[&command.to_string()], value, 0)
                .unwrap(),
        )
        .unwrap()
    }
    #[derive(Clone, Copy)]
    enum LateState {
        None,
        Role,
        BadClock,
        ClockBack,
        Eof,
        ShortAbsolute,
    }
    fn entry(id: u32) -> Entry {
        Entry {
            bid: id,
            camp_id: 1,
            panel_type: 1,
            cli_type: 1,
            title: "<b>Fixture &amp; Test</b>".into(),
            title2: String::new(),
            rule_str: String::new(),
            time_str: String::new(),
            reward_title: String::new(),
            remain_sec: 0,
        }
    }
    fn end(id: u32) -> End {
        End {
            bid: id,
            code: 1,
            end_time: 0,
        }
    }
    #[test]
    fn zero_end_time_is_not_relabelled_permanent_and_titles_are_plain_text() {
        let rows = merge(vec![entry(1)], [(1, end(1))].into(), vec![]).unwrap();
        assert_eq!(rows[0].title, "Fixture & Test");
        assert_eq!(rows[0].ends_at, None);
        assert_eq!(rows[0].claimable, 0);
    }
    #[test]
    fn cadence_uses_overrides_and_original_end_oracle_for_all_five_groups() {
        let source = json!({
            "per_bid":{"1":{"period_days":1}, "4":{"period_days":7}},
            "buckets":{"biweekly":{"bids":[2],"period_days":14}}
        });
        let rows = [
            (1, 100, 1000), (2, 100, 2000), (3, 100, 1000), (4, 0, 0),
            (5, 1_209_700, 1_210_000), (993107, 0, 0),
        ];
        let classified = cadence_map(&source, 500, &rows).unwrap();
        assert_eq!(classified, BTreeMap::from([
            (1, Cadence::Daily), (2, Cadence::Biweekly), (3, Cadence::Weekly),
            (4, Cadence::Permanent), (5, Cadence::Other), (993107, Cadence::Weekly),
        ]));
    }
    #[test]
    fn incomplete_conflicting_or_unknown_claimable_lists_do_not_form_a_snapshot() {
        assert!(merge(vec![entry(1)], HashMap::new(), vec![]).is_err());
        assert!(merge(vec![entry(1), entry(1)], [(1, end(1))].into(), vec![]).is_err());
        assert!(merge(
            vec![entry(1)],
            [(1, end(1))].into(),
            vec![Reward {
                bid: 2,
                can_get_num: 1
            }]
        )
        .is_err());
        assert!(merge(
            vec![entry(1)],
            [(1, end(1))].into(),
            vec![
                Reward {
                    bid: 1,
                    can_get_num: 1
                },
                Reward {
                    bid: 1,
                    can_get_num: 0
                }
            ]
        )
        .is_err());
        assert!(merge(vec![], HashMap::new(), vec![]).is_ok());
        assert!(merge(
            vec![entry(1)],
            [(1, end(1))].into(),
            vec![Reward {
                bid: 2,
                can_get_num: 0
            }]
        )
        .is_ok());
    }
    #[test]
    fn cache_cannot_cross_role_connection_epoch_or_expiry() {
        let role = Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 1,
        };
        let mut cache = Cache::new(Snapshot {
            role: role.clone(),
            generation: 1,
            epoch: 2,
            server_time: 1793621877,
            observed_at: String::new(),
            activities: vec![],
            cadence_by_bid: BTreeMap::new(),
            discovery: None,
            discovery_error: None,
            discovery_catalog: BTreeMap::new(),
            cadence_rows: vec![],
            cadence_time: 1793621877,
            scope: RunScope::synthetic(&role, 1793621877, crate::assets::SessionNonce::generate())
                .unwrap(),
        });
        assert!(cache.current(1, &role, 2));
        assert!(!cache.current(2, &role, 2));
        assert!(!cache.current(1, &role, 3));
        let mut other = role.clone();
        other.server_id = "ns_301".into();
        assert!(!cache.current(1, &other, 2));
        cache.stored = Instant::now() - Duration::from_secs(121);
        assert!(!cache.current(1, &role, 2));
        cache.stored = Instant::now() - Duration::from_secs(5);
        cache.snapshot.activities = merge(
            vec![entry(1)],
            [(
                1,
                End {
                    bid: 1,
                    code: 1,
                    end_time: 1793621880,
                },
            )]
            .into(),
            vec![],
        )
        .unwrap();
        assert!(!cache.current(1, &role, 2));
        cache.snapshot.activities.clear();
        cache.snapshot.server_time = (1793621877u32 + 28800) / 86400 * 86400 + 86400 - 28800 - 1;
        cache.stored = Instant::now() - Duration::from_secs(2);
        assert!(!cache.current(1, &role, 2));
    }

    async fn fixture(
        count: u32,
        invalidate: bool,
        missing_end: bool,
        cross_day: bool,
    ) -> (Result<Snapshot, String>, Vec<u16>) {
        fixture_options(
            count,
            invalidate,
            missing_end,
            cross_day,
            LateState::None,
            Duration::ZERO,
        )
        .await
    }
    async fn fixture_options(
        count: u32,
        invalidate: bool,
        missing_end: bool,
        cross_day: bool,
        late: LateState,
        delay: Duration,
    ) -> (Result<Snapshot, String>, Vec<u16>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            let mut commands = Vec::new();
            let mut clocks = 0;
            while let Ok(len) = stream.read_u32().await {
                let mut body = vec![0; len as usize];
                stream.read_exact(&mut body).await.unwrap();
                let command = u16::from_be_bytes([body[0], body[1]]);
                if command == 1197 {
                    continue;
                }
                commands.push(command);
                let value = match command {
                    1199 => {
                        clocks += 1;
                        json!({"time":1793621877u32+if clocks==2 && cross_day {86400}else{0}})
                    }
                    16601 => {
                        json!({"holiday_list":(1..=count).map(|bid|json!({"bid":bid,"title":format!("Fixture {bid}"),"camp_id":1,"remain_sec":100})).collect::<Vec<_>>()})
                    }
                    16605 => {
                        let mut position = 0;
                        let query = crate::codec::decode_fields(
                            &codec.schema.send[&command.to_string()],
                            &body[2..],
                            &mut position,
                            0,
                        )
                        .unwrap();
                        assert_eq!(position, body.len() - 2);
                        let ids = query["bid_list"].as_array().unwrap();
                        assert!(ids.len() <= 20);
                        json!({"status":ids.iter().filter(|row| !(missing_end && row["bid"]==1)).map(|row|json!({"bid":row["bid"],"code":1,"end_time":if matches!(late,LateState::ShortAbsolute){1793621887u32}else{1793708277u32}})).collect::<Vec<_>>()})
                    }
                    16602 => {
                        json!({"holiday_list":if count>0 {vec![json!({"bid":1,"can_get_num":2})]} else {vec![]}})
                    }
                    _ => panic!("unexpected gameplay command {command}"),
                };
                let mut bytes = if command == 1199 && clocks == 1 {
                    frame(&codec, 10301, &role_value(&codec, 7))
                } else {
                    vec![]
                };
                bytes.extend(frame(&codec, command, &value));
                if invalidate && command == 16602 {
                    bytes.extend(crate::codec::frame(16607, &[0]).unwrap());
                }
                if command == 16602 {
                    if !delay.is_zero() {
                        tokio::time::sleep(delay).await;
                    }
                    if cross_day {
                        bytes.extend(frame(&codec, 1199, &json!({"time":1793708277u32})));
                    }
                    match late {
                        LateState::Role => {
                            bytes.extend(frame(&codec, 10301, &role_value(&codec, 8)))
                        }
                        LateState::BadClock => {
                            bytes.extend(crate::codec::frame(1199, &[0]).unwrap())
                        }
                        LateState::ClockBack => {
                            bytes.extend(frame(&codec, 1199, &json!({"time":1793621857u32})))
                        }
                        _ => {}
                    }
                }
                stream.write_all(&bytes).await.unwrap();
                if command == 16602 && matches!(late, LateState::Eof) {
                    stream.shutdown().await.unwrap();
                }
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
        let role = Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 1,
        };
        let result = snapshot(&session, role, 1, &cancel).await;
        set_publication_hook(None);
        session.close().await;
        (result, server.await.unwrap())
    }
    #[tokio::test]
    async fn full_catalog_is_batched_and_contains_no_reward_writes() {
        let (result, commands) = fixture(21, false, false, false).await;
        let value = result.unwrap();
        assert_eq!(value.activities.len(), 21);
        assert_eq!(value.cadence_by_bid.keys().copied().collect::<HashSet<_>>(),
            value.activities.iter().map(|row| row.bid).collect());
        assert_eq!(value.activities[0].claimable, 2);
        assert_eq!(commands, vec![1199, 16601, 16605, 16605, 16602]);
        let (empty, commands) = fixture(0, false, false, false).await;
        assert!(empty.unwrap().activities.is_empty());
        assert!(!commands.contains(&16605));
    }
    #[tokio::test]
    async fn activity_discovery_history_uses_native_end_not_display_countdown() {
        let (result, commands) = fixture(1, false, false, false).await;
        let mut snapshot = result.unwrap();
        let root = tempfile::tempdir().unwrap();
        let channel = crate::login::Channel::H365;
        let end = snapshot.activities[0].ends_at.unwrap();
        assert!(end < 1793708277);
        let first = serde_json::to_value(
            snapshot.clone().record_discovery(root.path(), None, channel),
        ).unwrap();
        assert_eq!(first["discovery"]["added"], json!(["1"]));
        assert_eq!(first["discovery"]["delay"], 300);
        snapshot.activities[0].ends_at = Some(end - 1);
        snapshot.activities[0].remaining_seconds -= 1;
        let second = serde_json::to_value(snapshot.record_discovery(root.path(), None, channel))
            .unwrap();
        assert_eq!(second["discovery"]["changed"], json!([]));
        assert_eq!(commands, vec![1199, 16601, 16605, 16602]);
    }
    #[cfg(windows)]
    #[tokio::test]
    async fn catalog_cadence_uses_the_imported_override_without_mutating_settings() {
        let (result, _) = fixture(1, false, false, false).await;
        let catalog = result.unwrap();
        let source = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.protected");
        let store = crate::settings::Store::new(path.clone());
        std::fs::write(source.path().join("task_params.json"), b"{}").unwrap();
        store.import_folder(None, source.path()).unwrap();
        let settings = std::fs::read(&path).unwrap();
        let (bid, remain, _) = catalog.cadence_rows[0];
        let mut snapshot = catalog.clone();
        snapshot.cadence_rows[0] = (bid, remain, catalog.cadence_time + 120);
        let cadence = source.path().join("activity_cadence.json");
        let raw = format!(r#"{{"per_bid":{{"{bid}":{{"period_days":14}}}}}}"#);
        std::fs::write(&cadence, &raw).unwrap();
        assert_eq!(snapshot.clone().with_saved_cadence(&store).cadence_by_bid[&bid], Cadence::Biweekly);
        assert_eq!(std::fs::read_to_string(&cadence).unwrap(), raw);
        std::fs::write(&cadence, b"[]").unwrap();
        let bad = snapshot.with_saved_cadence(&store);
        assert!(bad.cadence_by_bid.is_empty());
        assert_eq!(bad.activities[0].bid, bid);
        assert_eq!(std::fs::read(&path).unwrap(), settings);
    }
    #[tokio::test]
    async fn hot_update_invalidation_incomplete_ends_and_cross_day_fail_atomically() {
        for (invalidate, missing, cross_day) in [
            (true, false, false),
            (false, true, false),
            (false, false, true),
        ] {
            let (result, _) = fixture(1, invalidate, missing, cross_day).await;
            assert!(result.is_err());
        }
    }

    #[tokio::test]
    async fn final_publication_rejects_queued_age_role_native_invalidation_rollback_and_eof() {
        set_publication_hook(Some(Box::new(|observation| {
            observation.age_for_test(Duration::from_secs(10));
        })));
        let (result, commands) = fixture(1, false, false, false).await;
        assert!(result.is_err());
        assert_eq!(commands, vec![1199, 16601, 16605, 16602]);
        for late in [
            LateState::Role,
            LateState::BadClock,
            LateState::ClockBack,
            LateState::Eof,
        ] {
            let (result, commands) =
                fixture_options(1, false, false, false, late, Duration::ZERO).await;
            assert!(result.is_err());
            assert_eq!(commands, vec![1199, 16601, 16605, 16602]);
        }
    }

    #[tokio::test]
    async fn delayed_directory_countdown_keeps_original_deadline_and_minimum_absolute_expiry() {
        let (result, commands) = fixture_options(
            1,
            false,
            false,
            false,
            LateState::None,
            Duration::from_millis(1200),
        )
        .await;
        let value = result.unwrap();
        assert_eq!(value.activities[0].ends_at, Some(1793621977));
        assert!(value.activities[0].remaining_seconds <= 98);
        assert!(value.server_time >= 1793621878);
        assert_eq!(commands, vec![1199, 16601, 16605, 16602]);
        let (result, _) = fixture_options(
            1,
            false,
            false,
            false,
            LateState::ShortAbsolute,
            Duration::ZERO,
        )
        .await;
        let row = result.unwrap().activities.remove(0);
        assert_eq!(row.ends_at, Some(1793621887));
        assert!(row.remaining_seconds <= 10);
    }

    #[test]
    fn retained_countdown_origin_never_restarts_at_publication() {
        let origin = CountdownOrigin {
            server_time: 1793621877,
            at: Instant::now() - Duration::from_secs(3),
        };
        let expiry = origin.expiry(10).unwrap();
        assert_eq!(expiry, 1793621887);
        assert!(origin.remaining(10, expiry, 1793621880).unwrap() <= 7);
        assert!(origin.remaining(10, expiry, expiry).is_err());
    }
}
