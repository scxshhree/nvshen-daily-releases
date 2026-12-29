use super::*;

#[derive(Deserialize)]
struct GiftItem {
    #[serde(alias = "item_id")]
    item_bid: u32,
    item_num: u32,
}
#[derive(Deserialize)]
struct GiftReward {
    reward_id: u32,
    state: u8,
    item_list: Vec<GiftItem>,
}
#[derive(Deserialize)]
struct Gift {
    gift_id: u32,
    charge_id: u32,
    reward_list: Vec<GiftReward>,
}
#[derive(Deserialize)]
struct MythGifts {
    gift_list: Vec<Gift>,
}
#[derive(Deserialize)]
struct TimedGift {
    #[serde(flatten)]
    gift: Gift,
    end_time: u32,
}
#[derive(Deserialize)]
struct Monday {
    end_time: u32,
    reward_list: Vec<MondayReward>,
}
#[derive(Deserialize)]
struct MondayReward {
    state: u8,
    item_list: Vec<GiftItem>,
}
#[derive(Deserialize)]
struct Growth {
    list: Vec<GrowthProduct>,
}
#[derive(Deserialize)]
struct GrowthProduct {
    id: u32,
    price: u32,
    charge_id: u32,
    limit_type: u8,
    buy_num: u32,
    limit_num: u32,
    end_time: u32,
    res_name: String,
    award_list: Vec<GiftItem>,
}
fn items(rows: Vec<GiftItem>) -> Result<Vec<Reward>, String> {
    if rows.is_empty()
        || rows.len() > 1000
        || rows.iter().any(|i| i.item_bid == 0 || i.item_num == 0)
    {
        return Err("礼包奖励明细无效".into());
    }
    Ok(rewards(
        rows.into_iter()
            .map(|i| Item {
                bid: i.item_bid,
                num: i.item_num,
            })
            .collect(),
    ))
}
fn state(value: u8) -> Result<&'static str, String> {
    match value {
        0 => Ok("未达成"),
        1 => Ok("可领取"),
        2 => Ok("已领取"),
        _ => Err("礼包领取状态无效".into()),
    }
}
pub(super) fn price(id: u32, channel: Channel) -> Result<String, String> {
    let row = &native_config()["charges"][id.to_string()];
    if id == 0 || row["id"].as_u64() != Some(id.into()) {
        return Err(format!("支付编号 {id} 的客户端价格未收录"));
    }
    let value = row["value"]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .ok_or("礼包价格无效")?;
    Ok(money(value, channel))
}
fn absolute_expiry(snapshot: &mut Snapshot, expires: u32) -> Result<(), String> {
    if expires != 0 {
        if expires <= snapshot.server_time {
            return Err("礼包期限已结束，请重新发现活动".into());
        }
        snapshot.expires_at = Some(
            snapshot
                .expires_at
                .map_or(expires, |prior| prior.min(expires)),
        );
    }
    Ok(())
}
fn gift(snapshot: &mut Snapshot, value: Gift, channel: Channel) -> Result<(), String> {
    if value.gift_id == 0 || value.reward_list.len() > 30 {
        return Err("礼包身份或天数无效".into());
    }
    let cost = price(value.charge_id, channel)?;
    let mut ids = HashSet::new();
    for reward in value.reward_list {
        if reward.reward_id == 0 || !ids.insert(reward.reward_id) {
            return Err("礼包奖励天数无效或重复".into());
        }
        snapshot.rows.push(Row {
            aim: reward.reward_id,
            label: Some(format!(
                "礼包 {} · 第 {} 天",
                value.gift_id, reward.reward_id
            )),
            condition: format!("购买价格：{cost}；购买后第 {} 天奖励", reward.reward_id),
            status: state(reward.state)?.into(),
            rewards: items(reward.item_list)?,
        });
    }
    Ok(())
}
pub(super) fn apply(snapshot: &mut Snapshot, value: Value, channel: Channel) -> Result<(), String> {
    match snapshot.route {
        Route::MythGift => {
            let data: MythGifts =
                serde_json::from_value(value).map_err(|_| "神話首充详情不完整")?;
            let mut ids = HashSet::new();
            if data.gift_list.len() > 30 {
                return Err("神話首充礼包数量异常".into());
            }
            for entry in data.gift_list {
                if !ids.insert(entry.gift_id) {
                    return Err("神話首充礼包重复".into());
                }
                gift(snapshot, entry, channel)?;
            }
            snapshot.observations.push(Observation {
                label: "领取条件".into(),
                state: ObservationState::Info,
                detail: plain(
                    native_config()["mythFirstChargeRule"]
                        .as_str()
                        .ok_or("神話首充规则缺失")?,
                ),
            });
        }
        Route::FirstGift | Route::HonorGift => {
            let data: TimedGift =
                serde_json::from_value(value).map_err(|_| "特权礼包详情不完整")?;
            absolute_expiry(snapshot, data.end_time)?;
            gift(snapshot, data.gift, channel)?;
        }
        Route::Monday => {
            if value["closed"] == true
                && value["availability"]["id"] == 621
                && value["availability"]["status"] == 0
            {
                snapshot.observations.push(Observation {
                    label: "开放条件".into(),
                    state: ObservationState::Info,
                    detail: "週一補給当前个人入口未开放；每週一开放，活动当日领取".into(),
                });
                return Ok(());
            }
            let data: Monday = serde_json::from_value(value).map_err(|_| "週一補給详情不完整")?;
            if data.end_time == 0 || data.reward_list.len() != 3 {
                return Err("週一補給期限或三档奖励未确认".into());
            }
            let expiry = snapshot.server_time.saturating_add(data.end_time);
            snapshot.expires_at = Some(
                snapshot
                    .expires_at
                    .map_or(expiry, |prior| prior.min(expiry)),
            );
            for (i, reward) in data.reward_list.into_iter().enumerate() {
                snapshot.rows.push(Row {
                    aim: i as u32 + 1,
                    label: None,
                    condition: format!("週一开放，当日领取；本轮第 {} 档補給", i + 1),
                    status: state(reward.state)?.into(),
                    rewards: items(reward.item_list)?,
                });
            }
        }
        Route::GrowthGift => {
            let data: Growth = serde_json::from_value(value).map_err(|_| "成長自選详情不完整")?;
            let mut ids = HashSet::new();
            if data.list.len() > 1000 {
                return Err("成長自選商品数量异常".into());
            }
            for product in data.list {
                if product.id == 0
                    || !ids.insert(product.id)
                    || product.charge_id == 0
                    || !(1..=4).contains(&product.limit_type)
                    || product.buy_num > product.limit_num
                {
                    return Err("成長自選商品、限购或支付身份无效".into());
                }
                if product.limit_type != 4 {
                    absolute_expiry(snapshot, product.end_time)?;
                }
                let limit =
                    ["", "日限购", "周限购", "月限购", "永久限购"][product.limit_type as usize];
                snapshot.rows.push(Row {
                    aim: product.id,
                    label: Some(plain(&product.res_name)).filter(|s| !s.is_empty()),
                    condition: format!(
                        "购买价格：{}；{limit}：剩余 {} / {}",
                        money(product.price, channel),
                        product.limit_num - product.buy_num,
                        product.limit_num
                    ),
                    status: if product.buy_num == product.limit_num {
                        "已购完"
                    } else if product.price == 0 {
                        "可领取"
                    } else {
                        "可购买"
                    }
                    .into(),
                    rewards: items(product.award_list)?,
                });
            }
        }
        _ => return Err("活动礼包路由不符".into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::snapshot;
    use super::*;
    #[test]
    fn gift_days_and_prices_are_channel_specific_and_reject_duplicates_or_unknown_charges() {
        let mut s = snapshot();
        s.route = Route::MythGift;
        let data = json!({"gift_list":[{"gift_id":1,"charge_id":9438,"reward_list":[
            {"reward_id":1,"state":1,"item_list":[{"item_bid":3,"item_num":100}]},
            {"reward_id":2,"state":0,"item_list":[{"item_bid":10004,"item_num":1}]}]}]});
        apply(&mut s, data.clone(), Channel::H365).unwrap();
        assert_eq!(s.rows.len(), 2);
        assert_eq!(s.rows[0].status, "可领取");
        assert!(s.rows[0].condition.contains("2400 H币"));
        assert!(s.rows[1].condition.contains("第 2 天"));
        for (key, val) in [("charge_id", json!(999999)), ("gift_id", json!(0))] {
            let mut bad = data.clone();
            bad["gift_list"][0][key] = val;
            assert!(apply(&mut s, bad, Channel::Gjx).is_err());
        }
        let mut bad = data;
        bad["gift_list"][0]["reward_list"][1]["reward_id"] = json!(1);
        assert!(apply(&mut s, bad, Channel::Gjx).is_err());
    }
    #[test]
    fn monday_status_and_growth_limits_prices_expiry_follow_distinct_native_models() {
        let mut s = snapshot();
        s.route = Route::Monday;
        let row = json!({"state":2,"item_list":[{"item_id":3,"item_num":10}]});
        apply(
            &mut s,
            json!({"end_time":600,"reward_list":[row.clone(),row.clone(),row]}),
            Channel::Gjx,
        )
        .unwrap();
        assert_eq!(s.rows[0].status, "已领取");
        s.rows.clear();
        s.route = Route::GrowthGift;
        let data = json!({"list":[{"id":1,"price":7,"charge_id":9438,"limit_type":4,"buy_num":1,
            "limit_num":3,"end_time":0,"res_name":"<b>礼包</b>","award_list":[{"item_id":3,"item_num":100}]}]});
        apply(&mut s, data.clone(), Channel::H365).unwrap();
        assert!(s.rows[0].condition.contains("100 H币"));
        assert!(s.rows[0].condition.contains("永久限购：剩余 2 / 3"));
        assert_eq!(s.rows[0].label.as_deref(), Some("礼包"));
        for (key, val) in [
            ("buy_num", json!(4)),
            ("limit_type", json!(0)),
            ("award_list", json!([])),
        ] {
            let mut bad = data.clone();
            bad["list"][0][key] = val;
            assert!(apply(&mut s, bad, Channel::Gjx).is_err());
        }
    }
}
