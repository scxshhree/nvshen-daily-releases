use super::*;
use crate::festivalclaim::reward_tiers as activity_reward_tiers;

fn relative(snapshot: &mut Snapshot, seconds: u32) -> Result<(), String> {
    if seconds == 0 {
        return Err("活动专用查询未确认有效期限".into());
    }
    let expires = snapshot.server_time.saturating_add(seconds);
    snapshot.expires_at = Some(
        snapshot
            .expires_at
            .map_or(expires, |prior| prior.min(expires)),
    );
    Ok(())
}
fn pairs(rows: Vec<[u32; 2]>) -> Result<Vec<Reward>, String> {
    if rows.is_empty() || rows.len() > 1000 || rows.iter().any(|i| i.contains(&0)) {
        return Err("活动奖励配置为空或无效".into());
    }
    Ok(rewards(
        rows.into_iter()
            .map(|[bid, num]| Item { bid, num })
            .collect(),
    ))
}
fn info(snapshot: &mut Snapshot, label: &str, detail: String) {
    snapshot.observations.push(Observation {
        label: label.into(),
        state: ObservationState::Info,
        detail,
    });
}

pub(super) async fn read_aili_trial(
    session: &Session,
    scope: &crate::run_scope::RunScope,
    constraints: &crate::run_scope::Constraints,
    cancel: &CancellationToken,
) -> Result<Value, String> {
    let codec = crate::codec::Codec::new(crate::PROTOCOL).map_err(|_| "协议目录不可用")?;
    let overview = super::super::request(session, &codec, 25400, json!({}), cancel).await?;
    scope
        .prepare(session, constraints, cancel)
        .await
        .map_err(|cause| format!("阿璃试炼角色、日期或批次已变化：{cause}"))?;
    let boss = super::super::request(session, &codec, 25401, json!({}), cancel).await?;
    Ok(json!({"overview":overview,"boss":boss}))
}

fn aili_trial(snapshot: &mut Snapshot, value: Value) -> Result<(), String> {
    #[derive(Deserialize)]
    struct Overview {
        order: u8,
    }
    #[derive(Deserialize)]
    struct Boss {
        order: u8,
        score: u32,
        rank: u32,
        count: u8,
        buy_count: u8,
        hp_per: u32,
        award_info: Vec<Claimed>,
    }
    #[derive(Deserialize)]
    struct Claimed {
        award_id: u32,
    }
    #[derive(Deserialize)]
    struct Trial {
        overview: Overview,
        boss: Boss,
    }
    let Trial { overview, boss } =
        serde_json::from_value(value).map_err(|_| "阿璃试炼状态不完整")?;
    let mut ids = HashSet::new();
    if boss.hp_per > 100_000
        || boss.award_info.len() > 1000
        || boss.award_info.iter().any(|row| row.award_id == 0 || !ids.insert(row.award_id))
    {
        return Err("阿璃试炼首领状态或奖励档位无效".into());
    }

    snapshot.finish = boss.score;
    info(snapshot, "试炼彩星", boss.score.to_string());
    info(snapshot, "全服排名", if boss.rank == 0 { "未上榜".into() } else { boss.rank.to_string() });
    info(snapshot, "通关层数", overview.order.to_string());
    info(snapshot, "当前关卡", boss.order.to_string());
    info(snapshot, "首领剩余生命", format!("{:.3}%", f64::from(boss.hp_per) / 1000.0));
    info(snapshot, "剩余挑战次数", boss.count.to_string());
    info(snapshot, "已购买挑战次数", boss.buy_count.to_string());
    let tiers = &activity_reward_tiers().aili;
    if ids.iter().any(|id| !tiers.iter().any(|tier| tier.id == *id)) {
        info(snapshot, "积分奖励", "当前奖励配置未收录，仅显示已领取档位".into());
        snapshot.rows = boss.award_info.into_iter().map(|row| Row {
            aim: row.award_id,
            label: None,
            condition: "积分奖励".into(),
            status: "已领取".into(),
            rewards: vec![],
        }).collect();
        snapshot.rows.sort_by_key(|row| row.aim);
        return Ok(());
    }
    let next = tiers.iter().find(|tier| !ids.contains(&tier.id)).map(|tier| tier.id);
    snapshot.rows = tiers.iter().map(|tier| {
        let status = if ids.contains(&tier.id) {
            "已领取"
        } else if boss.score < tier.progress {
            "未达成"
        } else if Some(tier.id) == next {
            "可领取"
        } else {
            "先领前档"
        };
        Ok(Row {
            aim: tier.id,
            label: None,
            condition: format!("试炼彩星 {} / {}", boss.score, tier.progress),
            status: status.into(),
            rewards: pairs(tier.rewards.clone())?,
        })
    }).collect::<Result<_, String>>()?;
    Ok(())
}

