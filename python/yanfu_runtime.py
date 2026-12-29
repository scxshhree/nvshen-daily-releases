"""Native treasure rewards and opt-in upgrades on one pinned role connection."""

from copy import deepcopy
import json
from pathlib import Path

import battlepass_runtime as passes
from daily_rewards_runtime import _PinnedClaimSession, _options, _error, _typed_reward_reply
from paths import res_path
from task_registry import TaskResult


def load_rules():
    value = json.loads(Path(res_path("yanfu_cfg.json")).read_text(encoding="utf-8"))
    if value.get("schema") != 1:
        raise ValueError("閻浮寶樹配置版本无效")
    for name in ("items", "levels", "stars"):
        if not isinstance(value.get(name), dict) or not value[name]:
            raise ValueError("閻浮寶樹原生配置缺失")
        for key, row in value[name].items():
            fields = {"items": ("id", "type"), "levels": ("type", "lev", "limit_star"),
                      "stars": ("type", "star", "limit_lev")}[name]
            if (not isinstance(row, dict)
                    or any(type(row.get(field)) is not int or not 0 < row[field] <= 65535
                           for field in fields)
                    or row["type"] not in (1, 2, 3, 4)
                    or key != (str(row["id"]) if name == "items" else
                               f"{row['type']}_{row['lev' if name == 'levels' else 'star']}")):
                raise ValueError("閻浮寶樹配置身份无效")
            if name == "levels":
                costs = row.get("expend")
                if (not isinstance(costs, list)
                        or row["lev"] > 1 and len(costs) != 2
                        or row["lev"] == 1 and costs
                        or any(not isinstance(cost, list) or len(cost) != 2
                               or any(type(n) is not int or not 0 < n <= 0xffffffff for n in cost)
                               for cost in costs)
                        or costs and {cost[0] for cost in costs} != {1, 72005}):
                    raise ValueError("閻浮寶樹升级消耗配置无效")
    for row in value["stars"].values():
        if f"{row['type']}_{row['limit_lev']}" not in value["levels"]:
            raise ValueError("閻浮寶樹星级上限不在原生等级表")
    return value


def _attrs(rows):
    if any(row["attr_id"] <= 0 for row in rows) or len({row["attr_id"] for row in rows}) != len(rows):
        raise ValueError("閻浮寶樹属性身份无效或重复")
    return sorted(rows, key=lambda row: row["attr_id"])


def state(codec, reply, rules=None):
    rules = load_rules() if rules is None else rules
    value = deepcopy(_typed_reward_reply(codec, 29604, reply))
    seen = set()
    for row in value["list"]:
        item = rules["items"].get(str(row["id"]))
        if item is None or row["id"] in seen or row["is_control"] not in (0, 1):
            raise ValueError("閻浮寶樹身份、掌控状态未知或重复")
        seen.add(row["id"])
        if row["lev"] == 0:
            if row["star"] != 0:
                raise ValueError("閻浮寶樹未激活等级与星级不符")
        else:
            ceiling = rules["stars"].get(f"{item['type']}_{row['star']}")
            if ceiling is None or row["lev"] > ceiling["limit_lev"]:
                raise ValueError("閻浮寶樹等级或星级超出原生配置")
        row["attrs"] = _attrs(row["attrs"])
    value["list"].sort(key=lambda row: row["id"])
    return value


def overview(codec, reply):
    value = deepcopy(_typed_reward_reply(codec, 29607, reply))
    value["attrs"] = _attrs(value["attrs"])
    return value


def materials(codec, reply):
    from query_runtime import bag_snapshot_rows
    _typed_reward_reply(codec, 10500, reply)
    return sum(row["quantity"] for row in bag_snapshot_rows(reply) if row["base_id"] == 72005)


def upgrade_cost(row, rules=None):
    rules = load_rules() if rules is None else rules
    item = rules["items"][str(row["id"])]
    ceiling = rules["stars"].get(f"{item['type']}_{row['star']}")
    level = rules["levels"].get(f"{item['type']}_{row['lev'] + 1}")
    if (not row["lev"] or ceiling is None or level is None
            or row["lev"] >= ceiling["limit_lev"] or row["star"] < level["limit_star"]):
        return None
    return dict(level["expend"])


def upgrade_confirmed(before, after, ident):
    expected = deepcopy(before)
    old = next(row for row in expected["list"] if row["id"] == ident)
    new = next((row for row in after["list"] if row["id"] == ident), None)
    if new is None:
        return False
    previous_attrs = {row["attr_id"]: row["attr_val"] for row in old["attrs"]}
    new_attrs = {row["attr_id"]: row["attr_val"] for row in new["attrs"]}
    if (set(previous_attrs) != set(new_attrs)
            or not all(new_attrs[key] >= val for key, val in previous_attrs.items())):
        return False
    old["lev"] += 1
    old["attrs"] = deepcopy(new["attrs"])
    return expected == after


