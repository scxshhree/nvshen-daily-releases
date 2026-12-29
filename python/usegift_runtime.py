"""Explicit token-gift selection with pinned, independently verified delivery."""

from collections import Counter
from copy import deepcopy
import json
from pathlib import Path

from daily_rewards_runtime import _PinnedClaimSession, _options, _typed_reward_reply, _error
from paths import res_path
from query_runtime import bag_snapshot_rows
from task_registry import TaskResult


def load_rules():
    value = json.loads(Path(res_path("usegift_cfg.json")).read_text(encoding="utf-8"))
    if (value.get("schema") != 1 or not isinstance(value.get("gifts"), dict)
            or set(value["gifts"]) != {"39158"}):
        raise ValueError("自選禮包原生配置缺失或范围改变")
    for key, gift in value["gifts"].items():
        if (not isinstance(gift, dict) or type(gift.get("id")) is not int
                or key != str(gift["id"]) or not isinstance(gift.get("name"), str)
                or not gift["name"] or not isinstance(gift.get("choices"), list)
                or not gift["choices"]):
            raise ValueError("自選禮包身份或奖励配置无效")
        seen = set()
        for row in gift["choices"]:
            if (not isinstance(row, dict)
                    or any(type(row.get(field)) is not int or not 0 < row[field] <= 0xffffffff
                           for field in ("id", "bid", "num", "sort_id", "min_lev", "max_lev"))
                    or row["id"] != gift["id"] or row["bid"] not in (17210, 17211)
                    or row["bid"] in seen or row["min_lev"] > row["max_lev"]
                    or row.get("career") != 0 or row.get("sex") != 2
                    or type(row.get("bind")) is not int or row["bind"] not in (0, 1)
                    or type(row.get("auto_open")) is not int or row["auto_open"] != 1):
                raise ValueError("自選禮包奖励身份、投递或等级配置无效")
            seen.add(row["bid"])
    return value["gifts"]


def state(codec, reply):
    value = deepcopy(_typed_reward_reply(codec, 10500, reply))
    bag_snapshot_rows(value)
    value["item_list"].sort(key=lambda row: row["id"])
    return value


def selection(rule, sub_bid, sort_id, level):
    rows = [row for row in rule["choices"]
            if row["min_lev"] <= level <= row["max_lev"] and row["sort_id"] == sort_id]
    if not rows or sub_bid not in {row["bid"] for row in rows}:
        raise ValueError("自選禮包奖励与分组选项不匹配或未达到等级，未使用")
    # One selected native group can contain several rewards.
    return sorted(rows, key=lambda row: row["bid"])


def confirmed(before, after, instance, rewards):
    old = {row["id"]: row for row in before["item_list"]}
    new = {row["id"]: row for row in after["item_list"]}
    target = old[instance]
    if (before["volume"] != after["volume"] or before["open_times"] != after["open_times"]
            or target["quantity"] <= 0):
        return False
    expected_target = dict(target, quantity=target["quantity"] - 1)
    if expected_target["quantity"]:
        if new.get(instance) != expected_target:
            return False
    elif instance in new and new[instance] != expected_target:
        return False
    outputs = {row["bid"] for row in rewards}
    if target["base_id"] in outputs:
        return False
    expected, actual = Counter(), Counter()
    for row in before["item_list"]:
        expected[row["base_id"]] += row["quantity"]
    for row in after["item_list"]:
        actual[row["base_id"]] += row["quantity"]
    expected[target["base_id"]] -= 1
    for row in rewards:
        expected[row["bid"]] += row["num"]
    if +expected != +actual:
        return False
    # Other stacks cannot disappear or change behind a successful gift ACK.
    unrelated_old = {key: row for key, row in old.items()
                     if key != instance and row["base_id"] not in outputs and row["quantity"]}
    unrelated_new = {key: row for key, row in new.items()
                     if key != instance and row["base_id"] not in outputs and row["quantity"]}
    return unrelated_old == unrelated_new


