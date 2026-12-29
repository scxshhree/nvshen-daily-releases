//! Native PvP panels with fixed read routes and independently checked entry conditions.
use super::{Engine, Kind, Observation, ObservationState, ResultSummary};
use crate::{
    codec::{Codec, Field},
    login::gateway::Role,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
    time::Instant,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    fight: bool,
    dry: bool,
    show_rank: bool,
    modes: [Mode; 4],
    count: usize,
}
impl Options {
    pub fn from_saved(value: &Value) -> Result<Self, String> {
        let object=value.as_object().ok_or("PVP總覽设置必须为对象")?;
        let flag=|key:&str,default|object.get(key).map_or(Ok(default),|v|v.as_bool().ok_or("PVP總覽开关必须为布尔值"));
        let mut out=Self {fight:flag("fight",false)?,dry:flag("dry_run",true)?,show_rank:flag("show_rank",true)?,modes:MODES,count:4};
        if let Some(raw)=object.get("only") {
            let rows=raw.as_array().ok_or("PVP總覽分类必须为列表")?;
            if rows.len()>4{return Err("PVP總覽分类未知或重复".into());}
            if !rows.is_empty(){out.count=rows.len();let mut seen=BTreeSet::new();for(index,row)in rows.iter().enumerate(){let key=row.as_str().ok_or("PVP總覽分类必须为字符串")?;if !seen.insert(key){return Err("PVP總覽分类重复".into());}out.modes[index]=match key{"arena"=>Mode::Arena,"elitematch"=>Mode::Elite,"ladder"=>Mode::Ladder,"guildwar"=>Mode::Guild,_=>return Err("PVP總覽分类未知".into())};}}
        }
        out.validate()?;Ok(out)
    }
    fn validate(self)->Result<(),String>{if !(1..=4).contains(&self.count){return Err("PVP總覽分类无效".into());}Ok(())}
    pub(crate) fn writes(&self)->bool {self.fight&&!self.dry}
    pub(crate) fn for_full_approval(mut self)->Self {self.fight=true;self.dry=false;self}
    pub(crate) fn keys(&self)->Vec<&'static str>{self.modes[..self.count].iter().map(|mode|match mode{Mode::Arena=>"arena",Mode::Elite=>"elitematch",Mode::Ladder=>"ladder",Mode::Guild=>"guildwar"}).collect()}
    pub(crate) fn read_mode(&self,key:&str)->Result<Self,String>{let index=self.keys().iter().position(|current|*current==key).ok_or("PVP總覽分类未选择")?;let mut out=*self;out.fight=false;out.dry=true;out.modes[0]=self.modes[index];out.count=1;Ok(out)}
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LevelGate {
    personal_level: u16,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct EliteGate {
    personal_level: u16,
    world_level: u16,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GuildGate {
    guild_level: u16,
    open_day_exclusive: u32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rules {
    schema: u8,
    arena: LevelGate,
    elite: EliteGate,
    ladder: LevelGate,
    guildwar: GuildGate,
    sources: BTreeMap<String, String>,
}
fn rules() -> Result<&'static Rules, String> {
    static RULES: OnceLock<Result<Rules, String>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            let result: Rules =
                serde_json::from_str(include_str!("../../../../data/pvp-native-rules.json"))
                    .map_err(|_| "PVP原生开放条件配置不完整")?;
            if result.schema != 1
                || result.arena.personal_level == 0
                || result.elite.personal_level == 0
                || result.elite.world_level == 0
                || result.ladder.personal_level == 0
                || result.guildwar.guild_level == 0
                || result.sources.is_empty()
                || result
                    .sources
                    .values()
                    .any(|hash| hash.len() != 64 || !hash.bytes().all(|v| v.is_ascii_hexdigit()))
            {
                return Err("PVP原生开放条件配置无效".into());
            }
            Ok(result)
        })
        .as_ref()
        .map_err(Clone::clone)
}
fn tier(level: u32) -> String {
    static NAMES: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    NAMES
        .get_or_init(|| {
            let value: Value =
                serde_json::from_str(include_str!("../../../../data/elite-rank-rules.json"))
                    .expect("public elite rank rules");
            value["rankLevels"]
                .as_object()
                .expect("native elite levels")
                .iter()
                .map(|(key, value)| (key.clone(), value["name"].as_str().unwrap().to_string()))
                .collect()
        })
        .get(&level.to_string())
        .cloned()
        .unwrap_or_else(|| {
            if level == 0 {
                "未定段".into()
            } else {
                format!("段位 {level}")
            }
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Arena,
    Elite,
    Ladder,
    Guild,
}
const MODES: [Mode; 4] = [Mode::Arena, Mode::Elite, Mode::Ladder, Mode::Guild];
impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::Arena => "競技場",
            Self::Elite => "精英賽",
            Self::Ladder => "跨服天梯",
            Self::Guild => "公會戰",
        }
    }
    fn rank_type(self) -> u16 {
        match self {
            Self::Arena => 5,
            Self::Elite => 39,
            Self::Ladder => 33,
            Self::Guild => 30,
        }
    }
}
#[derive(Clone, Copy, Debug)]
enum Read {
    WorldLevel,
    OpenDay,
    ArenaState,
    ArenaOpponents,
    ArenaStatues,
    ArenaRanks,
    EliteState,
    EliteMatching,
    EliteOpponents,
    EliteRanks { period: u32, zone: u32 },
    EliteRecord { period: u32 },
    LadderOpen,
    LadderState,
    LadderOpponents,
    LadderStatues,
    LadderRanks,
    GuildPhase,
    GuildDetails,
    GuildRanks,
    GuildMatches,
    Rank(Mode),
}
impl Read {
    fn command(self) -> u16 {
        match self {
            Self::WorldLevel => 10905,
            Self::OpenDay => 10906,
            Self::ArenaState => 20200,
            Self::ArenaOpponents => 20201,
            Self::ArenaStatues => 20220,
            Self::ArenaRanks => 20221,
            Self::EliteState => 24900,
            Self::EliteMatching => 24905,
            Self::EliteOpponents => 24901,
            Self::EliteRanks { .. } => 24911,
            Self::EliteRecord { .. } => 24940,
            Self::LadderOpen => 24312,
            Self::LadderState => 24300,
            Self::LadderOpponents => 24301,
            Self::LadderStatues => 24308,
            Self::LadderRanks => 24309,
            Self::GuildPhase => 24204,
            Self::GuildDetails => 24200,
            Self::GuildRanks => 24213,
            Self::GuildMatches => 24205,
            Self::Rank(_) => 12900,
        }
    }
    fn values(self) -> Result<Value, String> {
        match self {
            Self::EliteRanks { period, zone } if period > 0 && zone <= i32::MAX as u32 => {
                Ok(json!({"period":period,"zone_id":zone,"start_rank":1,"end_rank":10}))
            }
            Self::EliteRecord { period } if period > 0 => Ok(json!({"period":period})),
            Self::EliteRanks { .. } | Self::EliteRecord { .. } => {
                Err("精英賽当前赛季或分区未确认".into())
            }
            Self::Rank(mode) => Ok(json!({"type":mode.rank_type(),"start":1,"num":10,
                "is_cluster":u8::from(mode == Mode::Ladder)})),
            _ => Ok(json!({})),
        }
    }
}

