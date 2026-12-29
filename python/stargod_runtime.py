"""Pinned temple rewards and explicitly enabled material upgrades."""

from copy import deepcopy
from datetime import datetime, timedelta, timezone
import json
from pathlib import Path

from daily_rewards_runtime import _PinnedClaimSession, _options, _error, _typed_reward_reply
from task_registry import TaskResult


def load_rules():
    from paths import res_path
    value = json.loads(Path(res_path("stargod_cfg.json")).read_text(encoding="utf-8"))
    if (value.get("schema") != 1 or type(value.get("materialId")) is not int
            or not 0 < value["materialId"] <= 0xffffffff
            or not isinstance(value.get("levels"), dict) or not value["levels"]):
        raise ValueError("星神殿配置缺失")
    levels = {}
    for key, row in value["levels"].items():
        if (not key.isdecimal() or not isinstance(row, dict)
                or type(row.get("level")) is not int or row["level"] != int(key)
                or not 0 <= row["level"] <= 0xffffffff
                or not isinstance(row.get("consume"), list) or len(row["consume"]) != 1
                or not isinstance(row["consume"][0], list) or len(row["consume"][0]) != 2
                or row["consume"][0][0] != value["materialId"]
                or type(row["consume"][0][1]) is not int or not 0 < row["consume"][0][1] <= 0xffffffff):
            raise ValueError("星神殿等级或材料消耗无效")
        levels[row["level"]] = row["consume"][0][1]
    if set(levels) != set(range(max(levels) + 1)):
        raise ValueError("星神殿等级配置不连续")
    return {"material": value["materialId"], "levels": levels}


def state(codec, reply, rules=None):
    value = deepcopy(_typed_reward_reply(codec, 30900, reply))
    rules = load_rules() if rules is None else rules
    if value["star_god_level"] not in rules["levels"]:
        raise ValueError("星神殿等级不在原生配置中")
    return value


def stones(codec, reply, material=None):
    from query_runtime import bag_snapshot_rows
    _typed_reward_reply(codec, 10500, reply)
    rows = bag_snapshot_rows(reply)
    material = load_rules()["material"] if material is None else material
    return sum(row["quantity"] for row in rows if row["base_id"] == material)


def claim_expected(before):
    if before["unget_item_cnt"] <= 0:
        raise ValueError("星神殿没有当前待领材料")
    return dict(before, unget_item_cnt=0)


def upgrade_expected(before):
    if before["star_god_level"] + 1 not in load_rules()["levels"]:
        raise ValueError("星神殿已到原生最高等级")
    return dict(before, star_god_level=before["star_god_level"] + 1)


def run_stargod(r, params=None, log=None, stop=None):
    session = _PinnedClaimSession(r, stop, "星神殿")
    summary = {"kind": "stargod", "claims": 0, "claimedStones": 0, "upgrades": 0,
               "spentStones": 0, "previewUpgrades": 0}
    log = log or (lambda _: None)
    day = datetime.now(timezone(timedelta(hours=8))).date()

    def check():
        session.check()
        if datetime.now(timezone(timedelta(hours=8))).date() != day:
            raise RuntimeError("星神殿已经跨日，未继续操作")

    def snapshot():
        check()
        current = state(codec, session.query(30900), rules)
        items = stones(codec, session.query(10500), rules["material"])
        check()
        return current, items

    def diamonds():
        from nvshen_bot import valid_asset_snapshot
        check()
        value = session.reader.assets(refresh=True)
        check()
        if not valid_asset_snapshot(value) or "gold" not in value:
            raise ValueError("星神殿当前鑽石余额未确认")
        return value["gold"]

    def retain(current, items):
        summary.update(lastState=current, lastStones=items)

    try:
        ps = _options(params, ("claim", "upgrade", "dry_run"))
        maximum = ps.get("rounds", 1)
        if type(maximum) is not int or not 0 <= maximum <= 20:
            raise ValueError("星神殿本轮升级上限必须为0至20")
        rules, codec = load_rules(), session.reader.client.codec
        before, items = snapshot()
        retain(before, items)
        preview = ps.get("dry_run", True) or maximum == 0
        if preview:
            level, remaining = before["star_god_level"], items
            while (summary["previewUpgrades"] < maximum and level + 1 in rules["levels"]
                   and remaining >= rules["levels"][level]):
                remaining -= rules["levels"][level]
                level += 1
                summary["previewUpgrades"] += 1
            return TaskResult(True, 0, f"星神殿等级{before['star_god_level']}；"
                              f"待领輝光星石{before['unget_item_cnt']}，背包{items}；仅查看",
                              [summary] + session.records, skipped=True)
        if ps.get("claim", True) and before["unget_item_cnt"] > 0:
            gold_before = diamonds()
            reply = session.query(30901)
            record = session.records[-1]
            record.update(before=before, beforeStones=items, diamondsBefore=gold_before)
            _typed_reward_reply(codec, 30901, reply)
            if (reply["result"] != 1 or reply["item_id"] != rules["material"]
                    or reply["num"] != before["unget_item_cnt"]):
                raise ValueError("星神殿领奖回包的材料或数量未确认，未重发")
            after, after_items = snapshot()
            gold_after = diamonds()
            record.update(after=after, afterStones=after_items, diamondsAfter=gold_after)
            if (after != claim_expected(before) or after_items != items + reply["num"]
                    or gold_after < gold_before):
                raise ValueError("星神殿领奖后待领状态、背包或鑽石未确认，未重发")
            record["confirmed"] = True
            summary.update(claims=1, claimedStones=reply["num"])
            log(f"  星神殿确认领取輝光星石{reply['num']}个")
            before, items = after, after_items
            retain(before, items)
        while ps.get("upgrade", True) and summary["upgrades"] < maximum:
            level = before["star_god_level"]
            if level + 1 not in rules["levels"] or items < rules["levels"][level]:
                break
            cost, gold_before = rules["levels"][level], diamonds()
            fresh, fresh_items = snapshot()
            if fresh != before or fresh_items != items:
                raise ValueError("星神殿升级前等级或材料已变化，未发送")
            reply = session.query(30902)
            record = session.records[-1]
            record.update(before=before, beforeStones=items, cost=cost, diamondsBefore=gold_before)
            _typed_reward_reply(codec, 30902, reply)
            expected = upgrade_expected(before)
            if reply["result"] != 1 or reply["star_god_level"] != expected["star_god_level"]:
                raise ValueError("星神殿升级被拒绝或等级回包不符，未重发")
            after, after_items = snapshot()
            gold_after = diamonds()
            record.update(after=after, afterStones=after_items, diamondsAfter=gold_after)
            if after != expected or after_items != items - cost or gold_after < gold_before:
                raise ValueError("星神殿升级后等级、材料或鑽石未独立确认，未重发")
            record["confirmed"] = True
            summary["upgrades"] += 1
            summary["spentStones"] += cost
            before, items = after, after_items
            retain(before, items)
        done = summary["claims"] + summary["upgrades"]
        return TaskResult(True, done, f"星神殿确认领取輝光星石{summary['claimedStones']}个、"
                          f"升级{summary['upgrades']}次；当前等级{before['star_god_level']}",
                          [summary] + session.records, idle=done == 0)
    except Exception as error:
        return TaskResult(False, summary["claims"] + summary["upgrades"],
                          "星神殿未完成：" + _error(error), [summary] + session.records)
