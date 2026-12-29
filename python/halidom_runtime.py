"""Pinned badge energizing, confirmed by state and exact native resource costs."""

from copy import deepcopy
import json
from pathlib import Path

from daily_rewards_runtime import _PinnedClaimSession, _options, _typed_reward_reply, _error
from paths import res_path
from task_registry import TaskResult


def load_rules():
    value = json.loads(Path(res_path("halidom_cfg.json")).read_text(encoding="utf-8"))
    if value.get("schema") != 1 or not isinstance(value.get("badges"), dict) or not value["badges"]:
        raise ValueError("徽章原生配置缺失")
    for ident, row in value["badges"].items():
        if (not isinstance(row, dict) or type(row.get("id")) is not int
                or ident != str(row["id"]) or not 0 < row["id"] <= 255
                or type(row.get("camp")) is not int or not 1 <= row["camp"] <= 5
                or not isinstance(row.get("name"), str) or not row["name"]
                or any(type(row.get(key)) is not int or not 0 < row[key] <= bound
                       for key, bound in (("maxLevel", 65535), ("maxStep", 255)))
                or not isinstance(row.get("levels"), dict)
                or set(row["levels"]) != {str(i) for i in range(1, row["maxLevel"] + 1)}):
            raise ValueError("徽章身份或等级范围配置无效")
        for level, rule in row["levels"].items():
            if (not isinstance(rule, dict) or type(rule.get("id")) is not int or rule["id"] != row["id"]
                    or type(rule.get("level")) is not int or str(rule["level"]) != level
                    or any(type(rule.get(key)) is not int or not 0 <= rule[key] <= 0xffffffff
                           for key in ("gain", "total"))
                    or (rule["level"] == row["maxLevel"] and (rule["gain"] != 0 or rule["total"] != 0))
                    or (rule["level"] < row["maxLevel"] and min(rule["gain"], rule["total"]) <= 0)
                    or rule["gain"] > rule["total"]
                    or not isinstance(rule.get("cost"), list) or len(rule["cost"]) != 2
                    or any(not isinstance(cost, list) or len(cost) != 2
                           or any(type(n) is not int or not 0 < n <= 0xffffffff for n in cost)
                           for cost in rule["cost"])
                    or {cost[0] for cost in rule["cost"]} != {1, 17000 + row["camp"]}):
                raise ValueError("徽章注能经验或消耗配置无效")
    return value["badges"]


def state(codec, reply, rules=None):
    rules = load_rules() if rules is None else rules
    value = deepcopy(_typed_reward_reply(codec, 22200, reply))
    seen = set()
    for row in value["list"]:
        rule = rules.get(str(row["id"]))
        if (rule is None or row["id"] in seen or not 1 <= row["lev"] <= rule["maxLevel"]
                or row["step"] > rule["maxStep"]
                or (row["lev"] == rule["maxLevel"] and row["exp"] != 0)
                or (row["lev"] < rule["maxLevel"]
                    and row["exp"] >= rule["levels"][str(row["lev"])]["total"])):
            raise ValueError("徽章身份重复、未知或等级经验无效")
        seen.add(row["id"])
        attrs = row["all_attr"]
        if any(attr["name"] == 0 for attr in attrs) or len({attr["name"] for attr in attrs}) != len(attrs):
            raise ValueError("徽章属性身份重复或未知")
        attrs.sort(key=lambda attr: attr["name"])
    value["list"].sort(key=lambda row: row["id"])
    return value


def energy(codec, reply, rules=None):
    from query_runtime import bag_snapshot_rows
    _typed_reward_reply(codec, 10500, reply)
    rules = load_rules() if rules is None else rules
    ids = {cost[0] for row in rules.values() for rule in row["levels"].values()
           for cost in rule["cost"] if cost[0] != 1}
    result = {ident: 0 for ident in ids}
    for item in bag_snapshot_rows(reply):
        if item["base_id"] in result:
            result[item["base_id"]] += item["quantity"]
    return result


