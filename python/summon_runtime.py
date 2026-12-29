"""Native item lotteries with explicit budgets and one-send confirmation."""

from copy import deepcopy
from datetime import datetime, timedelta, timezone
import json
from pathlib import Path
import time

from daily_rewards_runtime import _PinnedClaimSession, _error, _options, _typed_reward_reply
from task_registry import TaskResult

NAMES = {"totem": "萬靈圖譜", "wish": "模因祈願"}


def load_rules(kind):
    from paths import res_path
    config = json.loads(Path(res_path("summon_cfg.json")).read_text(encoding="utf-8"))
    rule = config.get(kind)
    if config.get("schema") != 1 or not isinstance(rule, dict):
        raise ValueError("抽取配置缺失")
    required = {"bid", "item", "limit"} | (
        {"group", "exchangeSeconds"} if kind == "totem" else {"otherBid", "pity"})
    if any(type(rule.get(key)) is not int or not 0 < rule[key] <= 0xffffffff
           for key in required):
        raise ValueError("抽取活动、道具或次数配置无效")
    for key in ("single", "ten"):
        cost = rule.get(key)
        if (not isinstance(cost, list) or len(cost) != 2 or type(cost[0]) is not int
                or cost[0] != 3 or type(cost[1]) is not int or cost[1] <= 0):
            raise ValueError("抽取鑽石消耗配置无效")
    if kind == "totem" and (rule["group"] != 10 or rule["bid"] != 993066
                            or rule["exchangeSeconds"] != 86400):
        raise ValueError("萬靈圖譜卡池或兑换日配置不符")
    if kind == "wish" and (rule["bid"] != 993063 or rule["otherBid"] != 993064):
        raise ValueError("模因祈願卡池配置不符")
    return rule


def options(params):
    ps = _options(params, ("dry_run", "allow_items", "allow_diamonds"))
    count, rounds, payment, budget = (ps.get("times", 1), ps.get("rounds", 1),
                                      ps.get("use_type", 1), ps.get("max_diamonds", 0))
    if type(count) is not int or count not in (0, 1, 10):
        raise ValueError("每轮抽取次数必须为0、1或10")
    if type(rounds) is not int or not 0 <= rounds <= 20:
        raise ValueError("抽取轮数必须为0至20")
    if type(payment) is not int or payment not in (1, 2):
        raise ValueError("抽取消耗必须为道具或鑽石")
    if type(budget) is not int or not 0 <= budget <= 100000:
        raise ValueError("鑽石预算必须为0至100000")
    return dict(ps, times=count, rounds=rounds, use_type=payment, max_diamonds=budget)


def catalog(codec, reply, rule, kind):
    rows = _typed_reward_reply(codec, 16601, reply)["holiday_list"]
    bids = [row["bid"] for row in rows]
    if len(bids) != len(set(bids)) or any(bid <= 0 for bid in bids):
        raise ValueError("抽取活动目录身份重复或无效")
    current = next((row for row in rows if row["bid"] == rule["bid"]), None)
    if kind == "wish" and current and any(
            row["bid"] == rule["otherBid"] and row["remain_sec"] > 0 for row in rows):
        raise ValueError("模因祈願和轮换卡池同时开放，未猜测当前卡池")
    return deepcopy(current) if current else None


def native_state(codec, kind, reply, rule):
    command = 16603 if kind == "totem" else 29701
    value = deepcopy(_typed_reward_reply(codec, command, reply))
    if kind == "totem":
        if value["bid"] != rule["bid"] or len(value["args"]) < 2:
            raise ValueError("萬靈圖譜活动身份或卡池参数缺失")
        if value["args"][0]["args_val"] != rule["group"]:
            raise ValueError("萬靈圖譜当前卡池不是原生图腾组")
        remaining = value["args"][1]["args_val"]
    else:
        remaining = value["left_times"]
        ids = [row["reward_id"] for row in value["progress_rewards"]]
        if len(ids) != len(set(ids)):
            raise ValueError("模因祈願进度奖励重复")
        if value["end_time"] > 0 and not 1 <= value["left_must_times"] <= rule["pity"]:
            raise ValueError("模因祈願保底次数无效")
    if remaining > rule["limit"]:
        raise ValueError("抽取鑽石次数超出原生上限")
    return value