fn treasure_dial(snapshot: &mut Snapshot, value: Value) -> Result<(), String> {
    let (fields, awards) = crate::free_rewards::treasure_progress(&value)?;
    let progress = value["num"].as_u64().ok_or("夺宝奇兵缺少累计次数")?;
    let level = value["holiday_lev"].as_u64().ok_or("夺宝奇兵缺少活动等级")?;
    let mut rows = Vec::new();
    let mut unmatched = 0;
    for (aim, status) in awards {
        let mut matching = activity_reward_tiers().treasure.iter().filter(|cfg| {
            cfg.tier.id == aim && (u64::from(cfg.level[0])..=u64::from(cfg.level[1])).contains(&level)
        });
        let Some(cfg) = matching.next() else {
            unmatched += 1;
            continue;
        };
        if matching.next().is_some() {
            return Err("夺宝奇兵当前等级的奖励档位不唯一".into());
        }
        rows.push(Row {
            aim,
            label: None,
            condition: format!("累计抽取 {progress} / {} 次", cfg.tier.progress),
            status,
            rewards: pairs(cfg.tier.rewards.clone())?,
        });
    }
    snapshot.observations.extend(fields);
    if unmatched > 0 {
        info(snapshot, "奖励档位", format!("{unmatched} 档未匹配当前等级配置"));
    }
    rows.sort_by_key(|row| row.aim);
    snapshot.rows = rows;
    Ok(())
}