def progression(row, rules=None):
    rules = load_rules() if rules is None else rules
    rule = rules[str(row["id"])]
    if row["lev"] >= rule["maxLevel"]:
        return None
    cost = rule["levels"][str(row["lev"])]
    exp = row["exp"] + cost["gain"]
    return (row["lev"] + exp // cost["total"], exp % cost["total"])


def confirmed(before, after, ident, rules=None):
    expected = deepcopy(before)
    old = next(row for row in expected["list"] if row["id"] == ident)
    new = next((row for row in after["list"] if row["id"] == ident), None)
    next_values = progression(old, rules)
    if new is None or next_values is None:
        return False
    old_attrs = {attr["name"]: attr["val"] for attr in old["all_attr"]}
    new_attrs = {attr["name"]: attr["val"] for attr in new["all_attr"]}
    if (set(old_attrs) != set(new_attrs)
            or any(new_attrs[key] < val for key, val in old_attrs.items())):
        return False
    old.update(lev=next_values[0], exp=next_values[1], all_attr=deepcopy(new["all_attr"]))
    return expected == after


def run_halidom(r, params=None, log=None, stop=None):
    session = _PinnedClaimSession(r, stop, "徽章")
    summary = {"kind": "halidom", "energized": 0, "spentCoin": 0, "spentEnergy": {},
               "perBadge": {}, "manualActions": []}
    log = log or (lambda _: None)
    try:
        ps = _options(params, ("do", "dry_run", "unlock", "advance"))
        total_cap, per_cap = ps.get("times", 20), ps.get("per_id", 6)
        if (type(total_cap) is not int or not 0 <= total_cap <= 200
                or type(per_cap) is not int or not 0 <= per_cap <= 50):
            raise ValueError("徽章总次数必须为0至200，单徽章次数为0至50")
        rules, codec = load_rules(), session.reader.client.codec
        day = (session.reader.client.now() + 28800) // 86400

        def check():
            session.check()
            if (session.reader.client.now() + 28800) // 86400 != day:
                raise RuntimeError("徽章任务已经跨日，未继续操作")

        def query(command, values=None):
            check()
            reply = session.query(command, values)
            check()
            return reply

        def assets():
            from nvshen_bot import valid_asset_snapshot
            check()
            value = session.reader.assets(refresh=True)
            check()
            if not valid_asset_snapshot(value) or not {"coin", "gold"} <= set(value):
                raise ValueError("徽章金币及鑽石未确认")
            return value

        current = state(codec, query(22200), rules)
        summary["lastState"] = current
        preview = ps.get("dry_run", True)
        if preview or not ps.get("do", False) or not total_cap or not per_cap:
            return TaskResult(True, 0, f"徽章{len(current['list'])}个；仅查看，未注能",
                              [summary] + session.records, skipped=preview, idle=not preview)
        summary["manualActions"] = [name for key, name in (("unlock", "激活"), ("advance", "进阶"))
                                    if ps.get(key, False)]
        if summary["manualActions"]:
            raise ValueError("徽章" + "、".join(summary["manualActions"])
                             + "需要在游戏内明确选取伙伴；未发送空名单或自动选卡，注能也未执行")
        for ident in [row["id"] for row in current["list"]]:
            count = 0
            while count < per_cap and summary["energized"] < total_cap:
                row = next(row for row in current["list"] if row["id"] == ident)
                if progression(row, rules) is None:
                    break
                fresh = state(codec, query(22200), rules)
                if fresh != current:
                    raise ValueError("徽章注能前状态已变化，未发送")
                items, money = energy(codec, query(10500), rules), assets()
                cost = dict(rules[str(ident)]["levels"][str(row["lev"])]["cost"])
                if money["coin"] < cost[1] or any(
                        items[bid] < amount for bid, amount in cost.items() if bid != 1):
                    break
                reply = query(22203, {"id": ident})
                record = session.records[-1]
                record.update(before=fresh, beforeEnergy=items, beforeAssets=money, cost=cost)
                _typed_reward_reply(codec, 22203, reply)
                if reply["code"] != 1 or reply["id"] != ident:
                    raise ValueError("徽章注能被拒绝或回包身份不符，未重发")
                after = state(codec, query(22200), rules)
                after_items, after_money = energy(codec, query(10500), rules), assets()
                record.update(after=after, afterEnergy=after_items, afterAssets=after_money)
                expected_items = dict(items)
                for bid, amount in cost.items():
                    if bid != 1:
                        expected_items[bid] -= amount
                if (not confirmed(fresh, after, ident, rules) or after_items != expected_items
                        or after_money["coin"] != money["coin"] - cost[1]
                        or after_money["gold"] < money["gold"]):
                    raise ValueError("徽章新等级经验、能量或金币未确认，未重发")
                record["confirmed"] = True
                count += 1
                summary["energized"] += 1
                summary["spentCoin"] += cost[1]
                summary["perBadge"][str(ident)] = count
                for bid, amount in cost.items():
                    if bid != 1:
                        key = str(bid)
                        summary["spentEnergy"][key] = summary["spentEnergy"].get(key, 0) + amount
                current = after
                summary["lastState"] = current
                log(f"  {rules[str(ident)]['name']}注能已确认，本轮{count}次")
        done = summary["energized"]
        return TaskResult(True, done, f"徽章{len(current['list'])}个；确认注能{done}次",
                          [summary] + session.records, idle=done == 0)
    except Exception as error:
        return TaskResult(False, summary["energized"], "徽章未完成：" + _error(error),
                          [summary] + session.records)