def remaining(kind, state):
    return state["args"][1]["args_val"] if kind == "totem" else state["left_times"]


def seconds_left(kind, state, rule):
    return (state["remain_sec"] - rule["exchangeSeconds"]
            if kind == "totem" else state["end_time"])


def same_progress(kind, before, after):
    if kind == "wish":
        return all(before[key] == after[key] for key in
                   ("left_times", "left_must_times", "progress", "progress_rewards"))
    return all(before[key] == after[key] for key in before if key != "remain_sec")


def confirm_progress(kind, before, after, count, payment, rule):
    if remaining(kind, after) != remaining(kind, before) - (count if payment == 2 else 0):
        raise ValueError("抽取后鑽石次数未独立确认，未重发")
    if kind == "wish":
        pity = (before["left_must_times"] - count - 1) % rule["pity"] + 1
        if (after["progress"] != before["progress"] + count
                or after["left_must_times"] != pity
                or after["progress_rewards"] != before["progress_rewards"]):
            raise ValueError("模因祈願抽取后进度或保底未独立确认，未重发")
    else:
        expected = deepcopy(before)
        expected["args"][1]["args_val"] -= count if payment == 2 else 0
        if not same_progress(kind, expected, after):
            raise ValueError("萬靈圖譜抽取后活动内容发生变化，未继续")