fn fields_valid(fields: &[Field], value: &Value, depth: usize) -> Result<(), String> {
    let object = value.as_object().ok_or("PVP回包对象缺失")?;
    if depth > 32
        || object.len() != fields.len()
        || fields.iter().any(|field| !object.contains_key(&field.name))
    {
        return Err("PVP回包字段缺失或含未知字段".into());
    }
    for field in fields {
        let value = &object[&field.name];
        let valid = match field.kind.as_str() {
            "uint8" => value.as_u64().is_some_and(|n| u8::try_from(n).is_ok()),
            "uint16" => value.as_u64().is_some_and(|n| u16::try_from(n).is_ok()),
            "uint32" => value.as_u64().is_some_and(|n| u32::try_from(n).is_ok()),
            "int32" => value.as_i64().is_some_and(|n| i32::try_from(n).is_ok()),
            "string" => value.as_str().is_some_and(|text| text.len() <= 65535),
            "array" => {
                if let Some(rows) = value.as_array().filter(|rows| rows.len() <= 65535) {
                    for row in rows {
                        fields_valid(&field.fields, row, depth + 1)?;
                    }
                    true
                } else {
                    false
                }
            }
            _ => false,
        };
        if !valid {
            return Err(format!("PVP字段 {} 的类型或范围无效", field.name));
        }
    }
    Ok(())
}
fn schema(codec: &Codec, command: u16, value: &Value) -> Result<(), String> {
    let fields = codec
        .schema
        .recv
        .get(&command.to_string())
        .filter(|fields| !fields.is_empty())
        .ok_or("PVP原生字段表缺失")?;
    fields_valid(fields, value, 0)
}
fn number(value: &Value, key: &str) -> u32 {
    value[key]
        .as_u64()
        .expect("validated native unsigned field") as u32
}
fn signed(value: &Value, key: &str) -> i32 {
    value[key].as_i64().expect("validated native signed field") as i32
}
fn rows<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().expect("validated native array")
}
fn string<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().expect("validated native string")
}
fn valid_namespace(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= 256 && !text.chars().any(char::is_control)
}
fn clean(text: &str) -> String {
    scraper::Html::parse_fragment(text)
        .root_element()
        .text()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .chars()
        .take(120)
        .collect()
}
fn identities(values: &[Value], index: Option<&str>, empty_seats: bool) -> Result<(), String> {
    let mut players = BTreeSet::new();
    let mut positions = BTreeSet::new();
    for row in values {
        let rid = number(row, "rid");
        let server = string(row, "srv_id");
        if let Some(key) = index {
            let position = number(row, key);
            if position == 0 || !positions.insert(position) {
                return Err("PVP名单位置或排名重复、无效".into());
            }
        }
        if rid == 0 && empty_seats {
            continue;
        }
        if rid == 0
            || !valid_namespace(server)
            || clean(string(row, "name")).is_empty()
            || !players.insert((rid, server))
        {
            return Err("PVP玩家身份缺失、重复或服务器不完整".into());
        }
    }
    Ok(())
}
fn arena_opponents(values: &[Value]) -> Result<usize, String> {
    let mut players = BTreeSet::new();
    let mut positions = BTreeSet::new();
    let mut robots = 0;
    for row in values {
        let rid = number(row, "rid");
        let server = string(row, "srv_id");
        if number(row, "idx") == 0
            || !positions.insert(number(row, "idx"))
            || rid == 0
            || clean(string(row, "name")).is_empty()
            || !server.is_empty() && !valid_namespace(server)
            || !players.insert((rid, server))
        {
            return Err("競技場对手身份、位置或原生服务器范围无效".into());
        }
        // Arena robots use the exact empty native namespace; never replace it.
        robots += usize::from(server.is_empty());
    }
    Ok(robots)
}
fn validate(codec: &Codec, read: Read, value: &Value) -> Result<(), String> {
    schema(codec, read.command(), value)?;
    match read {
        Read::WorldLevel if number(value, "world_lev") == 0 => {
            return Err("PVP世界等级未确认".into());
        }
        Read::ArenaOpponents => {
            if number(value, "type") != 0 {
                return Err("PVP返回了局部更新，不能当成完整对手名单".into());
            }
            arena_opponents(rows(value, "f_list"))?;
        }
        Read::LadderOpponents => {
            if number(value, "type") != 0 {
                return Err("PVP返回了局部更新，不能当成完整对手名单".into());
            }
            identities(rows(value, "f_list"), Some("idx"), false)?;
        }
        Read::ArenaStatues | Read::ArenaRanks | Read::LadderStatues | Read::LadderRanks => {
            identities(rows(value, "rank_list"), Some("rank"), false)?;
        }
        Read::EliteState => {
            if number(value, "state") > 3
                || number(value, "is_king") > 1
                || number(value, "rmb_status") > 1
                || number(value, "is_skip") > 1
            {
                return Err("精英賽赛季、阵容或身份状态未知".into());
            }
            let mut seen = BTreeSet::new();
            if rows(value, "lev_reward").iter().any(|row| {
                number(row, "lev") == 0
                    || number(row, "flag") > 2
                    || !seen.insert(number(row, "lev"))
            }) {
                return Err("精英賽奖励档位重复或状态未知".into());
            }
        }
        Read::EliteMatching if number(value, "state") > 1 => {
            return Err("精英賽匹配开放状态未知".into());
        }
        Read::EliteOpponents => {
            if number(value, "is_match") > 1 {
                return Err("精英賽现有匹配状态未知".into());
            }
            identities(rows(value, "rand_list"), None, false)?;
        }
        Read::EliteRanks { period, zone } => {
            if number(value, "period") != period
                || number(value, "zone_id") != zone
                || rows(value, "arena_elite_rank").len() > 10
            {
                return Err("精英賽排行榜赛季、分区或查询范围不匹配".into());
            }
            identities(rows(value, "arena_elite_rank"), Some("rank"), false)?;
            if rows(value, "arena_elite_rank")
                .iter()
                .any(|row| number(row, "rank") > 10)
            {
                return Err("精英賽排行榜返回了请求窗口之外的名次".into());
            }
        }
        Read::EliteRecord { period } => {
            if number(value, "period") != period {
                return Err("精英賽个人记录赛季不匹配".into());
            }
            if number(value, "rid") > 0
                && (!valid_namespace(string(value, "srv_id"))
                    || clean(string(value, "name")).is_empty())
            {
                return Err("精英賽最强对手身份不完整".into());
            }
            let mut seen = BTreeSet::new();
            if rows(value, "power")
                .iter()
                .any(|row| number(row, "order") == 0 || !seen.insert(number(row, "order")))
            {
                return Err("精英賽最强对手队伍位置重复或无效".into());
            }
        }
        Read::LadderOpen if number(value, "code") > 1 => {
            return Err("跨服天梯开放状态未知".into());
        }
        Read::GuildPhase => {
            if !(1..=5).contains(&number(value, "status"))
                || number(value, "flag") > 1
                || number(value, "end_time") < number(value, "start_time")
            {
                return Err("公會戰阶段、匹配状态或时间窗口未知".into());
            }
        }
        Read::GuildDetails => {
            if number(value, "g_id") == 0 || !valid_namespace(string(value, "g_sid")) {
                return Err("公會戰对手公会身份未确认".into());
            }
            identities(rows(value, "defense"), Some("pos"), true)?;
            for row in rows(value, "defense") {
                if number(row, "status") > 2
                    || number(row, "hp_max") == 0
                    || number(row, "hp") > number(row, "hp_max")
                {
                    return Err("公會戰防守位置状态或血量无效".into());
                }
            }
        }
        Read::GuildRanks => identities(rows(value, "ranks"), Some("rank"), false)?,
        Read::GuildMatches => {
            for row in rows(value, "match_info") {
                for (id, server) in [("g_id1", "g_sid1"), ("g_id2", "g_sid2"), ("g_id", "g_sid")] {
                    if number(row, id) > 0 && !valid_namespace(string(row, server)) {
                        return Err("公會戰对阵列表公会服务器缺失".into());
                    }
                }
            }
        }
        Read::Rank(mode) => {
            if number(value, "type") != u32::from(mode.rank_type())
                || number(value, "start") != 1
                || number(value, "num") != 10
                || number(value, "is_cluster") != u32::from(mode == Mode::Ladder)
                || rows(value, "rank_list").len() > 10
            {
                return Err("PVP排行榜类型、服务器范围或分页不匹配".into());
            }
            identities(rows(value, "rank_list"), Some("idx"), false)?;
            if rows(value, "rank_list")
                .iter()
                .any(|row| number(row, "idx") > 10)
            {
                return Err("PVP排行榜返回了请求范围之外的名次".into());
            }
        }
        _ => {}
    }
    Ok(())
}
fn info(label: impl Into<String>, detail: impl Into<String>) -> Observation {
    Observation {
        label: label.into(),
        state: ObservationState::Info,
        detail: detail.into(),
    }
}
fn rank_label(rank: u32) -> String {
    if rank == 0 {
        "未上榜".into()
    } else {
        format!("第 {rank} 名")
    }
}
fn cooldown(endpoint: i32, now: i64) -> i64 {
    (i64::from(endpoint) - now).max(0)
}
fn observation(read: Read, value: &Value, now: i64) -> Observation {
    match read {
        Read::ArenaState => info(
            "競技場",
            format!(
                "{}；积分 {}；剩余挑战 {}，已购买 {}；刷新冷却 {} 秒",
                rank_label(number(value, "rank")),
                number(value, "score"),
                number(value, "can_combat_num"),
                number(value, "buy_combat_num"),
                cooldown(signed(value, "ref_time"), now)
            ),
        ),
        Read::ArenaOpponents => {
            let opponents = rows(value, "f_list");
            let robots = opponents
                .iter()
                .filter(|row| string(row, "srv_id").is_empty())
                .count();
            info(
                "競技場对手",
                format!(
                    "当前完整名单 {} 名对手；原生机器人 {robots} 名，玩家 {} 名",
                    opponents.len(),
                    opponents.len() - robots
                ),
            )
        }
        Read::ArenaStatues => info(
            "競技場雕像",
            format!("已返回 {} 位玩家", rows(value, "rank_list").len()),
        ),
        Read::ArenaRanks => info(
            "競技場原生排行",
            format!(
                "{}；积分 {}；返回 {} 位玩家",
                rank_label(number(value, "rank")),
                number(value, "score"),
                rows(value, "rank_list").len()
            ),
        ),
        Read::EliteState => info(
            "精英賽",
            format!(
                "第 {} 期；{}；积分 {}；剩余匹配 {}；可领奖励 {} 项",
                number(value, "period"),
                tier(number(value, "lev")),
                signed(value, "score"),
                number(value, "day_combat_count"),
                rows(value, "lev_reward")
                    .iter()
                    .filter(|row| number(row, "flag") == 1)
                    .count()
            ),
        ),
        Read::EliteMatching => info(
            "精英賽匹配",
            if number(value, "state") == 1 {
                "当前开放匹配；未发起匹配".into()
            } else {
                format!("当前暂停匹配；开放倒计时 {} 秒", number(value, "end_time"))
            },
        ),
        Read::EliteOpponents => info(
            "精英賽现有对手",
            format!(
                "当前{}；已有对手 {} 人；未请求新匹配",
                if number(value, "is_match") == 1 {
                    "正在匹配"
                } else {
                    "未在匹配"
                },
                rows(value, "rand_list").len()
            ),
        ),
        Read::EliteRanks { period, zone } => info(
            "精英賽分区排行",
            format!(
                "第 {period} 期，分区 {zone}；返回 {} 位玩家",
                rows(value, "arena_elite_rank").len()
            ),
        ),
        Read::EliteRecord { period } => info(
            "精英賽个人记录",
            format!(
                "第 {period} 期；本人积分 {}，{}；最强对手 {}",
                number(value, "my_score"),
                tier(number(value, "my_elite_lev")),
                if number(value, "rid") == 0 {
                    "暂无记录".into()
                } else {
                    clean(string(value, "name"))
                }
            ),
        ),
        Read::LadderState => info(
            "跨服天梯",
            format!(
                "{}；历史最佳 {}；剩余挑战 {}，已购买 {}；挑战冷却 {} 秒，刷新冷却 {} 秒",
                rank_label(number(value, "rank")),
                rank_label(number(value, "best_rank")),
                number(value, "can_combat_num"),
                number(value, "buy_combat_num"),
                cooldown(signed(value, "combat_time"), now),
                cooldown(signed(value, "ref_time"), now)
            ),
        ),
        Read::LadderOpponents => info(
            "跨服天梯对手",
            format!("当前完整名单 {} 人", rows(value, "f_list").len()),
        ),
        Read::LadderStatues | Read::LadderRanks => info(
            "跨服天梯原生排行",
            format!("返回 {} 位玩家", rows(value, "rank_list").len()),
        ),
        Read::GuildPhase => info(
            "公會戰",
            format!(
                "{}；{}",
                match number(value, "status") {
                    1 => "未开启",
                    2 => "匹配中",
                    3 => "匹配结果展示中",
                    4 => "开战中",
                    _ => "结算中",
                },
                if number(value, "flag") == 1 {
                    "已匹配"
                } else {
                    "尚未匹配，不代表没有公会"
                }
            ),
        ),
        Read::GuildDetails => info(
            "公會戰防守",
            format!(
                "今日已用挑战 {} 次；敌方公会 {}；防守位置 {} 个，空位 {} 个",
                number(value, "count"),
                clean(string(value, "gname2")),
                rows(value, "defense").len(),
                rows(value, "defense")
                    .iter()
                    .filter(|row| number(row, "rid") == 0)
                    .count()
            ),
        ),
        Read::GuildRanks => info(
            "公會戰战绩排行",
            format!("返回 {} 位玩家", rows(value, "ranks").len()),
        ),
        Read::GuildMatches => info(
            "公會戰对阵列表",
            format!("当前已返回 {} 组对阵", rows(value, "match_info").len()),
        ),
        Read::Rank(mode) => info(
            format!("{}排行榜", mode.label()),
            format!(
                "本人 {}；前 10 名查询返回 {} 位玩家",
                rank_label(number(value, "my_idx")),
                rows(value, "rank_list").len()
            ),
        ),
        _ => info("PVP开放条件", "已读取原生条件"),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Guild {
    id: u32,
    server: String,
    level: u16,
}
struct Scope {
    started: i64,
    level: u16,
    guild: Guild,
    role_sequence: u64,
}
fn role_guild(codec: &Codec, value: &Value, role: &Role) -> Result<Guild, String> {
    schema(codec, 10301, value)?;
    if number(value, "rid") != role.rid
        || string(value, "srv_id") != role.server_id
        || string(value, "name") != role.name
    {
        return Err("PVP当前连接角色已变化，未混用角色资料".into());
    }
    let guild = Guild {
        id: number(value, "gid"),
        server: string(value, "gsrv_id").into(),
        level: number(value, "guild_lev") as u16,
    };
    if guild.id > 0 && (!valid_namespace(&guild.server) || guild.level == 0) {
        return Err("PVP当前公会身份、服务器或等级不完整".into());
    }
    Ok(guild)
}
fn countdown_same(before: &Value, after: &Value, key: &str, elapsed: f64) -> bool {
    let old = number(before, key);
    let new = number(after, key);
    let mut expected = before.clone();
    expected[key] = after[key].clone();
    old.checked_sub(new)
        .is_some_and(|difference| f64::from(difference) <= elapsed + 2.0)
        && expected == *after
}

impl Engine<'_> {
    async fn pvp_level(&self) -> Result<u16, String> {
        self.check()?;
        let assets = self
            .session
            .latest_assets()
            .await
            .ok_or("PVP当前连接缺少角色等级状态")?;
        let value = assets
            .data
            .as_ref()
            .filter(|value| crate::login::gateway::valid_assets(value))
            .ok_or("PVP当前连接角色等级状态无效")?;
        value["lev"]
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or_else(|| "PVP当前连接角色等级未确认".into())
    }
    async fn pvp_begin(&self, role: &Role) -> Result<Scope, String> {
        self.check()?;
        if role.rid == 0
            || !crate::login::directory::valid_server_id(&role.server_id)
            || role.name.is_empty()
        {
            return Err("PVP选定角色身份不完整".into());
        }
        let started = self.clock().await?;
        let level = self.pvp_level().await?;
        let packet = self
            .session
            .latest_role()
            .await
            .ok_or("PVP当前连接缺少完整角色和公会资料，请重新登录后查询")?;
        if !packet.tail.is_empty() {
            return Err("PVP当前角色基础资料含未知字段".into());
        }
        let guild = role_guild(
            &self.codec,
            packet.data.as_ref().ok_or("PVP当前角色基础资料不完整")?,
            role,
        )?;
        let mut scope = Scope {
            started,
            level,
            guild,
            role_sequence: packet.sequence,
        };
        self.pvp_scope(&mut scope, role).await?;
        Ok(scope)
    }
    async fn pvp_scope(&self, scope: &mut Scope, role: &Role) -> Result<(), String> {
        self.check()?;
        self.same_day(scope.started).await?;
        if self.pvp_level().await? != scope.level {
            return Err("PVP查询期间角色等级已变化，请重新查询".into());
        }
        let packet = self
            .session
            .latest_role()
            .await
            .ok_or("PVP当前连接角色基础资料不可用")?;
        if !packet.tail.is_empty() {
            return Err("PVP角色基础资料结构已变化".into());
        }
        let guild = role_guild(
            &self.codec,
            packet.data.as_ref().ok_or("PVP角色基础资料不完整")?,
            role,
        )?;
        if guild != scope.guild {
            return Err("PVP查询期间公会身份或等级已变化，请重新查询".into());
        }
        if packet.sequence < scope.role_sequence {
            return Err("PVP角色资料序号回退，未继续查询".into());
        }
        scope.role_sequence = packet.sequence;
        self.check()
    }
    async fn pvp_read(
        &self,
        scope: &mut Scope,
        role: &Role,
        read: Read,
        result: &mut ResultSummary,
    ) -> Result<Value, String> {
        let values = read.values()?;
        self.pvp_scope(scope, role).await?;
        let index = result.evidence.len();
        result.evidence.push(
            json!({"command":read.command(),"values":values,"queried":true,"confirmed":false}),
        );
        let work = async {
            let value = self.read_values(read.command(), values).await?;
            result.evidence[index]["reply"] = value.clone();
            validate(&self.codec, read, &value)?;
            self.pvp_scope(scope, role).await?;
            result.evidence[index]["confirmed"] = json!(true);
            Ok(value)
        }
        .await;
        if let Err(cause) = &work {
            result.evidence[index]["error"] = json!(cause);
        }
        work
    }
    async fn pvp_mode(
        &self,
        mode: Mode,
        scope: &mut Scope,
        role: &Role,
        result: &mut ResultSummary,
        show_rank: bool,
    ) -> Result<(Vec<Observation>, bool), String> {
        let config = rules()?;
        let mut observations = vec![];
        let low_level = match mode {
            Mode::Arena => Some(config.arena.personal_level),
            Mode::Elite => Some(config.elite.personal_level),
            Mode::Ladder => Some(config.ladder.personal_level),
            Mode::Guild => None,
        };
        if let Some(required) = low_level.filter(|required| scope.level < *required) {
            observations.push(info(
                mode.label(),
                format!(
                    "当前角色 {} 级，需要 {required} 级；未查询该玩法",
                    scope.level
                ),
            ));
            return Ok((observations, false));
        }
        match mode {
            Mode::Arena => {
                let before = self.pvp_read(scope, role, Read::ArenaState, result).await?;
                observations.push(observation(Read::ArenaState, &before, scope.started));
                for read in [
                    Read::ArenaOpponents,
                    Read::ArenaStatues,
                    Read::ArenaRanks,
                    Read::Rank(mode),
                ] {
                    if !show_rank && !matches!(read,Read::ArenaOpponents){continue;}
                    let value = self.pvp_read(scope, role, read, result).await?;
                    observations.push(observation(read, &value, scope.started));
                }
                if self.pvp_read(scope, role, Read::ArenaState, result).await? != before {
                    return Err("競技場本人排名、次数或赛季已变化，本玩法资料未发布".into());
                }
            }
            Mode::Elite => {
                let world = self.pvp_read(scope, role, Read::WorldLevel, result).await?;
                if number(&world, "world_lev") < u32::from(config.elite.world_level) {
                    observations.push(info(
                        mode.label(),
                        format!(
                            "当前世界 {} 级，需要 {} 级；未查询精英賽",
                            number(&world, "world_lev"),
                            config.elite.world_level
                        ),
                    ));
                    return Ok((observations, false));
                }
                let before = self.pvp_read(scope, role, Read::EliteState, result).await?;
                let observed = Instant::now();
                observations.push(observation(Read::EliteState, &before, scope.started));
                if number(&before, "state") == 0 {
                    observations.push(info("精英賽赛季", "当前赛季未开放；未查询匹配、对手和排行"));
                    return Ok((observations, false));
                }
                let matching = self
                    .pvp_read(scope, role, Read::EliteMatching, result)
                    .await?;
                let matching_observed = Instant::now();
                observations.push(observation(Read::EliteMatching, &matching, scope.started));
                let opponents = self
                    .pvp_read(scope, role, Read::EliteOpponents, result)
                    .await?;
                if number(&opponents, "day_combat_count") != number(&before, "day_combat_count") {
                    return Err("精英賽现有匹配次数与赛季资料不一致".into());
                }
                observations.push(observation(Read::EliteOpponents, &opponents, scope.started));
                let period = number(&before, "period");
                let zone = signed(&before, "zone_id");
                if show_rank && period > 0 && zone >= 0 {
                    let read = Read::EliteRanks {
                        period,
                        zone: zone as u32,
                    };
                    let value = self.pvp_read(scope, role, read, result).await?;
                    observations.push(observation(read, &value, scope.started));
                } else {
                    observations.push(info(
                        "精英賽分区排行",
                        "当前赛季或分区未确认，未发送分区排行查询",
                    ));
                }
                if show_rank && period > 0 {
                    let read = Read::EliteRecord { period };
                    let value = self.pvp_read(scope, role, read, result).await?;
                    observations.push(observation(read, &value, scope.started));
                } else {
                    observations.push(info(
                        "精英賽个人记录",
                        "当前赛季编号未确认，未发送个人记录查询",
                    ));
                }
                if show_rank {let value = self.pvp_read(scope, role, Read::Rank(mode), result).await?;
                observations.push(observation(Read::Rank(mode), &value, scope.started));}
                let after = self.pvp_read(scope, role, Read::EliteState, result).await?;
                if !countdown_same(
                    &before,
                    &after,
                    "state_time",
                    observed.elapsed().as_secs_f64(),
                ) {
                    return Err("精英賽赛季、分区、次数或阶段倒计时已变化，本玩法资料未发布".into());
                }
                let matching_after = self
                    .pvp_read(scope, role, Read::EliteMatching, result)
                    .await?;
                if !countdown_same(
                    &matching,
                    &matching_after,
                    "end_time",
                    matching_observed.elapsed().as_secs_f64(),
                ) {
                    return Err("精英賽匹配开放状态或倒计时已变化，本玩法资料未发布".into());
                }
                if self.pvp_read(scope, role, Read::WorldLevel, result).await? != world {
                    return Err("精英賽查询期间世界等级已变化，本玩法资料未发布".into());
                }
            }
            Mode::Ladder => {
                let opened = self.pvp_read(scope, role, Read::LadderOpen, result).await?;
                if number(&opened, "code") == 0 {
                    observations.push(info(mode.label(), "当前未开放；未查询对手、次数和排行"));
                    return Ok((observations, false));
                }
                let before = self
                    .pvp_read(scope, role, Read::LadderState, result)
                    .await?;
                observations.push(observation(Read::LadderState, &before, scope.started));
                for read in [
                    Read::LadderOpponents,
                    Read::LadderStatues,
                    Read::LadderRanks,
                    Read::Rank(mode),
                ] {
                    if !show_rank && !matches!(read,Read::LadderOpponents){continue;}
                    let value = self.pvp_read(scope, role, read, result).await?;
                    observations.push(observation(read, &value, scope.started));
                }
                if self.pvp_read(scope, role, Read::LadderOpen, result).await? != opened
                    || self
                        .pvp_read(scope, role, Read::LadderState, result)
                        .await?
                        != before
                {
                    return Err("跨服天梯开放状态、本人排名或次数已变化，本玩法资料未发布".into());
                }
            }
            Mode::Guild => {
                if scope.guild.id == 0 {
                    observations.push(info(mode.label(), "当前未加入公会，未查询公會戰"));
                    return Ok((observations, false));
                }
                if scope.guild.level < config.guildwar.guild_level {
                    observations.push(info(
                        mode.label(),
                        format!(
                            "当前公会 {} 级，需要 {} 级；未查询公會戰",
                            scope.guild.level, config.guildwar.guild_level
                        ),
                    ));
                    return Ok((observations, false));
                }
                let day = self.pvp_read(scope, role, Read::OpenDay, result).await?;
                if number(&day, "open_day") <= config.guildwar.open_day_exclusive {
                    observations.push(info(
                        mode.label(),
                        format!(
                            "当前开服第 {} 天，需要大于 {} 天；未查询公會戰",
                            number(&day, "open_day"),
                            config.guildwar.open_day_exclusive
                        ),
                    ));
                    return Ok((observations, false));
                }
                let phase = self.pvp_read(scope, role, Read::GuildPhase, result).await?;
                observations.push(observation(Read::GuildPhase, &phase, scope.started));
                let status = number(&phase, "status");
                if status < 3 {
                    observations.push(info(
                        "公會戰详细资料",
                        "当前阶段尚不展示对阵或防守，未查询详细资料",
                    ));
                    return Ok((observations, false));
                }
                if status >= 4 && number(&phase, "flag") == 1 {
                    for read in [Read::GuildDetails, Read::GuildRanks, Read::Rank(mode)] {
                        if !show_rank && !matches!(read,Read::GuildDetails){continue;}
                        let value = self.pvp_read(scope, role, read, result).await?;
                        observations.push(observation(read, &value, scope.started));
                    }
                } else {
                    observations.push(info(
                        "公會戰防守",
                        if status == 3 {
                            "当前仅展示匹配结果，尚未开放防守详情"
                        } else {
                            "当前未匹配，未查询本公会防守详情"
                        },
                    ));
                }
                if show_rank{let matches=self.pvp_read(scope,role,Read::GuildMatches,result).await?;observations.push(observation(Read::GuildMatches,&matches,scope.started));}
                if self.pvp_read(scope, role, Read::GuildPhase, result).await? != phase
                    || self.pvp_read(scope, role, Read::OpenDay, result).await? != day
                {
                    return Err("公會戰阶段、匹配或开服天数已变化，本玩法资料未发布".into());
                }
            }
        }
        Ok((observations, true))
    }
    pub async fn pvp_overview(&self, options: Options, role: &Role) -> ResultSummary {
        let mut result = ResultSummary::new("pvp");
        let mut confirmed_modes = 0;
        let mut unavailable = 0;
        let work=async {
            options.validate()?;
            if options.writes(){return Err("PVP出战须由原保存账号的同一任务调用".into());}
            rules()?;
            let mut scope=self.pvp_begin(role).await?;
            result.evidence.push(json!({"kind":"current-session-preflight","sourceCommands":[10301,10302],
                "role":{"rid":role.rid,"serverId":role.server_id},"personalLevel":scope.level,
                "guild":{"id":scope.guild.id,"serverId":scope.guild.server,"level":scope.guild.level},
                "roleSequence":scope.role_sequence,
                "serverDay":crate::spending::server_day(scope.started).map_err(|e|e.to_string())?}));
            for mode in options.modes[..options.count].iter().copied() {
                self.pvp_scope(&mut scope,role).await?;
                match self.pvp_mode(mode,&mut scope,role,&mut result,options.show_rank).await {
                    Ok((observations,available))=>{
                        self.pvp_scope(&mut scope,role).await?;
                        result.observations.extend(observations);
                        confirmed_modes+=1;
                        unavailable+=usize::from(!available);
                        result.evidence.push(json!({"mode":mode.label(),"snapshotAccepted":true,"available":available}));
                    }
                    Err(cause)=>{
                        result.observations.push(Observation {label:mode.label().into(),
                            state:ObservationState::Failed,detail:cause.clone()});
                        result.evidence.push(json!({"mode":mode.label(),"snapshotAccepted":false,"error":cause}));
                        return Err(cause);
                    }
                }
            }
            self.pvp_scope(&mut scope,role).await?;
            result.kind=if unavailable==options.count {Kind::Deferred} else {Kind::Queried};
            Ok::<(),String>(())
        }.await;
        let queries = result
            .evidence
            .iter()
            .filter(|row| row["queried"] == true && row["confirmed"] == true)
            .count();
        let prefix=format!("PVP總覽确认 {confirmed_modes}/{} 个玩法状态、{queries} 个只读查询；{unavailable} 个玩法尚未开放或未解锁",options.count);
        result.evidence.push(
            json!({"gameplayWrites":0,"confirmedQueries":queries,"confirmedModes":confirmed_modes,
            "unavailableModes":unavailable,"requestedModes":options.count}),
        );
        match work {
            Ok(()) => {
                result.detail = format!("{prefix}；未匹配、挑战、购买、刷新或领奖");
                result
            }
            Err(cause) => result.failed(format!("{prefix}；{cause}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        codec,
        receipts::Journal,
        transport::{Effect, RequestSpec, Session},
    };
    use std::{
        sync::{Arc, Mutex},
        time::Duration,
    };
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    use tokio_util::sync::CancellationToken;

    const NOW: i64 = 1793621877;
    const READ_COMMANDS: [u16; 21] = [
        10905, 10906, 20200, 20201, 20220, 20221, 24900, 24905, 24901, 24911, 24940, 24312, 24300,
        24301, 24308, 24309, 24204, 24200, 24213, 24205, 12900,
    ];
    fn contract() -> &'static Value {
        static CONTRACT: OnceLock<Value> = OnceLock::new();
        CONTRACT.get_or_init(|| {
            serde_json::from_str(include_str!("../../../../data/pvp-contract.json")).unwrap()
        })
    }
    fn fixture(command: u16) -> Value {
        contract()["nativeFixtures"]["replies"][command.to_string()]["value"].clone()
    }
    fn role() -> Role {
        Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 1,
        }
    }
    fn saved() -> Options {
        Options::from_saved(&json!({"fight":false,"dry_run":false})).unwrap()
    }
    fn read_for(command: u16, body: &Value) -> Read {
        match command {
            10905 => Read::WorldLevel,
            10906 => Read::OpenDay,
            20200 => Read::ArenaState,
            20201 => Read::ArenaOpponents,
            20220 => Read::ArenaStatues,
            20221 => Read::ArenaRanks,
            24900 => Read::EliteState,
            24905 => Read::EliteMatching,
            24901 => Read::EliteOpponents,
            24911 => Read::EliteRanks {
                period: number(body, "period"),
                zone: number(body, "zone_id"),
            },
            24940 => Read::EliteRecord {
                period: number(body, "period"),
            },
            24312 => Read::LadderOpen,
            24300 => Read::LadderState,
            24301 => Read::LadderOpponents,
            24308 => Read::LadderStatues,
            24309 => Read::LadderRanks,
            24204 => Read::GuildPhase,
            24200 => Read::GuildDetails,
            24213 => Read::GuildRanks,
            24205 => Read::GuildMatches,
            12900 => Read::Rank(
                *MODES
                    .iter()
                    .find(|mode| u32::from(mode.rank_type()) == number(body, "type"))
                    .unwrap(),
            ),
            _ => panic!("unregistered fixture request {command}"),
        }
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    enum Fault {
        #[default]
        None,
        Eof,
        Timeout,
        Cancel,
        Tail,
        Truncated,
        WrongRole,
        WrongServer,
        WrongName,
        ChangedGuild,
        ChangedLevel,
        BadRole,
        BadRoleTail,
        BadAssets,
        NewDay,
        ClockBack,
        PartialList,
        DuplicatePlayer,
        EmptyNamespace,
        WhitespaceNamespace,
        ControlNamespace,
        ZeroOpponentId,
        EmptyOpponentName,
        DuplicatePosition,
        DuplicateIdentity,
        WrongRank,
        WrongPeriod,
        WrongZone,
        OutOfWindowRank,
        UnknownGate,
        ChangedGate,
        ChangedState,
        TimerIncrease,
        TimerJump,
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    enum InitialRole {
        #[default]
        Good,
        Missing,
        Truncated,
        Tail,
        WrongRole,
        WrongServer,
        WrongName,
        InvalidThenAssets,
    }
    #[derive(Clone, Debug)]
    struct Scenario {
        level: Option<u16>,
        world: u16,
        day: u32,
        guild_id: u32,
        guild_level: u16,
        initial_role: InitialRole,
        evict_cache: bool,
        arena_robots: bool,
        elite_state: u8,
        period: u32,
        zone: i32,
        matching: u8,
        ladder: u8,
        guild_phase: u8,
        matched: u8,
        fault: Fault,
        at: u16,
        occurrence: usize,
        cancelled_before: bool,
        options: Options,
        existing_receipt: bool,
    }
    impl Default for Scenario {
        fn default() -> Self {
            Self {
                level: Some(90),
                world: 90,
                day: 4,
                guild_id: 77,
                guild_level: 3,
                initial_role: InitialRole::Good,
                evict_cache: false,
                arena_robots: false,
                elite_state: 1,
                period: 5,
                zone: 2,
                matching: 0,
                ladder: 1,
                guild_phase: 4,
                matched: 1,
                fault: Fault::None,
                at: 24901,
                occurrence: 1,
                cancelled_before: false,
                options: saved(),
                existing_receipt: false,
            }
        }
    }
    struct Outcome {
        result: ResultSummary,
        requests: Vec<(u16, Value)>,
        connected: bool,
        journal_before: Option<Vec<u8>>,
        journal_after: Option<Vec<u8>>,
    }
    async fn send_value(
        stream: &mut tokio::net::TcpStream,
        codec: &Codec,
        command: u16,
        value: &Value,
    ) -> bool {
        let bytes =
            codec::encode_fields(&codec.schema.recv[&command.to_string()], value, 0).unwrap();
        stream
            .write_all(&codec::frame(command, &bytes).unwrap())
            .await
            .is_ok()
    }
    fn zero_fields(fields: &[Field]) -> Value {
        Value::Object(
            fields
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
                .collect(),
        )
    }
    fn namespace_fault(codec: &Codec, command: u16, value: &mut Value, namespace: &str) {
        if command == 24940 {
            value["rid"] = json!(1);
            value["srv_id"] = json!(namespace);
            value["name"] = json!("Fixture Namespace");
            return;
        }
        let key = match command {
            20201 | 24301 => "f_list",
            24901 => "rand_list",
            24911 => "arena_elite_rank",
            24200 => "defense",
            24213 => "ranks",
            20220 | 20221 | 24308 | 24309 | 12900 => "rank_list",
            _ => panic!("no player namespace fixture for {command}"),
        };
        let fields = &codec.schema.recv[&command.to_string()]
            .iter()
            .find(|field| field.name == key)
            .unwrap()
            .fields;
        let mut row = zero_fields(fields);
        row["rid"] = json!(1);
        row["srv_id"] = json!(namespace);
        row["name"] = json!("Fixture Namespace");
        for field in ["idx", "rank", "pos", "hp_max"] {
            if row.get(field).is_some() {
                row[field] = json!(1);
            }
        }
        value[key] = json!([row]);
    }
    async fn run(scenario: Scenario) -> Outcome {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let calls = Arc::new(Mutex::new(vec![]));
        let seen = calls.clone();
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let server_scenario = scenario.clone();
        let server = tokio::spawn(async move {
            let scenario = server_scenario;
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            if stream.read_exact(&mut preamble).await.is_err() {
                return;
            }
            assert_eq!(preamble, crate::transport::PREAMBLE);
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut counts = BTreeMap::new();
            let mut native_base = NOW;
            let mut native_at = std::time::Instant::now();
            let mut initialized = false;
            while let Ok(size) = stream.read_u32().await {
                let mut bytes = vec![0; size as usize];
                if stream.read_exact(&mut bytes).await.is_err() {
                    break;
                }
                let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                if command == 1197 {
                    continue;
                }
                assert!(
                    command == 1199 || READ_COMMANDS.contains(&command),
                    "gameplay write {command}"
                );
                let mut cursor = 0;
                let values = codec::decode_fields(
                    &codec.schema.send[&command.to_string()],
                    &bytes[2..],
                    &mut cursor,
                    0,
                )
                .unwrap();
                assert_eq!(cursor, bytes.len() - 2);
                if command != 1199 {
                    assert_eq!(read_for(command, &values).values().unwrap(), values);
                } else {
                    assert_eq!(values, json!({}));
                }
                seen.lock().unwrap().push((command, values.clone()));
                let occurrence = counts.entry(command).or_insert(0usize);
                *occurrence += 1;
                let fault = if command == scenario.at && *occurrence == scenario.occurrence {
                    scenario.fault
                } else {
                    Fault::None
                };
                if [Fault::Eof, Fault::Cancel].contains(&fault) {
                    if fault == Fault::Cancel {
                        server_cancel.cancel();
                    }
                    break;
                }
                if fault == Fault::Timeout {
                    continue;
                }
                if command == 1199 && !initialized {
                    initialized = true;
                    let mut role = contract()["nativeFixtures"]["role"].clone();
                    role["gid"] = json!(scenario.guild_id);
                    role["guild_lev"] = json!(scenario.guild_level);
                    match scenario.initial_role {
                        InitialRole::WrongRole => role["rid"] = json!(8),
                        InitialRole::WrongServer => role["srv_id"] = json!("ns_301"),
                        InitialRole::WrongName => role["name"] = json!("Other"),
                        _ => {}
                    }
                    if scenario.initial_role != InitialRole::Missing {
                        let mut body =
                            codec::encode_fields(&codec.schema.recv["10301"], &role, 0).unwrap();
                        if [InitialRole::Truncated, InitialRole::InvalidThenAssets]
                            .contains(&scenario.initial_role)
                        {
                            body.pop();
                        }
                        if scenario.initial_role == InitialRole::Tail {
                            body.push(123);
                        }
                        if stream
                            .write_all(&codec::frame(10301, &body).unwrap())
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    if let Some(level) = scenario.level {
                        let mut assets = contract()["nativeFixtures"]["assets"].clone();
                        assets["lev"] = json!(level);
                        if !send_value(&mut stream, &codec, 10302, &assets).await {
                            break;
                        }
                    }
                    if scenario.evict_cache {
                        for _ in 0..140 {
                            if !send_value(
                                &mut stream,
                                &codec,
                                10306,
                                &json!({"power":1,"max_power":2}),
                            )
                            .await
                            {
                                return;
                            }
                        }
                    }
                }
                if command == 1199 {
                    let time = native_base + native_at.elapsed().as_secs() as i64;
                    if !send_value(&mut stream, &codec, 1199, &json!({"time":time})).await {
                        break;
                    }
                    continue;
                }
                let mut value = fixture(command);
                match command {
                    10905 => value["world_lev"] = json!(scenario.world),
                    10906 => value["open_day"] = json!(scenario.day),
                    20201 if scenario.arena_robots => {
                        value =
                            contract()["nativeFixtures"]["arenaRobotOpponents"]["value"].clone();
                    }
                    24900 => {
                        value["state"] = json!(scenario.elite_state);
                        value["period"] = json!(scenario.period);
                        value["zone_id"] = json!(scenario.zone);
                    }
                    24905 => value["state"] = json!(scenario.matching),
                    24911 => {
                        value["period"] = values["period"].clone();
                        value["zone_id"] = values["zone_id"].clone();
                    }
                    24940 => value["period"] = values["period"].clone(),
                    24312 => value["code"] = json!(scenario.ladder),
                    24204 => {
                        value["status"] = json!(scenario.guild_phase);
                        value["flag"] = json!(scenario.matched);
                    }
                    12900 => {
                        for key in ["type", "start", "num", "is_cluster"] {
                            value[key] = values[key].clone();
                        }
                    }
                    _ => {}
                }
                match fault {
                    Fault::NewDay | Fault::ClockBack => {
                        let time = if fault == Fault::NewDay {
                            NOW + 86400
                        } else {
                            NOW - 100
                        };
                        native_base = time;
                        native_at = std::time::Instant::now();
                        if !send_value(&mut stream, &codec, 1199, &json!({"time":time})).await {
                            break;
                        }
                    }
                    Fault::WrongRole
                    | Fault::WrongServer
                    | Fault::WrongName
                    | Fault::ChangedGuild
                    | Fault::BadRole
                    | Fault::BadRoleTail => {
                        let mut role = contract()["nativeFixtures"]["role"].clone();
                        match fault {
                            Fault::WrongRole => role["rid"] = json!(8),
                            Fault::WrongServer => role["srv_id"] = json!("ns_301"),
                            Fault::WrongName => role["name"] = json!("Other"),
                            Fault::ChangedGuild => role["gid"] = json!(78),
                            _ => {}
                        }
                        let mut body =
                            codec::encode_fields(&codec.schema.recv["10301"], &role, 0).unwrap();
                        if fault == Fault::BadRole {
                            body.pop();
                        }
                        if fault == Fault::BadRoleTail {
                            body.push(1);
                        }
                        if stream
                            .write_all(&codec::frame(10301, &body).unwrap())
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    Fault::ChangedLevel | Fault::BadAssets => {
                        let mut assets = contract()["nativeFixtures"]["assets"].clone();
                        assets["lev"] = json!(89);
                        let mut body =
                            codec::encode_fields(&codec.schema.recv["10302"], &assets, 0).unwrap();
                        if fault == Fault::BadAssets {
                            body.pop();
                        }
                        if stream
                            .write_all(&codec::frame(10302, &body).unwrap())
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    Fault::PartialList => value["type"] = json!(1),
                    Fault::DuplicatePlayer => {
                        let row = value["f_list"][0].clone();
                        value["f_list"].as_array_mut().unwrap().push(row);
                    }
                    Fault::EmptyNamespace
                    | Fault::WhitespaceNamespace
                    | Fault::ControlNamespace => {
                        let namespace = match fault {
                            Fault::EmptyNamespace => "",
                            Fault::WhitespaceNamespace => " ",
                            _ => "ns_\n300",
                        };
                        namespace_fault(&codec, command, &mut value, namespace);
                    }
                    Fault::ZeroOpponentId => value["f_list"][0]["rid"] = json!(0),
                    Fault::EmptyOpponentName => value["f_list"][0]["name"] = json!(""),
                    Fault::DuplicatePosition => {
                        value["f_list"][1]["idx"] = value["f_list"][0]["idx"].clone()
                    }
                    Fault::DuplicateIdentity => {
                        value["f_list"][1]["rid"] = value["f_list"][0]["rid"].clone()
                    }
                    Fault::WrongRank => {
                        value["is_cluster"] = json!(1 - number(&values, "is_cluster"))
                    }
                    Fault::WrongPeriod => value["period"] = json!(number(&values, "period") + 1),
                    Fault::WrongZone => value["zone_id"] = json!(number(&values, "zone_id") + 1),
                    Fault::OutOfWindowRank => value["arena_elite_rank"][0]["rank"] = json!(50),
                    Fault::UnknownGate => {
                        let field = if command == 24312 {
                            "code"
                        } else if command == 24204 {
                            "status"
                        } else {
                            "state"
                        };
                        value[field] = json!(99);
                    }
                    Fault::ChangedGate => {
                        let field = if command == 24312 {
                            "code"
                        } else if command == 10905 {
                            "world_lev"
                        } else if command == 10906 {
                            "open_day"
                        } else if command == 24204 {
                            "flag"
                        } else {
                            "state"
                        };
                        value[field] = json!(if command == 24905 {
                            1 - number(&value, "state")
                        } else {
                            0
                        });
                    }
                    Fault::ChangedState => value["period"] = json!(scenario.period + 1),
                    Fault::TimerIncrease => {
                        value[if command == 24900 {
                            "state_time"
                        } else {
                            "end_time"
                        }] = json!(101)
                    }
                    Fault::TimerJump => {
                        value[if command == 24900 {
                            "state_time"
                        } else {
                            "end_time"
                        }] = json!(0)
                    }
                    _ => {}
                }
                let mut body =
                    codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
                        .unwrap();
                if fault == Fault::Tail {
                    body.push(42);
                }
                if fault == Fault::Truncated {
                    body.pop();
                }
                if stream
                    .write_all(&codec::frame(command, &body).unwrap())
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });
        let session = Session::connect(
            address,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("readonly.sqlite3");
        if scenario.existing_receipt {
            let db = rusqlite::Connection::open(&path).unwrap();
            db.execute_batch("CREATE TABLE free_reward_receipts (
                id TEXT PRIMARY KEY, identity TEXT NOT NULL, task TEXT NOT NULL, action TEXT NOT NULL,
                cycle TEXT NOT NULL, day INTEGER NOT NULL, state TEXT NOT NULL, before_json TEXT NOT NULL,
                after_json TEXT, created INTEGER NOT NULL, updated INTEGER NOT NULL);
                INSERT INTO free_reward_receipts VALUES ('original-unknown','fixture','goldtouch',
                'PointGold','original-cycle',20759,'attempted','{}',NULL,1,1);").unwrap();
        }
        let journal_before = std::fs::read(&path).ok();
        let journal = Journal::new(&path);
        if scenario.cancelled_before {
            cancel.cancel();
        }
        let identity = "a".repeat(64);
        let engine = Engine::new(&session, &journal, &identity, &cancel).unwrap();
        let result = engine.pvp_overview(scenario.options, &role()).await;
        let connected = session.is_connected();
        session.close().await;
        server.await.unwrap();
        let requests = calls.lock().unwrap().clone();
        let journal_after = std::fs::read(&path).ok();
        assert_eq!(
            journal_before, journal_after,
            "read-only overview touched gameplay receipts"
        );
        Outcome {
            result,
            requests,
            connected,
            journal_before,
            journal_after,
        }
    }
    fn codes(outcome: &Outcome) -> Vec<u16> {
        outcome
            .requests
            .iter()
            .map(|(command, _)| *command)
            .collect()
    }
    fn business_codes(outcome: &Outcome) -> Vec<u16> {
        codes(outcome)
            .into_iter()
            .filter(|command| *command != 1199)
            .collect()
    }

    #[test]
    fn pvp_complete_options_preserve_selected_order_flags_and_ignore_opaque_fields() {
        for value in [json!(null),json!([]),json!({"fight":0}),json!({"dry_run":"false"}),json!({"only":null}),json!({"only":["arena","arena"]}),json!({"only":["unknown"]}),json!({"show_rank":0})] {assert!(Options::from_saved(&value).is_err(),"{value}");}
        let raw=json!({"fight":true,"dry_run":false,"show_rank":false,"only":["guildwar","arena","ladder","elitematch"],"opaque":{"false":false,"zero":0,"null":null}});
        let before=raw.clone();let parsed=Options::from_saved(&raw).unwrap();assert!(parsed.writes());assert!(!parsed.show_rank);assert_eq!(parsed.keys(),["guildwar","arena","ladder","elitematch"]);assert_eq!(raw,before);
        assert_eq!(Options::from_saved(&json!({})).unwrap().keys(),["arena","elitematch","ladder","guildwar"]);
        for key in parsed.keys(){let read=parsed.read_mode(key).unwrap();assert!(!read.writes());assert_eq!(read.keys(),[key]);}
    }
    #[tokio::test]
    async fn pvp_complete_selected_order_and_rank_disabled_use_native_reads_without_other_modes() {
        let options=Options::from_saved(&json!({"fight":false,"dry_run":false,"only":["ladder","arena"],"show_rank":false})).unwrap();
        let outcome=run(Scenario{options,..Scenario::default()}).await;
        assert_eq!(outcome.result.kind,Kind::Queried,"{}",outcome.result.detail);
        let commands=business_codes(&outcome);assert!(commands.contains(&24301)&&commands.contains(&20201));
        assert!(commands.iter().position(|c|*c==24301).unwrap()<commands.iter().position(|c|*c==20201).unwrap());
        assert!(!commands.iter().any(|c|[24900,24204,12900,20220,20221,24308,24309].contains(c)));assert_eq!(outcome.result.done,0);
    }
    #[test]
    fn original_python_baselines_are_retained_separately_and_native_codec_bytes_match() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let contract = contract();
        assert_eq!(
            contract["originalPythonBaselines"]
                .as_array()
                .unwrap()
                .len(),
            12
        );
        assert_eq!(contract["syntheticOnly"], true);
        assert_eq!(contract["accountDataIncluded"], false);
        for case in contract["originalPythonBaselines"].as_array().unwrap() {
            assert_eq!(case["done"], 0);
            for row in case["transcript"].as_array().unwrap() {
                let command = row["command"].as_u64().unwrap() as u16;
                assert!(READ_COMMANDS.contains(&command));
                assert_eq!(
                    hex::encode(codec.encode(command, &row["values"]).unwrap()),
                    row["requestHex"]
                );
                if !row["reply"].is_null() && schema(&codec, command, &row["reply"]).is_ok() {
                    let bytes = codec::encode_fields(
                        &codec.schema.recv[&command.to_string()],
                        &row["reply"],
                        0,
                    )
                    .unwrap();
                    assert_eq!(hex::encode(&bytes), row["replyHex"]);
                    assert_eq!(codec.decode(command, &bytes).unwrap().data, row["reply"]);
                }
            }
        }
        for (command, row) in contract["nativeFixtures"]["replies"].as_object().unwrap() {
            let command: u16 = command.parse().unwrap();
            let bytes =
                codec::encode_fields(&codec.schema.recv[&command.to_string()], &row["value"], 0)
                    .unwrap();
            assert_eq!(hex::encode(&bytes), row["hex"]);
            assert_eq!(codec.decode(command, &bytes).unwrap().data, row["value"]);
        }
        let robots = &contract["nativeFixtures"]["arenaRobotOpponents"];
        let bytes = codec::encode_fields(&codec.schema.recv["20201"], &robots["value"], 0).unwrap();
        assert_eq!(hex::encode(&bytes), robots["hex"]);
        assert_eq!(codec.decode(20201, &bytes).unwrap().data, robots["value"]);
        validate(&codec, Read::ArenaOpponents, &robots["value"]).unwrap();
        assert_eq!(rules().unwrap().arena.personal_level, 8);
        assert_eq!(rules().unwrap().elite.personal_level, 90);
        assert_eq!(rules().unwrap().elite.world_level, 90);
        assert_eq!(rules().unwrap().ladder.personal_level, 40);
        assert_eq!(rules().unwrap().guildwar.guild_level, 3);
        assert_eq!(rules().unwrap().guildwar.open_day_exclusive, 3);
    }
    #[test]
    fn full_native_schema_including_signed_fields_nested_arrays_and_namespaces_is_strict() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        for (read, mut value, field) in [
            (Read::ArenaState, fixture(20200), "ref_time"),
            (Read::LadderState, fixture(24300), "combat_time"),
            (Read::EliteState, fixture(24900), "score"),
            (Read::EliteState, fixture(24900), "zone_id"),
        ] {
            for bad in [
                json!(true),
                json!("1"),
                json!(2147483648u64),
                json!(-2147483649i64),
            ] {
                value[field] = bad;
                assert!(validate(&codec, read, &value).is_err());
            }
            for good in [i32::MIN, 0, i32::MAX] {
                value[field] = json!(good);
                assert!(validate(&codec, read, &value).is_ok(), "{field}={good}");
            }
        }
        for mut value in [fixture(20201), fixture(20201), fixture(20201)] {
            value["f_list"][0]["p_list"] = json!([{"pos":1,"bid":2}]);
            assert!(validate(&codec, Read::ArenaOpponents, &value).is_err());
            value = fixture(20201);
            value["f_list"][0]["extra"] = json!(1);
            assert!(validate(&codec, Read::ArenaOpponents, &value).is_err());
        }
        let mut record = fixture(24940);
        assert_ne!(number(&record, "rid"), role().rid);
        assert!(validate(&codec, Read::EliteRecord { period: 5 }, &record).is_ok());
        record["period"] = json!(6);
        assert!(validate(&codec, Read::EliteRecord { period: 5 }, &record).is_err());
        assert!(Read::EliteRanks {
            period: 5,
            zone: u32::MAX
        }
        .values()
        .is_err());
        assert!(Read::EliteRecord { period: 0 }.values().is_err());
    }
    #[tokio::test]
    async fn all_four_native_panels_use_only_fixed_reads_and_preserve_exact_bodies() {
        let outcome = run(Scenario::default()).await;
        assert_eq!(
            outcome.result.kind,
            Kind::Queried,
            "{}",
            outcome.result.detail
        );
        assert_eq!(outcome.result.done, 0);
        assert_eq!(outcome.result.remaining_rewards, 0);
        assert!(outcome.connected);
        assert!(outcome.journal_before.is_none() && outcome.journal_after.is_none());
        assert!(outcome.result.detail.contains("4/4"));
        assert_eq!(
            outcome.result.evidence.last().unwrap()["confirmedQueries"],
            32
        );
        assert_eq!(
            business_codes(&outcome),
            vec![
                20200, 20201, 20220, 20221, 12900, 20200, 10905, 24900, 24905, 24901, 24911, 24940,
                12900, 24900, 24905, 10905, 24312, 24300, 24301, 24308, 24309, 12900, 24312, 24300,
                10906, 24204, 24200, 24213, 12900, 24205, 24204, 10906
            ]
        );
        assert_eq!(codes(&outcome).first(), Some(&1199));
        for mode in MODES {
            assert!(outcome
                .requests
                .contains(&(12900, Read::Rank(mode).values().unwrap())));
        }
        assert!(outcome.requests.contains(&(
            24911,
            json!({"period":5,"zone_id":2,"start_rank":1,"end_rank":10})
        )));
        assert!(outcome.requests.contains(&(24940, json!({"period":5}))));
        let observations = &outcome.result.observations;
        assert!(observations
            .iter()
            .any(|row| row.label == "精英賽匹配" && row.detail.contains("60 秒")));
        assert!(observations
            .iter()
            .any(|row| row.label == "精英賽个人记录" && row.detail.contains("Strongest Rival")));
        assert!(observations.iter().any(|row| row.label == "公會戰防守"
            && row.detail.contains("已用挑战 1")
            && row.detail.contains("空位 1")));
        assert!(observations
            .iter()
            .any(|row| row.label == "跨服天梯" && row.detail.contains("刷新冷却 0")));
    }
    #[tokio::test]
    async fn arena_native_robot_namespace_and_real_player_remain_exact_over_real_tcp() {
        let outcome = run(Scenario {
            arena_robots: true,
            ..Scenario::default()
        })
        .await;
        assert_eq!(
            outcome.result.kind,
            Kind::Queried,
            "{}",
            outcome.result.detail
        );
        assert_eq!(outcome.result.done, 0);
        assert!(outcome.connected);
        assert!(outcome.journal_after.is_none());
        let list = outcome
            .result
            .evidence
            .iter()
            .find(|row| row["command"] == 20201)
            .unwrap();
        assert_eq!(list["confirmed"], true);
        let opponents = rows(&list["reply"], "f_list");
        assert_eq!(opponents.len(), 3);
        assert_eq!(
            (
                number(&opponents[0], "rid"),
                string(&opponents[0], "srv_id")
            ),
            (1, "")
        );
        assert_eq!(
            (
                number(&opponents[1], "rid"),
                string(&opponents[1], "srv_id")
            ),
            (2, "")
        );
        assert_eq!(string(&opponents[2], "srv_id"), "ns_301");
        assert_ne!(string(&opponents[2], "srv_id"), role().server_id);
        assert!(outcome
            .result
            .observations
            .iter()
            .any(|row| row.label == "競技場对手"
                && row.detail.contains("机器人 2")
                && row.detail.contains("玩家 1")));
    }
    #[tokio::test]
    async fn arena_robot_exception_preserves_names_ids_unique_positions_and_exact_empty_namespace()
    {
        for fault in [
            Fault::WhitespaceNamespace,
            Fault::ControlNamespace,
            Fault::ZeroOpponentId,
            Fault::EmptyOpponentName,
            Fault::DuplicatePosition,
            Fault::DuplicateIdentity,
            Fault::PartialList,
        ] {
            let outcome = run(Scenario {
                arena_robots: true,
                fault,
                at: 20201,
                ..Scenario::default()
            })
            .await;
            assert_eq!(
                outcome.result.kind,
                Kind::Failed,
                "{fault:?}:{}",
                outcome.result.detail
            );
            assert_eq!(business_codes(&outcome).last(), Some(&20201));
            assert!(outcome
                .result
                .evidence
                .iter()
                .any(|row| row["command"] == 20201 && row["confirmed"] == false));
            assert!(!outcome
                .result
                .observations
                .iter()
                .any(|row| row.label == "競技場对手"));
        }
    }
    #[tokio::test]
    async fn robot_namespace_exception_never_leaks_into_sibling_pvp_player_routes() {
        for at in [
            20220, 20221, 24901, 24911, 24940, 24301, 24308, 24309, 24200, 24213, 12900,
        ] {
            for fault in [
                Fault::EmptyNamespace,
                Fault::WhitespaceNamespace,
                Fault::ControlNamespace,
            ] {
                let outcome = run(Scenario {
                    arena_robots: true,
                    fault,
                    at,
                    ..Scenario::default()
                })
                .await;
                assert_eq!(
                    outcome.result.kind,
                    Kind::Failed,
                    "{fault:?}@{at}:{}",
                    outcome.result.detail
                );
                assert_eq!(business_codes(&outcome).last(), Some(&at));
                assert!(outcome
                    .result
                    .evidence
                    .iter()
                    .any(|row| row["command"] == 20201 && row["confirmed"] == true));
                assert!(outcome
                    .result
                    .evidence
                    .iter()
                    .any(|row| row["command"] == at && row["confirmed"] == false));
                assert!(outcome.journal_after.is_none());
            }
        }
    }
    #[tokio::test]
    async fn unsupported_execution_and_pre_cancel_fail_before_clock_or_gameplay_io() {
        for scenario in [
            Scenario {
                options: Options {
                    fight: true,dry:false,show_rank:true,modes:MODES,count:4,
                },
                ..Scenario::default()
            },
            Scenario {
                cancelled_before: true,
                ..Scenario::default()
            },
        ] {
            let outcome = run(scenario).await;
            assert_eq!(outcome.result.kind, Kind::Failed);
            assert!(outcome.requests.is_empty());
            assert!(outcome.journal_after.is_none());
        }
        let outcome = run(Scenario {
            options: Options {
                fight: true,dry:true,show_rank:true,modes:MODES,count:4,
            },
            ..Scenario::default()
        })
        .await;
        assert_eq!(outcome.result.kind, Kind::Queried);
        assert_eq!(outcome.result.done, 0);
    }
    #[tokio::test]
    async fn native_personal_level_boundaries_precede_every_mode_query() {
        for level in [1, 7, 8, 39, 40, 89, 90] {
            let outcome = run(Scenario {
                level: Some(level),
                guild_id: 0,
                ..Scenario::default()
            })
            .await;
            assert_ne!(
                outcome.result.kind,
                Kind::Failed,
                "level {level}:{}",
                outcome.result.detail
            );
            let commands = codes(&outcome);
            assert_eq!(commands.contains(&20200), level >= 8);
            assert_eq!(commands.contains(&24312), level >= 40);
            assert_eq!(commands.contains(&10905), level >= 90);
            assert_eq!(commands.contains(&24900), level >= 90);
            assert!(!commands
                .iter()
                .any(|command| (24200..24300).contains(command)));
        }
    }
    #[tokio::test]
    async fn world_gate_requires_positive_current_data_and_closed_matching_keeps_season_reads() {
        for world in [0, 89, 90] {
            let outcome = run(Scenario {
                world,
                ..Scenario::default()
            })
            .await;
            assert_eq!(codes(&outcome).contains(&24900), world >= 90);
            if world == 0 {
                assert_eq!(outcome.result.kind, Kind::Failed);
            } else {
                assert_eq!(
                    outcome.result.kind,
                    Kind::Queried,
                    "{}",
                    outcome.result.detail
                );
            }
            if world == 90 {
                assert!(codes(&outcome).contains(&24940));
                assert!(outcome
                    .result
                    .observations
                    .iter()
                    .any(|row| row.label == "精英賽匹配" && row.detail.contains("暂停匹配")));
            }
        }
        let closed = run(Scenario {
            elite_state: 0,
            ..Scenario::default()
        })
        .await;
        assert_eq!(closed.result.kind, Kind::Queried);
        for command in [24905, 24901, 24911, 24940] {
            assert!(!codes(&closed).contains(&command));
        }
        assert!(codes(&closed).contains(&24900));
    }
    #[tokio::test]
    async fn interrupted_or_malformed_world_preflight_never_sends_any_elite_command() {
        for fault in [
            Fault::Eof,
            Fault::Cancel,
            Fault::Tail,
            Fault::Truncated,
            Fault::NewDay,
        ] {
            let outcome = run(Scenario {
                fault,
                at: 10905,
                ..Scenario::default()
            })
            .await;
            assert_eq!(
                outcome.result.kind,
                Kind::Failed,
                "{fault:?}:{}",
                outcome.result.detail
            );
            assert_eq!(business_codes(&outcome).last(), Some(&10905));
            assert!(!codes(&outcome)
                .iter()
                .any(|command| (24900..25000).contains(command)));
            assert!(outcome
                .result
                .observations
                .iter()
                .any(|row| row.label == "競技場"));
            assert!(outcome
                .result
                .evidence
                .iter()
                .any(|row| row["command"] == 10905 && row["confirmed"] == false));
        }
    }
    #[tokio::test]
    async fn interrupted_or_malformed_open_day_preflight_never_sends_any_guildwar_command() {
        for fault in [
            Fault::Eof,
            Fault::Cancel,
            Fault::Tail,
            Fault::Truncated,
            Fault::NewDay,
        ] {
            let outcome = run(Scenario {
                fault,
                at: 10906,
                ..Scenario::default()
            })
            .await;
            assert_eq!(
                outcome.result.kind,
                Kind::Failed,
                "{fault:?}:{}",
                outcome.result.detail
            );
            assert_eq!(business_codes(&outcome).last(), Some(&10906));
            assert!(!codes(&outcome)
                .iter()
                .any(|command| (24200..24300).contains(command)));
            assert!(outcome
                .result
                .observations
                .iter()
                .any(|row| row.label == "跨服天梯"));
            assert!(outcome
                .result
                .evidence
                .iter()
                .any(|row| row["command"] == 10906 && row["confirmed"] == false));
        }
    }
    #[tokio::test]
    async fn period_zero_and_signed_negative_zone_omit_only_unavailable_parameterized_reads() {
        for (period, zone, rank, record) in [
            (0, 2, false, false),
            (5, -1, false, true),
            (5, i32::MIN, false, true),
            (5, 0, true, true),
            (5, i32::MAX, true, true),
        ] {
            let outcome = run(Scenario {
                period,
                zone,
                ..Scenario::default()
            })
            .await;
            assert_eq!(
                outcome.result.kind,
                Kind::Queried,
                "{}",
                outcome.result.detail
            );
            assert_eq!(codes(&outcome).contains(&24911), rank);
            assert_eq!(codes(&outcome).contains(&24940), record);
            assert!(codes(&outcome).contains(&24901));
        }
    }
    #[tokio::test]
    async fn guild_native_membership_level_and_strict_open_day_are_checked_before_242xx() {
        for (guild_id, guild_level, day, day_query, guild_query) in [
            (0, 0, 4, false, false),
            (77, 2, 4, false, false),
            (77, 3, 0, true, false),
            (77, 3, 3, true, false),
            (77, 3, 4, true, true),
        ] {
            let outcome = run(Scenario {
                guild_id,
                guild_level,
                day,
                ..Scenario::default()
            })
            .await;
            assert_eq!(
                outcome.result.kind,
                Kind::Queried,
                "{}",
                outcome.result.detail
            );
            assert_eq!(codes(&outcome).contains(&10906), day_query);
            assert_eq!(codes(&outcome).contains(&24204), guild_query);
        }
    }
    #[tokio::test]
    async fn closed_ladder_and_guild_showing_or_unmatched_modes_never_probe_unavailable_defense() {
        let closed = run(Scenario {
            ladder: 0,
            ..Scenario::default()
        })
        .await;
        assert_eq!(closed.result.kind, Kind::Queried);
        for command in [24300, 24301, 24308, 24309] {
            assert!(!codes(&closed).contains(&command));
        }
        for status in 1..=5 {
            for flag in 0..=1 {
                let outcome = run(Scenario {
                    guild_phase: status,
                    matched: flag,
                    ..Scenario::default()
                })
                .await;
                assert_eq!(
                    outcome.result.kind,
                    Kind::Queried,
                    "{}",
                    outcome.result.detail
                );
                let commands = codes(&outcome);
                assert_eq!(
                    commands.contains(&24200),
                    status >= 4 && flag == 1,
                    "phase {status}, flag {flag}"
                );
                assert_eq!(commands.contains(&24213), status >= 4 && flag == 1);
                assert_eq!(commands.contains(&24205), status >= 3);
            }
        }
    }
    #[tokio::test]
    async fn missing_bad_or_wrong_current_role_and_assets_fail_without_any_pvp_probe() {
        for initial_role in [
            InitialRole::Missing,
            InitialRole::Truncated,
            InitialRole::Tail,
            InitialRole::WrongRole,
            InitialRole::WrongServer,
            InitialRole::WrongName,
            InitialRole::InvalidThenAssets,
        ] {
            let outcome = run(Scenario {
                initial_role,
                ..Scenario::default()
            })
            .await;
            assert_eq!(
                outcome.result.kind,
                Kind::Failed,
                "{initial_role:?}:{}",
                outcome.result.detail
            );
            assert_eq!(codes(&outcome), vec![1199]);
        }
        for level in [None, Some(0)] {
            let outcome = run(Scenario {
                level,
                ..Scenario::default()
            })
            .await;
            assert_eq!(outcome.result.kind, Kind::Failed);
            assert_eq!(codes(&outcome), vec![1199]);
        }
        let evicted = run(Scenario {
            evict_cache: true,
            ..Scenario::default()
        })
        .await;
        assert_eq!(
            evicted.result.kind,
            Kind::Queried,
            "{}",
            evicted.result.detail
        );
    }
    #[tokio::test]
    async fn wrong_rank_season_zone_full_list_markers_and_duplicate_players_are_failures() {
        for (fault, at) in [
            (Fault::WrongRank, 12900),
            (Fault::WrongPeriod, 24911),
            (Fault::WrongZone, 24911),
            (Fault::WrongPeriod, 24940),
            (Fault::PartialList, 20201),
            (Fault::OutOfWindowRank, 24911),
            (Fault::PartialList, 24301),
            (Fault::DuplicatePlayer, 20201),
            (Fault::DuplicatePlayer, 24301),
            (Fault::UnknownGate, 24312),
            (Fault::UnknownGate, 24905),
            (Fault::UnknownGate, 24204),
        ] {
            let outcome = run(Scenario {
                fault,
                at,
                ..Scenario::default()
            })
            .await;
            assert_eq!(
                outcome.result.kind,
                Kind::Failed,
                "{fault:?}@{at}:{}",
                outcome.result.detail
            );
            assert_eq!(outcome.result.done, 0);
            assert!(outcome
                .result
                .evidence
                .iter()
                .any(|row| row["command"] == at && row["confirmed"] == false));
        }
    }
    #[tokio::test]
    async fn elite_rank_fifty_is_rejected_for_native_one_to_ten_request_over_real_tcp() {
        let outcome = run(Scenario {
            fault: Fault::OutOfWindowRank,
            at: 24911,
            ..Scenario::default()
        })
        .await;
        assert_eq!(
            outcome.result.kind,
            Kind::Failed,
            "{}",
            outcome.result.detail
        );
        assert_eq!(business_codes(&outcome).last(), Some(&24911));
        assert!(outcome.requests.contains(&(
            24911,
            json!({"period":5,"zone_id":2,"start_rank":1,"end_rank":10})
        )));
        assert!(outcome
            .result
            .evidence
            .iter()
            .any(|row| row["command"] == 24911
                && row["reply"]["arena_elite_rank"][0]["rank"] == 50
                && row["confirmed"] == false));
        assert!(!outcome
            .result
            .observations
            .iter()
            .any(|row| row.label == "精英賽分区排行"));
    }
    #[tokio::test]
    async fn changed_exact_role_name_fails_before_later_queries_even_with_same_rid_and_server() {
        let outcome = run(Scenario {
            fault: Fault::WrongName,
            at: 24901,
            ..Scenario::default()
        })
        .await;
        assert_eq!(
            outcome.result.kind,
            Kind::Failed,
            "{}",
            outcome.result.detail
        );
        assert_eq!(business_codes(&outcome).last(), Some(&24901));
        assert!(outcome
            .result
            .evidence
            .iter()
            .any(|row| row["command"] == 24901 && row["confirmed"] == false));
        assert!(!outcome
            .result
            .observations
            .iter()
            .any(|row| row.label == "精英賽个人记录"));
    }
    #[tokio::test]
    async fn partial_reads_survive_eof_timeout_cancel_and_malformed_packet_without_any_retry() {
        for fault in [
            Fault::Eof,
            Fault::Timeout,
            Fault::Cancel,
            Fault::Tail,
            Fault::Truncated,
        ] {
            let outcome = run(Scenario {
                fault,
                at: 24901,
                ..Scenario::default()
            })
            .await;
            assert_eq!(
                outcome.result.kind,
                Kind::Failed,
                "{fault:?}:{}",
                outcome.result.detail
            );
            assert_eq!(outcome.result.done, 0);
            assert_eq!(
                codes(&outcome)
                    .iter()
                    .filter(|command| **command == 24901)
                    .count(),
                1
            );
            assert!(!codes(&outcome).contains(&24911));
            assert!(!codes(&outcome).contains(&24312));
            assert!(outcome
                .result
                .observations
                .iter()
                .any(|row| row.label == "競技場"));
            assert!(outcome
                .result
                .observations
                .iter()
                .any(|row| row.label == "精英賽" && row.state == ObservationState::Failed));
            assert!(outcome
                .result
                .evidence
                .iter()
                .any(|row| row["command"] == 20221 && row["confirmed"] == true));
            if [Fault::Eof, Fault::Timeout, Fault::Cancel].contains(&fault) {
                assert!(!outcome.connected);
            }
        }
    }
    #[tokio::test]
    async fn changed_role_day_level_membership_or_new_invalid_push_halts_after_the_current_read() {
        for fault in [
            Fault::WrongRole,
            Fault::WrongServer,
            Fault::WrongName,
            Fault::ChangedGuild,
            Fault::ChangedLevel,
            Fault::BadRole,
            Fault::BadRoleTail,
            Fault::BadAssets,
            Fault::NewDay,
            Fault::ClockBack,
        ] {
            let outcome = run(Scenario {
                fault,
                at: 24901,
                ..Scenario::default()
            })
            .await;
            assert_eq!(
                outcome.result.kind,
                Kind::Failed,
                "{fault:?}:{}",
                outcome.result.detail
            );
            assert_eq!(business_codes(&outcome).last(), Some(&24901));
            assert!(!outcome
                .result
                .observations
                .iter()
                .any(|row| row.label == "精英賽个人记录"));
            assert!(outcome
                .result
                .evidence
                .iter()
                .any(|row| row["command"] == 24901 && row["confirmed"] == false));
        }
    }
    #[tokio::test]
    async fn changed_gates_or_cycles_reject_only_unpublished_mode_and_preserve_confirmed_prefix() {
        for (fault, at) in [
            (Fault::ChangedGate, 24312),
            (Fault::ChangedGate, 10905),
            (Fault::ChangedGate, 10906),
            (Fault::ChangedGate, 24204),
            (Fault::ChangedGate, 24905),
            (Fault::ChangedState, 24900),
            (Fault::TimerIncrease, 24900),
            (Fault::TimerJump, 24900),
            (Fault::TimerIncrease, 24905),
            (Fault::TimerJump, 24905),
        ] {
            let outcome = run(Scenario {
                fault,
                at,
                occurrence: 2,
                ..Scenario::default()
            })
            .await;
            assert_eq!(
                outcome.result.kind,
                Kind::Failed,
                "{fault:?}@{at}:{}",
                outcome.result.detail
            );
            assert!(outcome
                .result
                .observations
                .iter()
                .any(|row| row.label == "競技場"));
            assert_eq!(outcome.result.done, 0);
            assert!(outcome
                .result
                .evidence
                .iter()
                .any(|row| row["snapshotAccepted"] == false));
        }
    }
    #[tokio::test]
    async fn existing_unknown_receipts_are_untouched_by_success_failures_and_restart_queries() {
        for fault in [Fault::None, Fault::Eof, Fault::Tail] {
            let outcome = run(Scenario {
                fault,
                at: 24901,
                existing_receipt: true,
                ..Scenario::default()
            })
            .await;
            assert!(outcome.journal_before.is_some());
            assert_eq!(outcome.journal_before, outcome.journal_after);
            assert_eq!(
                codes(&outcome)
                    .iter()
                    .filter(|command| **command == 24901)
                    .count(),
                1
            );
            assert_eq!(outcome.result.kind == Kind::Queried, fault == Fault::None);
        }
    }
    #[tokio::test]
    async fn original_python_read_wire_transcripts_replay_through_native_codec_and_local_tcp() {
        let original = contract();
        for case in original["originalPythonBaselines"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|case| {
                [
                    "default",
                    "all-open",
                    "elite-rest",
                    "negative-zone",
                    "period-zero",
                ]
                .contains(&case["name"].as_str().unwrap())
            })
        {
            let script = case["transcript"].as_array().unwrap().clone();
            let expected = script.clone();
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                stream.set_nodelay(true).unwrap();
                let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
                stream.read_exact(&mut preamble).await.unwrap();
                for row in script {
                    let bytes = loop {
                        let size = stream.read_u32().await.unwrap();
                        let mut bytes = vec![0; size as usize];
                        stream.read_exact(&mut bytes).await.unwrap();
                        if u16::from_be_bytes([bytes[0], bytes[1]]) != 1197 {
                            break bytes;
                        }
                    };
                    assert_eq!(
                        u16::from_be_bytes([bytes[0], bytes[1]]) as u64,
                        row["command"].as_u64().unwrap()
                    );
                    assert_eq!(
                        hex::encode(&bytes[2..]),
                        row["requestHex"].as_str().unwrap()
                    );
                    let response = hex::decode(row["replyHex"].as_str().unwrap()).unwrap();
                    stream
                        .write_all(
                            &codec::frame(row["command"].as_u64().unwrap() as u16, &response)
                                .unwrap(),
                        )
                        .await
                        .unwrap();
                }
                let mut probe = [0; 1];
                let _ = stream.read(&mut probe).await;
            });
            let cancel = CancellationToken::new();
            let codec = Arc::new(Codec::new(crate::PROTOCOL).unwrap());
            let session = Session::connect(address, codec.clone(), &cancel)
                .await
                .unwrap();
            for row in expected {
                let command = row["command"].as_u64().unwrap() as u16;
                let reply = session
                    .request(
                        &codec,
                        RequestSpec {
                            command,
                            expected: command,
                            effect: Effect::ReadOnly,
                            timeout: Duration::from_secs(1),
                        },
                        &row["values"],
                        &cancel,
                    )
                    .await
                    .unwrap();
                assert_eq!(reply.data.as_ref(), Some(&row["reply"]));
                assert!(reply.tail.is_empty());
            }
            session.close().await;
            server.await.unwrap();
        }
    }
}