def run_yanfu(r, params=None, log=None, stop=None):
    session = _PinnedClaimSession(r, stop, "閻浮寶樹")
    summary = {"kind": "yanfu", "claims": 0, "upgrades": 0, "spentCoin": 0,
               "spentMaterials": 0, "remainingClaims": 0}
    log = log or (lambda _: None)
    try:
        ps = _options(params, ("claim", "upgrade", "dry_run"))
        claim_max, upgrade_max = ps.get("max_claim", 13), ps.get("max_upgrades", 3)
        if any(type(n) is not int or not 0 <= n <= 50 for n in (claim_max, upgrade_max)):
            raise ValueError("閻浮寶樹领取及升级上限必须为0至50")
        rules, pass_rules, codec = load_rules(), passes.load_rules(), session.reader.client.codec
        day = (session.reader.client.now() + 28800) // 86400

        def query(command, values=None):
            session.check()
            if (session.reader.client.now() + 28800) // 86400 != day:
                raise RuntimeError("閻浮寶樹已经跨日，未继续操作")
            result = session.query(command, values)
            if (session.reader.client.now() + 28800) // 86400 != day:
                raise RuntimeError("閻浮寶樹已经跨日，未继续操作")
            return result

        def assets():
            from nvshen_bot import valid_asset_snapshot
            session.check()
            value = session.reader.assets(refresh=True)
            session.check()
            if not valid_asset_snapshot(value) or not {"coin", "gold"} <= set(value):
                raise ValueError("閻浮寶樹当前金币或鑽石未确认")
            return value

        current = state(codec, query(29604), rules)
        summary["overview"] = overview(codec, query(29607))
        current_pass = passes.state(codec, 29620, query(29620), pass_rules)
        preview, attempted = ps.get("dry_run", False), set()
        while True:
            plan = passes.ready(29620, current_pass, pass_rules)
            if preview or not ps.get("claim", True) or summary["claims"] >= claim_max or not plan:
                summary["remainingClaims"] = len(plan)
                break
            command, values = plan[0]
            token = values["reward_id"]
            if token in attempted:
                raise ValueError("模因戰令同档位已尝试，未重发")
            attempted.add(token)
            started = session.reader.client.now()
            reply = query(command, values)
            record = session.records[-1]
            record["before"] = current_pass
            _typed_reward_reply(codec, command, reply)
            if reply["flag"] != 1:
                raise ValueError("模因戰令领取被拒绝，未重发")
            after = passes.state(codec, 29620, query(29620), pass_rules)
            record["after"] = after
            if not passes.confirmed_after(command, current_pass, after, values,
                                          session.reader.client.now() - started):
                raise ValueError("模因戰令领取后新状态未确认，未重发")
            record["confirmed"] = True
            summary["claims"] += 1
            current_pass = after
            log(f"  模因戰令第{token}档奖励已独立确认")
        summary.update(lastPass=current_pass, lastState=current,
                       passObservedAt=session.reader.client.now())
        if ps.get("upgrade", False) and upgrade_max and not preview:
            # Match the prior bounded pass over distinct treasures, not an unlimited leveling loop.
            targets = [row["id"] for row in current["list"]]
            for ident in targets:
                if summary["upgrades"] >= upgrade_max:
                    break
                fresh = state(codec, query(29604), rules)
                if fresh != current:
                    raise ValueError("閻浮寶樹升级前列表已变化，未发送")
                row = next(row for row in fresh["list"] if row["id"] == ident)
                cost = upgrade_cost(row, rules)
                if cost is None:
                    continue
                items = materials(codec, query(10500))
                money = assets()
                if money["coin"] < cost[1] or items < cost[72005]:
                    continue
                reply = query(29601, {"id": ident})
                record = session.records[-1]
                record.update(before=fresh, beforeMaterials=items, beforeAssets=money, cost=cost)
                _typed_reward_reply(codec, 29601, reply)
                if reply["flag"] != 1 or reply["id"] != ident:
                    raise ValueError("閻浮寶樹升级回包拒绝或身份不符，未重发")
                after = state(codec, query(29604), rules)
                after_items, after_money = materials(codec, query(10500)), assets()
                record.update(after=after, afterMaterials=after_items, afterAssets=after_money)
                if (not upgrade_confirmed(fresh, after, ident)
                        or after_items != items - cost[72005]
                        or after_money["coin"] != money["coin"] - cost[1]
                        or after_money["gold"] < money["gold"]):
                    raise ValueError("閻浮寶樹新等级、材料或金币未确认，未重发")
                record["confirmed"] = True
                summary["upgrades"] += 1
                summary["spentCoin"] += cost[1]
                summary["spentMaterials"] += cost[72005]
                current = after
                summary["lastState"] = current
                log(f"  閻浮寶樹确认升级{ident}至{row['lev'] + 1}级")
        done = summary["claims"] + summary["upgrades"]
        detail = (f"閻浮寶樹{len(current['list'])}个；确认模因戰令{summary['claims']}档、"
                  f"升级{summary['upgrades']}次；可领奖励{summary['remainingClaims']}档")
        return TaskResult(True, done, detail + ("；仅查看" if preview else ""),
                          [summary] + session.records, skipped=preview,
                          idle=not preview and not done and not summary["remainingClaims"])
    except Exception as error:
        return TaskResult(False, summary["claims"] + summary["upgrades"],
                          "閻浮寶樹未完成：" + _error(error), [summary] + session.records)