def run_summon(r, kind, params=None, log=None, stop=None):
    name = NAMES[kind]
    session = _PinnedClaimSession(r, stop, name)
    summary = {"kind": kind, "draws": 0, "batches": 0, "spentItems": 0,
               "requestedDiamondCost": 0, "netDiamondChange": 0,
               "previewOnly": True, "unknownWrite": False}
    log = log or (lambda _: None)
    day = datetime.now(timezone(timedelta(hours=8))).date()
    origin = time.monotonic()
    expiry = [None]

    def check():
        session.check()
        if datetime.now(timezone(timedelta(hours=8))).date() != day:
            raise RuntimeError("抽取任务已跨日，未继续操作")
        if expiry[0] is not None and time.monotonic() >= expiry[0]:
            raise RuntimeError("抽取活动已进入结束或兑换时段，未继续操作")

    def read_state():
        check()
        value = native_state(codec, kind, session.query(
            16603 if kind == "totem" else 29701,
            {"bid": rule["bid"]} if kind == "totem" else None), rule)
        check()
        return value

    def resources():
        from nvshen_bot import valid_asset_snapshot
        from query_runtime import bag_snapshot_rows
        check()
        bag = session.query(10500)
        _typed_reward_reply(codec, 10500, bag)
        items = sum(row["quantity"] for row in bag_snapshot_rows(bag)
                    if row["base_id"] == rule["item"])
        money = session.reader.assets(refresh=True, secs=0)
        check()
        if not valid_asset_snapshot(money) or not {"gold", "red_gold"} <= set(money):
            raise ValueError("抽取当前鑽石余额未确认")
        return items, {"gold": money["gold"], "red_gold": money["red_gold"]}

    try:
        ps, rule = options(params), load_rules(kind)
        codec = session.reader.client.codec
        preview = ps.get("dry_run", True) or ps["times"] == 0 or ps["rounds"] == 0
        summary["previewOnly"] = preview
        entry = catalog(codec, session.query(16601), rule, kind)
        summary["catalogEntry"] = entry
        if entry is None or entry["remain_sec"] == 0:
            return TaskResult(True, 0, f"{name}当前未开放，未抽取",
                              [summary] + session.records, idle=True)
        before = read_state()
        summary["lastState"] = before
        available = min(seconds_left(kind, before, rule),
                        entry["remain_sec"] - (rule.get("exchangeSeconds", 0)))
        if available <= 0:
            return TaskResult(True, 0, f"{name}已结束招募或进入兑换日，未抽取",
                              [summary] + session.records, idle=True)
        expiry[0] = origin + available
        items, money = resources()
        summary.update(lastItems=items, lastMoney=money, itemId=rule["item"],
                       diamondQuota=remaining(kind, before))
        if preview:
            return TaskResult(True, 0, f"{name}仅查看：道具{items}个，"
                              f"鑽石次数{remaining(kind, before)}；未抽取或献祭",
                              [summary] + session.records, skipped=True)
        payment, count = ps["use_type"], ps["times"]
        consent = ps.get("allow_items", False) if payment == 1 else ps.get("allow_diamonds", False)
        if not consent:
            return TaskResult(True, 0, f"{name}未开启{'道具' if payment == 1 else '鑽石'}消耗",
                              [summary] + session.records, skipped=True)
        for _ in range(ps["rounds"]):
            check()
            cost = rule["ten" if count == 10 else "single"][1] if payment == 2 else 0
            if (payment == 1 and items < count or payment == 2 and (
                    remaining(kind, before) < count or money["gold"] < cost
                    or summary["requestedDiamondCost"] + cost > ps["max_diamonds"])):
                break
            fresh = read_state()
            fresh_items, fresh_money = resources()
            if (not same_progress(kind, before, fresh) or fresh_items != items or fresh_money != money):
                raise ValueError("抽取前活动、道具或鑽石已变化，未发送")
            check()
            command = 29352 if kind == "totem" else 29702
            values = {"type1": payment, "type2": 2 if count == 10 else 1}
            if kind == "totem":
                values["group_id"] = rule["group"]
            asset_cursor = len(getattr(session.reader.client, "frames", []))
            summary["unknownWrite"] = True
            reply = session.query(command, values)
            record = session.records[-1]
            record.update(before=fresh, beforeItems=items, beforeMoney=money,
                          requestedDiamondCost=cost, count=count)
            _typed_reward_reply(codec, command, reply)
            if reply["code"] != 1:
                summary["unknownWrite"] = False
                raise ValueError(f"{name}抽取被拒绝：{reply['msg']}；未重发")
            after = read_state()
            after_items, after_money = resources()
            record.update(after=after, afterItems=after_items, afterMoney=after_money)
            pushes = [body for code, body in session.reader.client.frames[asset_cursor:]
                      if code == 10302]
            if not pushes:
                raise ValueError("抽取后没有新的资源推送，未用旧余额确认或重发")
            newest = pushes[-1]
            if not isinstance(newest, dict):
                newest = codec.decode(10302, newest)
            _typed_reward_reply(codec, 10302, newest)
            if any(newest[key] != after_money[key] for key in ("gold", "red_gold")):
                raise ValueError("抽取后资源读取与最新推送不一致，未重发")
            record["newAssetPushVerified"] = True
            confirm_progress(kind, fresh, after, count, payment, rule)
            if (kind == "totem" and reply["left_cnt"] != remaining(kind, after)
                    or after_items != items - (count if payment == 1 else 0)
                    or after_money["gold"] < money["gold"] - cost
                    or after_money["red_gold"] < money["red_gold"]):
                raise ValueError("抽取后道具、鑽石或回包次数未独立确认，未重发")
            # Random prizes can credit diamonds. This is a net balance bound,
            # not an independently observed gross debit or reward ledger.
            record.update(confirmed=True, netDiamondChange=after_money["gold"] - money["gold"])
            summary["unknownWrite"] = False
            summary["draws"] += count
            summary["batches"] += 1
            summary["spentItems"] += count if payment == 1 else 0
            summary["requestedDiamondCost"] += cost
            summary["netDiamondChange"] += after_money["gold"] - money["gold"]
            before, items, money = after, after_items, after_money
            summary.update(lastState=before, lastItems=items, lastMoney=money)
            log(f"  {name}确认抽取{count}次；本轮累计{summary['draws']}次")
        done = summary["draws"]
        return TaskResult(True, done, f"{name}确认抽取{done}次；"
                          f"道具消耗{summary['spentItems']}，鑽石请求预算{summary['requestedDiamondCost']}",
                          [summary] + session.records, idle=done == 0)
    except Exception as error:
        return TaskResult(False, summary["draws"], f"{name}未完成：" + _error(error),
                          [summary] + session.records)