def run_usegift(r, params=None, log=None, stop=None):
    session = _PinnedClaimSession(r, stop, "自選禮包")
    summary = {"kind": "usegift", "used": 0, "rewards": {}, "supported": [39158]}
    log = log or (lambda _: None)
    try:
        ps = _options(params, ("use", "dry_run"))
        maximum, sub, group = ps.get("max_use", 1), ps.get("sub_bid", 0), ps.get("sort_id", 1)
        bids = ps.get("bids", [39158])
        if (type(maximum) is not int or not 0 <= maximum <= 10
                or type(sub) is not int or not 0 <= sub <= 0xffffffff
                or type(group) is not int or not 0 <= group <= 0xffffffff
                or not isinstance(bids, list)
                or any(type(bid) is not int or bid != 39158 for bid in bids)
                or len(set(bids)) != len(bids)):
            raise ValueError("自選禮包次数须为0至10，目前仅支持自選信物39158")
        rules, codec = load_rules(), session.reader.client.codec
        day = (session.reader.client.now() + 28800) // 86400

        def check():
            session.check()
            if (session.reader.client.now() + 28800) // 86400 != day:
                raise RuntimeError("自選禮包任务已经跨日，未继续操作")

        def query(command, values=None):
            check()
            value = session.query(command, values)
            check()
            return value

        def assets():
            from nvshen_bot import valid_asset_snapshot
            check()
            value = session.reader.assets(refresh=True)
            check()
            if (not valid_asset_snapshot(value) or not {"gold", "coin", "lev"} <= set(value)
                    or type(value["lev"]) is not int or value["lev"] <= 0):
                raise ValueError("自選禮包角色等级和资源未确认")
            return value

        current = state(codec, query(10500))
        summary["lastState"] = current
        summary["available"] = sum(row["quantity"] for row in current["item_list"]
                                   if row["base_id"] in bids)
        preview = ps.get("dry_run", True)
        if preview or not ps.get("use", False) or not maximum or not bids:
            detail = f"自選信物{summary['available']}个；仅查看，未使用"
            log("  " + detail)
            return TaskResult(True, 0, detail, [summary] + session.records,
                              skipped=preview, idle=not preview)
        if not summary["available"]:
            return TaskResult(True, 0, "没有可用的自選信物，未使用",
                              [summary] + session.records, idle=True)
        if not sub or not group:
            raise ValueError("请明确选择奖励及对应分组；未发送空选项或消耗礼包")
        while summary["used"] < maximum:
            gifts = [row for row in current["item_list"]
                     if row["base_id"] in bids and row["quantity"] > 0]
            if not gifts:
                break
            target = gifts[0]
            fresh = state(codec, query(10500))
            if fresh != current:
                raise ValueError("自選禮包使用前背包已变化，未发送")
            money = assets()
            rewards = selection(rules[str(target["base_id"])], sub, group, money["lev"])
            args = [{"name": 1, "value": row["bid"], "str": ""} for row in rewards]
            args.append({"name": 2, "value": group, "str": ""})
            reply = query(10515, {"id": target["id"], "quantity": 1, "args": args})
            record = session.records[-1]
            record.update(before=fresh, rewards=rewards, beforeAssets=money)
            _typed_reward_reply(codec, 10515, reply)
            if reply["flag"] != 1 or reply["base_id"] != target["base_id"]:
                raise ValueError("自選禮包使用被拒绝或回包身份不符，未重发")
            after, after_money = state(codec, query(10500)), assets()
            record.update(after=after, afterAssets=after_money)
            if (not confirmed(fresh, after, target["id"], rewards)
                    or after_money["gold"] < money["gold"] or after_money["coin"] < money["coin"]
                    or after_money["lev"] != money["lev"]):
                raise ValueError("自選禮包扣减或奖励到账未确认，未重发")
            record["confirmed"] = True
            summary["used"] += 1
            for row in rewards:
                key = str(row["bid"])
                summary["rewards"][key] = summary["rewards"].get(key, 0) + row["num"]
            current = after
            summary["lastState"] = current
            log(f"  自選信物使用及到账已确认，本轮{summary['used']}个")
        return TaskResult(True, summary["used"], f"自選信物已确认使用{summary['used']}个",
                          [summary] + session.records, idle=summary["used"] == 0)
    except Exception as error:
        return TaskResult(False, summary["used"], "自選禮包未完成：" + _error(error),
                          [summary] + session.records)
