"""Present native activity prices and progress without inferring missing costs."""

import math
from html import unescape
import re


def plain_text(value):
    return " ".join(unescape(re.sub(r"<[^>]*>", " ", str(value or ""))).split())


def channel_money(value, channel):
    # Literal conversions from common/money_tool.lua, not an exchange-rate quote.
    if channel == "gjx":
        return f"${math.ceil(value / 7)}"
    if channel == "h365":
        return f"{value * 100 // 7} H币"
    if channel == "lsj":
        return f"{value * 30 // 7} 车票"
    if channel == "jgg":
        return f"{58 if value == 7 else value * 50 // 7} OP币"
    if channel == "gk":
        return f"{value * 10} HoneyP"
    if channel == "erolabs":
        return f"{value * 10} ECoin"
    return f"{value}（原始金额，当前渠道单位未收录）"


def condition_text(event, snapshot, row, channel=None):
    text = plain_text(row.get("aim_str"))
    args = {item["aim_args_key"]: item for item in row.get("aim_args", [])}
    values = {key: item["aim_args_val"] for key, item in args.items()}
    parts = [text] if text else []
    panel, bid = event.get("panel_type"), event.get("bid")
    if 27 in values:
        parts.append("购买价格：" + channel_money(values[27], channel))
    elif 33 in values and values[33] > 0:
        parts.append(f"需购买礼包（支付编号 {values[33]}，价格未返回）")
    if 19 in values and 20 in values:
        name = snapshot.get("itemNames", {}).get(values[19], f"道具 {values[19]}")
        parts.append(f"消耗 {name} × {values[20]}")
    if 4 in values:
        total, current = values[4], values.get(5)
        label = "限购次数" if panel in (5, 104, 111, 127, 132, 160) else "进度"
        parts.append(f"{label}：{current}/{total}" if current is not None else f"{label}：{total}")
    if 6 in values and 4 in values:
        parts.append(f"已完成：{values[6]}/{values[4]}")
    if "累計充值" in text or "累计充值" in text:
        parts = [part.replace("累計充值", "原始充值档位").replace("累计充值", "原始充值档位")
                 for part in parts]
        parts.append("充值目标：" + channel_money(row["aim"], channel))
        parts.append("当前累计：" + channel_money(snapshot["finish"], channel))
    if bid == 991036:
        parts.append(f"第 {row['aim']} 天奖励")
        if 38 in values:
            parts.append("补签尚需充值：" + channel_money(values[38], channel))
    for key in (34,):
        if key in args and plain_text(args[key].get("aim_args_str")):
            parts.append(plain_text(args[key]["aim_args_str"]))
    if not parts:
        parts.append(f"档位 {row['aim']}：服务端未提供获取条件")
    return "；".join(dict.fromkeys(parts))