fn partner(bid: u32) -> String {
    native_config()["partnerNames"][bid.to_string()]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| {
            if bid == 0 {
                "未选择伙伴".into()
            } else {
                format!("未收录伙伴（{bid}）")
            }
        })
}
#[derive(Deserialize)]
pub(super) struct CompositeGroup {
    group_id: u32,
    function_id: u32,
    holiday_id: u32,
    partner_id: u32,
    prop_id: u32,
    draw_one: Vec<[u32; 2]>,
    draw_ten: Vec<[u32; 2]>,
    daily_limit: u32,
    hit_cnt: u32,
}
pub(super) fn composite_group(event: &Activity) -> Result<CompositeGroup, String> {
    let cfg: CompositeGroup = serde_json::from_value(
        native_config()["compositeGroups"][event.cli_type.to_string()].clone(),
    )
    .map_err(|_| "主题活动当前分组未收录")?;
    if cfg.group_id == 0
        || cfg.group_id > 255
        || cfg.holiday_id != event.bid
        || cfg.function_id != event.cli_type
        || cfg.partner_id == 0
        || cfg.prop_id == 0
        || cfg.draw_one.len() != 1
        || cfg.draw_ten.len() != 1
        || cfg.draw_one[0].contains(&0)
        || cfg.draw_ten[0].contains(&0)
        || cfg.daily_limit == 0
        || cfg.hit_cnt == 0
    {
        return Err("主题活动配置与当前入口不符".into());
    }
    Ok(cfg)
}
pub(super) async fn read_composite(
    session: &Session,
    event: &Activity,
    cancel: &CancellationToken,
) -> Result<Value, String> {
    let cfg = composite_group(event)?;
    let codec = crate::codec::Codec::new(crate::PROTOCOL).map_err(|_| "协议目录不可用")?;
    let mut state = serde_json::Map::new();
    for (key, cmd) in [
        ("time", 30400),
        ("draw", 30406),
        ("stars", 30401),
        ("exchange", 30410),
        ("gifts", 30416),
    ] {
        let value = super::super::request(
            session,
            &codec,
            cmd,
            json!({"group_id":cfg.group_id}),
            cancel,
        )
        .await?;
        state.insert(key.into(), value);
    }
    Ok(Value::Object(state))
}
#[derive(Deserialize)]
struct Stars {
    #[serde(alias = "choose_partner_star")]
    partner_star: u32,
    award_list: Vec<StarReward>,
}
#[derive(Deserialize)]
struct StarState {
    #[serde(flatten)]
    stars: Stars,
    end_time: u32,
    choose_partner_bid: u32,
    islock: u8,
}
#[derive(Deserialize)]
struct StarReward {
    star: u32,
    free_itemid: u32,
    free_num: u32,
    free_state: u8,
    own_award_list: Vec<OwnReward>,
    chagerid: u32,
    buy_state: u32,
    buy_times: u8,
    limit_buy: u8,
}
#[derive(Deserialize)]
struct OwnReward {
    own_itemid: u32,
    own_num: u32,
}
fn stars(
    snapshot: &mut Snapshot,
    state: Stars,
    name: &str,
    locked: Option<bool>,
    channel: Channel,
) -> Result<(), String> {
    let mut seen = HashSet::new();
    if state.award_list.len() > 100 {
        return Err("升星奖励档数异常".into());
    }
    for row in state.award_list {
        if row.star == 0
            || !seen.insert(row.star)
            || row.free_state > 2
            || row.buy_state > 2
            || row.buy_times > row.limit_buy
        {
            return Err("升星档位、领取状态或限购次数无效".into());
        }
        let condition = format!("{name}升至 {} 星；当前 {} 星", row.star, state.partner_star);
        snapshot.rows.push(Row {
            aim: row.star,
            label: Some(format!("{}星 · 免费升星奖励", row.star)),
            condition: format!(
                "{condition}{}",
                if locked.is_some() {
                    "；需锁定所选伙伴"
                } else {
                    ""
                }
            ),
            status: match row.free_state {
                2 => "已领取",
                1 if locked == Some(false) => "待锁定伙伴",
                1 => "可领取",
                _ => "未达成",
            }
            .into(),
            rewards: pairs(vec![[row.free_itemid, row.free_num]])?,
        });
        snapshot.rows.push(Row {
            aim: row.star,
            label: Some(format!("{}星 · 升星礼包", row.star)),
            condition: format!(
                "{condition}；购买价格：{}；剩余限购：{} / {}",
                gifts::price(row.chagerid, channel)?,
                row.limit_buy - row.buy_times,
                row.limit_buy
            ),
            status: if row.buy_times == row.limit_buy || row.buy_state == 2 {
                "已购完"
            } else if row.buy_state == 0 {
                "未解锁"
            } else {
                "可购买"
            }
            .into(),
            rewards: pairs(
                row.own_award_list
                    .into_iter()
                    .map(|i| [i.own_itemid, i.own_num])
                    .collect(),
            )?,
        });
    }
    Ok(())
}
#[derive(Deserialize)]
struct Diy {
    end_time: u32,
    state: u8,
    selected_id: u32,
    gift_list: Vec<DiyReward>,
}
#[derive(Deserialize)]
struct DiyReward {
    gift_id: u32,
    item_bid: u32,
    item_num: u32,
}
fn diy(snapshot: &mut Snapshot, value: Value, channel: Channel) -> Result<(), String> {
    let data: Diy = serde_json::from_value(value).map_err(|_| "單筆豪禮详情不完整")?;
    relative(snapshot, data.end_time)?;
    if data.state > 2 || data.gift_list.len() > 1000 {
        return Err("單筆豪禮状态或奖励数无效".into());
    }
    let mut ids = HashSet::new();
    let selected = data.selected_id;
    let threshold = if snapshot.event.reward_title.is_empty()
        || snapshot.event.reward_title == "diy_charge_bg_1"
    {
        format!(
            "活动期间单笔充值 {}，累计充值不计入",
            gifts::price(9305, channel)?
        )
    } else {
        "活动期间单笔充值达指定金额，累计充值不计入（当前横幅金额未收录）".into()
    };
    for row in data.gift_list {
        if row.gift_id == 0 || !ids.insert(row.gift_id) {
            return Err("單筆豪禮奖励身份重复或无效".into());
        }
        snapshot.rows.push(Row {
            aim: row.gift_id,
            label: Some(format!(
                "自选奖励 {}{}",
                row.gift_id,
                if row.gift_id == selected {
                    " · 已选择"
                } else {
                    ""
                }
            )),
            condition: format!("{threshold}；本期仅可选择并领取一项"),
            status: if row.gift_id != selected {
                "未选择"
            } else {
                match data.state {
                    2 => "已领取",
                    1 => "可领取",
                    _ => "未达成",
                }
            }
            .into(),
            rewards: pairs(vec![[row.item_bid, row.item_num]])?,
        });
    }
    if selected != 0 && !ids.contains(&selected) {
        return Err("單筆豪禮所选奖励未在列表中".into());
    }
    info(
        snapshot,
        "领取规则",
        plain(
            native_config()["diyRule"]
                .as_str()
                .ok_or("單筆豪禮规则缺失")?,
        ),
    );
    Ok(())
}
#[derive(Deserialize)]
struct Fruit {
    end_time: u32,
    left_times: u32,
    left_must_times: u32,
    progress: u32,
    progress_rewards: Vec<ProgressClaim>,
}
#[derive(Deserialize)]
struct ProgressClaim {
    reward_id: u32,
}
#[derive(Deserialize)]
struct FruitReward {
    id: u32,
    progress: u32,
    rewards: Vec<[u32; 2]>,
}
fn fruit(snapshot: &mut Snapshot, value: Value) -> Result<(), String> {
    let data: Fruit = serde_json::from_value(value).map_err(|_| "模因祈願详情不完整")?;
    relative(snapshot, data.end_time)?;
    let constants = &native_config()["fruitConstants"];
    let val = |key: &str| {
        constants[key]["val"]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or("模因祈願规则无效")
    };
    let limit = val("limit_times")?;
    if data.left_times > limit || data.left_must_times > val("must_times")? {
        return Err("模因祈願余量与配置不符".into());
    }
    let cost = |key: &str| -> Result<String, String> {
        let pair: [u32; 2] = serde_json::from_value(constants[key]["val"].clone())
            .map_err(|_| "模因祈願消耗缺失")?;
        if pair.contains(&0) {
            return Err("模因祈願消耗无效".into());
        }
        Ok(format!(
            "{} × {}",
            crate::inventory::item_name(pair[0]),
            pair[1]
        ))
    };
    info(
        snapshot,
        "抽取条件",
        format!(
            "单抽优先消耗 {} × 1，十连消耗10个；道具不足时单抽消耗 {}，十连消耗 {}",
            crate::inventory::item_name(val("exclusive_prop")?),
            cost("draw_one")?,
            cost("draw_ten")?
        ),
    );
    info(
        snapshot,
        "抽取进度",
        format!(
            "今日剩余钻石次数：{}/{}；距保底剩余 {} 次；累计抽取 {} 次",
            data.left_times, limit, data.left_must_times, data.progress
        ),
    );
    let mut claimed = HashSet::new();
    for row in data.progress_rewards {
        if row.reward_id == 0 || !claimed.insert(row.reward_id) {
            return Err("模因祈願已领奖励重复或无效".into());
        }
    }
    let config: Vec<FruitReward> = serde_json::from_value(native_config()["fruitProgress"].clone())
        .map_err(|_| "模因祈願进度奖励缺失")?;
    let mut ids = HashSet::new();
    for row in config {
        if row.id == 0 || row.progress == 0 || !ids.insert(row.id) {
            return Err("模因祈願奖励配置无效".into());
        }
        let received = claimed.remove(&row.id);
        if received && data.progress < row.progress {
            return Err("模因祈願领奖状态与进度不符".into());
        }
        snapshot.rows.push(Row {
            aim: row.id,
            label: None,
            condition: format!("累计抽取 {} 次；当前 {} 次", row.progress, data.progress),
            status: if received {
                "已领取"
            } else if data.progress >= row.progress {
                "可领取"
            } else {
                "未达成"
            }
            .into(),
            rewards: pairs(row.rewards)?,
        });
    }
    if !claimed.is_empty() {
        return Err("模因祈願存在未收录领奖档位".into());
    }
    snapshot.finish = data.progress;
    Ok(())
}
#[derive(Deserialize)]
struct Pyramid {
    end_time: u32,
    list: Vec<PyramidClaim>,
    cnt: u32,
}
#[derive(Deserialize)]
struct PyramidClaim {
    id: u32,
}
fn pyramid(snapshot: &mut Snapshot, value: Value) -> Result<(), String> {
    let data: Pyramid = serde_json::from_value(value).map_err(|_| "盛典祈願详情不完整")?;
    relative(snapshot, data.end_time)?;
    let rows: BTreeMap<String, Vec<[u32; 2]>> = serde_json::from_value(
        native_config()["pyramidSlots"][snapshot.event.camp_id.to_string()].clone(),
    )
    .map_err(|_| "盛典祈願当前批次的奖励配置缺失")?;
    let mut claimed = HashSet::new();
    for row in data.list {
        if !claimed.insert(row.id) {
            return Err("盛典祈願已得奖励重复".into());
        }
    }
    if rows.len() != 10 || data.cnt > 10 || data.cnt as usize != claimed.len() {
        return Err("盛典祈願次数与已得奖励不符".into());
    }
    let cost: [u32; 2] =
        serde_json::from_value(native_config()["pyramidConstants"]["cost"]["val"].clone())
            .map_err(|_| "盛典祈願消耗配置缺失")?;
    if cost.contains(&0) {
        return Err("盛典祈願消耗无效".into());
    }
    info(
        snapshot,
        "祈願条件",
        format!(
            "首次免费，此后每次消耗 {} × {}；已祈願 {}/10 次",
            crate::inventory::item_name(cost[0]),
            cost[1],
            data.cnt
        ),
    );
    for (key, reward) in rows {
        let id: u32 = key.parse().map_err(|_| "盛典祈願奖励编号无效")?;
        let received = claimed.remove(&id);
        snapshot.rows.push(Row {
            aim: id,
            label: Some(format!("奖池奖励 {id}")),
            condition: "通过盛典祈願随机获得；10次可获得全部奖池奖励".into(),
            status: if received { "已获得" } else { "未获得" }.into(),
            rewards: pairs(reward)?,
        });
    }
    if !claimed.is_empty() {
        return Err("盛典祈願已得档位未在当前批次收录".into());
    }
    snapshot.finish = data.cnt;
    Ok(())
}
#[derive(Deserialize)]
struct CompositeDraw {
    group_id: u32,
    hit_cnt: u32,
    draw_cnt: u32,
}
#[derive(Deserialize)]
struct CompositeExchange {
    exchange_list: Vec<CompositeProduct>,
}
#[derive(Deserialize)]
struct CompositeProduct {
    id: u32,
    cnt: u32,
    item_bid1: u32,
    item_num1: u32,
    item_bid2: u32,
    item_num2: u32,
    name: String,
}
#[derive(Deserialize)]
struct CompositeGifts {
    gift_list: Vec<CompositeGift>,
}
#[derive(Deserialize)]
struct CompositeGift {
    id: u32,
    limit: u32,
    cnt: u32,
    price: u32,
    rewards: Vec<CompositeReward>,
    name: String,
}
#[derive(Deserialize)]
struct CompositeReward {
    item_id: u32,
    num: u32,
}
fn composite(snapshot: &mut Snapshot, value: Value, channel: Channel) -> Result<(), String> {
    let cfg = composite_group(&snapshot.event)?;
    let seconds = value["time"]["end_time"]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .ok_or("主题活动期限缺失")?;
    if seconds <= snapshot.server_time {
        return Err("主题活动期限已结束".into());
    }
    snapshot.expires_at = Some(
        snapshot
            .expires_at
            .map_or(seconds, |prior| prior.min(seconds)),
    );
    let draw: CompositeDraw =
        serde_json::from_value(value["draw"].clone()).map_err(|_| "主题招募状态不完整")?;
    if draw.group_id != cfg.group_id
        || draw.draw_cnt > cfg.daily_limit
        || draw.hit_cnt > cfg.hit_cnt
    {
        return Err("主题招募分组或余量与配置不符".into());
    }
    let cost = |v: [u32; 2]| format!("{} × {}", crate::inventory::item_name(v[0]), v[1]);
    info(snapshot,"招募条件",format!("{}；单抽优先消耗 {} × 1，十连消耗10个；道具不足时单抽 {}，十连 {}；今日剩余钻石次数 {}/{}；距保底 {} 次",
        partner(cfg.partner_id),crate::inventory::item_name(cfg.prop_id),cost(cfg.draw_one[0]),cost(cfg.draw_ten[0]),
        draw.draw_cnt,cfg.daily_limit,draw.hit_cnt));
    stars(
        snapshot,
        serde_json::from_value(value["stars"].clone()).map_err(|_| "主题升星详情不完整")?,
        &partner(cfg.partner_id),
        None,
        channel,
    )?;
    let exchange: CompositeExchange =
        serde_json::from_value(value["exchange"].clone()).map_err(|_| "主题兑换商品不完整")?;
    let mut ids = HashSet::new();
    for row in exchange.exchange_list {
        if row.id == 0 || !ids.insert(row.id) || row.item_bid1 == 0 || row.item_num1 == 0 {
            return Err("主题兑换商品、消耗或身份无效".into());
        }
        snapshot.rows.push(Row {
            aim: row.id,
            label: Some(format!("兑换 · {}", plain(&row.name))),
            condition: format!(
                "消耗 {}；剩余次数：{}",
                cost([row.item_bid1, row.item_num1]),
                row.cnt
            ),
            status: if row.cnt == 0 {
                "已兑完"
            } else {
                "可兑换"
            }
            .into(),
            rewards: pairs(vec![[row.item_bid2, row.item_num2]])?,
        });
    }
    let gifts: CompositeGifts =
        serde_json::from_value(value["gifts"].clone()).map_err(|_| "主题礼包详情不完整")?;
    ids.clear();
    for row in gifts.gift_list {
        if row.id == 0 && row.price != 0 || !ids.insert(row.id) || row.cnt > row.limit {
            return Err("主题礼包身份或限购无效".into());
        }
        snapshot.rows.push(Row {
            aim: row.id,
            label: Some(format!("礼包 · {}", plain(&row.name))),
            condition: format!(
                "购买价格：{}；剩余限购：{} / {}",
                money(row.price, channel),
                row.limit - row.cnt,
                row.limit
            ),
            status: if row.cnt == row.limit {
                "已购完"
            } else if row.price == 0 {
                "可领取"
            } else {
                "可购买"
            }
            .into(),
            rewards: pairs(
                row.rewards
                    .into_iter()
                    .map(|i| [i.item_id, i.num])
                    .collect(),
            )?,
        });
    }
    Ok(())
}
pub(super) fn apply(snapshot: &mut Snapshot, value: Value, channel: Channel) -> Result<(), String> {
    match snapshot.route {
        Route::Starup => {
            let data: StarState =
                serde_json::from_value(value).map_err(|_| "専屬升星详情不完整")?;
            if data.islock > 1 || data.end_time <= snapshot.server_time {
                return Err("専屬升星锁定状态或期限无效".into());
            }
            snapshot.expires_at = Some(
                snapshot
                    .expires_at
                    .map_or(data.end_time, |prior| prior.min(data.end_time)),
            );
            info(
                snapshot,
                "所选伙伴",
                format!(
                    "{}；{}星；{}",
                    partner(data.choose_partner_bid),
                    data.stars.partner_star,
                    if data.islock == 1 {
                        "已锁定"
                    } else {
                        "未锁定"
                    }
                ),
            );
            stars(
                snapshot,
                data.stars,
                &partner(data.choose_partner_bid),
                Some(data.islock == 1),
                channel,
            )
        }
        Route::Diy => diy(snapshot, value, channel),
        Route::Fruit => fruit(snapshot, value),
        Route::Pyramid => pyramid(snapshot, value),
        Route::Composite => composite(snapshot, value, channel),
        Route::AiliTrial => aili_trial(snapshot, value),
        Route::TreasureDial => treasure_dial(snapshot, value),
        _ => Err("活动专用路由不符".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::snapshot;
    use super::*;
    #[test]
    fn aili_only_marks_first_unclaimed_tier_and_never_guesses_unknown_config() {
        let mut s = snapshot();
        let mut data = json!({"overview":{"order":1},"boss":{"order":2,"score":2600,
            "rank":1,"count":2,"buy_count":0,"hp_per":100000,"award_info":[{"award_id":1}]}});
        aili_trial(&mut s, data.clone()).unwrap();
        assert_eq!(s.rows[0].status, "已领取");
        assert_eq!(s.rows[1].status, "可领取");
        assert_eq!(s.rows[2].status, "先领前档");
        assert_eq!(s.rows[4].status, "先领前档");
        assert_eq!(s.rows[5].status, "未达成");
        data["boss"]["award_info"] = json!([{"award_id":99}]);
        let mut unknown = snapshot();
        aili_trial(&mut unknown, data).unwrap();
        assert_eq!(unknown.rows.len(), 1);
        assert_eq!((unknown.rows[0].aim, unknown.rows[0].status.as_str()), (99, "已领取"));
        assert!(unknown.rows[0].rewards.is_empty());
    }

    #[test]
    fn treasure_keeps_wire_status_only_for_configured_tiers_at_the_current_level() {
        let mut s = snapshot();
        let mut data = json!({"num":150,"is_free":1,"holiday_lev":999,"left_diamond_cnt":0,
            "award_list":[{"id":1,"status":2},{"id":8,"status":1},{"id":99,"status":1}]});
        treasure_dial(&mut s, data.clone()).unwrap();
        assert_eq!(s.rows.iter().map(|row| (row.aim, row.status.as_str())).collect::<Vec<_>>(),
            [(1, "已领取"), (8, "可领取")]);
        assert_eq!(s.rows[1].condition, "累计抽取 150 / 150 次");
        data["holiday_lev"] = json!(1000);
        let mut outside = snapshot();
        treasure_dial(&mut outside, data).unwrap();
        assert!(outside.rows.is_empty());
        assert!(outside.observations.iter().any(|o| o.label == "奖励档位"));
    }

    fn star() -> Value {
        json!({"partner_star":10,"award_list":[{"star":10,"free_itemid":3,"free_num":100,
            "free_state":1,"own_award_list":[{"own_itemid":10004,"own_num":1}],
            "chagerid":9438,"buy_state":1,"buy_times":0,"limit_buy":1}]})
    }
    #[test]
    fn exclusive_stars_need_lock_but_composite_stars_do_not_and_paid_rewards_are_not_free() {
        let mut s = snapshot();
        stars(
            &mut s,
            serde_json::from_value(star()).unwrap(),
            "Fixture",
            Some(false),
            Channel::H365,
        )
        .unwrap();
        assert_eq!(s.rows[0].status, "待锁定伙伴");
        assert_eq!(s.rows[1].status, "可购买");
        assert!(s.rows[1].condition.contains("2400 H币"));
        s.rows.clear();
        stars(
            &mut s,
            serde_json::from_value(star()).unwrap(),
            "Fixture",
            None,
            Channel::Gjx,
        )
        .unwrap();
        assert_eq!(s.rows[0].status, "可领取");
        assert!(!s.rows[0].condition.contains("需锁定"));
        for (key, val) in [
            ("free_state", json!(3)),
            ("buy_times", json!(2)),
            ("free_num", json!(0)),
        ] {
            let mut bad = star();
            bad["award_list"][0][key] = val;
            assert!(stars(
                &mut s,
                serde_json::from_value(bad).unwrap(),
                "Fixture",
                None,
                Channel::Gjx
            )
            .is_err());
        }
    }
    #[test]
    fn diy_retains_exact_selection_single_payment_and_relative_expiry() {
        let mut s = snapshot();
        s.route = Route::Diy;
        let data = json!({"end_time":600,"state":1,"selected_id":2,"gift_list":[
            {"gift_id":1,"item_bid":3,"item_num":10},{"gift_id":2,"item_bid":10004,"item_num":1}]});
        apply(&mut s, data.clone(), Channel::H365).unwrap();
        assert_eq!(s.rows[0].status, "未选择");
        assert_eq!(s.rows[1].status, "可领取");
        assert!(s.rows[1].condition.contains("9300 H币"));
        assert!(s.rows[1].condition.contains("累计充值不计入"));
        assert_eq!(s.expires_at, Some(s.server_time + 600));
        let mut bad = data;
        bad["selected_id"] = json!(3);
        assert!(apply(&mut s, bad, Channel::H365).is_err());
    }
    #[test]
    fn random_pool_progress_and_pyramid_claims_do_not_become_guaranteed_free_rewards() {
        let mut s = snapshot();
        s.route = Route::Fruit;
        let data = json!({"end_time":600,"left_times":10,"left_must_times":70,"progress":150,
            "progress_rewards":[{"reward_id":1}]});
        apply(&mut s, data.clone(), Channel::Gjx).unwrap();
        assert_eq!(s.rows.len(), 7);
        assert_eq!(s.rows[0].status, "已领取");
        assert_eq!(s.rows[1].status, "可领取");
        assert_eq!(s.rows[2].status, "未达成");
        let mut bad = data;
        bad["left_times"] = json!(11);
        assert!(apply(&mut s, bad, Channel::Gjx).is_err());
        s = snapshot();
        s.route = Route::Pyramid;
        s.event.camp_id = 260137;
        apply(
            &mut s,
            json!({"end_time":600,"cnt":1,"list":[{"id":2}]}),
            Channel::Gjx,
        )
        .unwrap();
        assert_eq!(s.rows.len(), 10);
        assert_eq!(
            s.rows.iter().filter(|row| row.status == "已获得").count(),
            1
        );
        assert!(s.rows.iter().all(|row| row.status != "可领取"));
        assert!(apply(
            &mut s,
            json!({"end_time":600,"cnt":2,"list":[{"id":2}]}),
            Channel::Gjx
        )
        .is_err());
    }
    #[test]
    fn composite_binds_group_to_bid_and_keeps_exchange_remaining_separate_from_gift_used() {
        let mut s = snapshot();
        s.route = Route::Composite;
        s.event.bid = 997013;
        s.event.cli_type = 630;
        let data = json!({"time":{"end_time":s.server_time+600},"draw":{"group_id":3,"hit_cnt":200,"draw_cnt":10},
            "stars":star(),"exchange":{"exchange_list":[{"id":1,"cnt":2,"item_bid1":3,"item_num1":50,
                "item_bid2":10004,"item_num2":1,"name":"Fixture"}]},
            "gifts":{"gift_list":[{"id":0,"limit":3,"cnt":2,"price":0,
                "rewards":[{"item_id":3,"num":10}],"name":"Fixture"}]}});
        apply(&mut s, data.clone(), Channel::H365).unwrap();
        assert!(s.rows[2].condition.contains("剩余次数：2"));
        assert!(s.rows[3].condition.contains("剩余限购：1 / 3"));
        assert_eq!(s.rows[3].status, "可领取");
        let mut bad = data;
        bad["draw"]["group_id"] = json!(4);
        assert!(apply(&mut s, bad, Channel::Gjx).is_err());
        s.event.bid = 997015;
        assert!(composite_group(&s.event).is_err());
    }
    #[tokio::test]
    async fn composite_sends_only_five_ordered_group_scoped_queries() {
        use std::sync::Arc;
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            let codec = crate::codec::Codec::new(crate::PROTOCOL).unwrap();
            let mut commands = vec![];
            for (expected, value) in [
                (30400, json!({"end_time":600})),
                (
                    30406,
                    json!({"group_id":3,"hit_cnt":200,"draw_cnt":10,"rank_lists":[]}),
                ),
                (30401, star()),
                (30410, json!({"exchange_list":[]})),
                (30416, json!({"gift_list":[]})),
            ] {
                let (cmd, bytes) = loop {
                    let size = stream.read_u32().await.unwrap();
                    let mut bytes = vec![0; size as usize];
                    stream.read_exact(&mut bytes).await.unwrap();
                    let cmd = u16::from_be_bytes([bytes[0], bytes[1]]);
                    if cmd != 1197 {
                        break (cmd, bytes);
                    }
                };
                assert_eq!(cmd, expected);
                assert_eq!(&bytes[2..], &[3]);
                commands.push(cmd);
                let payload =
                    crate::codec::encode_fields(&codec.schema.recv[&cmd.to_string()], &value, 0)
                        .unwrap();
                stream
                    .write_all(&crate::codec::frame(cmd, &payload).unwrap())
                    .await
                    .unwrap();
            }
            commands
        });
        let cancel = CancellationToken::new();
        let session = Session::connect(
            addr,
            Arc::new(crate::codec::Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        let mut s = snapshot();
        s.event.bid = 997013;
        s.event.cli_type = 630;
        let value = read_composite(&session, &s.event, &cancel).await.unwrap();
        session.close().await;
        assert_eq!(value["draw"]["group_id"], 3);
        assert_eq!(
            server.await.unwrap(),
            vec![30400, 30406, 30401, 30410, 30416]
        );
    }
}
