"""Shared ruins rewards, strictly free prayers and confirmed three-star sweeps."""

from copy import deepcopy
import json
from pathlib import Path

import battlepass_runtime as P
from daily_rewards_runtime import _PinnedClaimSession, _options, _typed_reward_reply, _error
from paths import res_path
from query_runtime import bag_snapshot_rows
from task_registry import TaskResult


def load_rules():
    value = json.loads(Path(res_path("heaven_cfg.json")).read_text(encoding="utf-8"))
    if (value.get("schema") != 1 or type(value.get("dailyCount")) is not int or value["dailyCount"] != 2
            or type(value.get("purchaseLimit")) is not int or value["purchaseLimit"] != 2
            or not isinstance(value.get("chapters"), dict) or not value["chapters"]
            or not isinstance(value.get("groups"), dict) or set(value["groups"]) != {"1", "2"}):
        raise ValueError("遺跡探索原生配置缺失或版本改变")
    dungeons = set()
    for chapter, row in value["chapters"].items():
        if (not chapter.isdecimal() or int(chapter) <= 0 or not isinstance(row, dict)
                or not isinstance(row.get("stages"), dict) or not row["stages"]
                or not isinstance(row.get("awards"), dict) or set(row["awards"]) != {"1", "2", "3"}):
            raise ValueError("遺跡探索章节配置无效")
        for order, stage in row["stages"].items():
            if (not order.isdecimal() or type(stage.get("id")) is not int or stage["id"] != int(chapter)
                    or type(stage.get("order")) is not int or str(stage["order"]) != order
                    or type(stage.get("dungeon")) is not int or stage["dungeon"] <= 0
                    or stage["dungeon"] in dungeons or stage.get("starIds") != [1, 2, 3]):
                raise ValueError("遺跡探索关卡身份配置无效")
            dungeons.add(stage["dungeon"])
        for ident, award in row["awards"].items():
            if (type(award.get("id")) is not int or str(award["id"]) != ident
                    or type(award.get("stars")) is not int or not 0 < award["stars"] <= len(row["stages"]) * 3
                    or not isinstance(award.get("reward"), list) or not award["reward"]):
                raise ValueError("遺跡探索章节奖励配置无效")
    for key, row in value["groups"].items():
        if (type(row.get("id")) is not int or str(row["id"]) != key
                or not isinstance(row.get("name"), str) or not row["name"]
                or type(row.get("free")) is not int or row["free"] != 1
                or type(row.get("wishSlots")) is not int or row["wishSlots"] != 4
                or not isinstance(row.get("tokens"), list) or not row["tokens"]
                or any(type(bid) is not int or bid <= 0 for bid in row["tokens"])):
            raise ValueError("遺跡探索免费祈禱配置无效")
    return value


def state(codec, reply, rules=None):
    rules = load_rules() if rules is None else rules
    value = deepcopy(_typed_reward_reply(codec, 25200, reply))
    known = {stage["dungeon"] for row in rules["chapters"].values() for stage in row["stages"].values()}
    if (value["count"] > rules["dailyCount"] + rules["purchaseLimit"]
            or value["buy_count"] > rules["purchaseLimit"]
            or value["max_dun_id"] and value["max_dun_id"] not in known):
        raise ValueError("遺跡探索次数或最高通关身份无效")
    seen = set()
    for row in value["chapter_info"]:
        rule = rules["chapters"].get(str(row["id"]))
        if (rule is None or row["id"] in seen or row["is_finish"] not in (0, 1, 2)
                or row["all_star"] > len(rule["stages"]) * 3):
            raise ValueError("遺跡探索章节、星级或通关状态无效")
        seen.add(row["id"])
        ids = [award["id"] for award in row["award_info"]]
        if (len(set(ids)) != len(ids) or set(ids) != {int(key) for key in rule["awards"]}
                or any(award["flag"] not in (0, 1, 2)
                       or award["flag"] in (1, 2)
                       and row["all_star"] < rule["awards"][str(award["id"])]["stars"]
                       for award in row["award_info"])):
            raise ValueError("遺跡探索章节奖励档位或星数不符")
        row["award_info"].sort(key=lambda award: award["id"])
    value["chapter_info"].sort(key=lambda row: row["id"])
    return value


def chapter_state(codec, reply, chapter, rules=None):
    rules = load_rules() if rules is None else rules
    value = deepcopy(_typed_reward_reply(codec, 25201, reply))
    if value["id"] != chapter or str(chapter) not in rules["chapters"]:
        raise ValueError("遺跡探索章节明细身份不符")
    seen = set()
    for row in value["dun_info"]:
        rule = rules["chapters"][str(chapter)]["stages"].get(str(row["id"]))
        flags = row["star_info"]
        if (rule is None or row["id"] in seen or row["state"] not in (0, 1, 2) or row["star"] > 3
                or len({item["star_id"] for item in flags}) != len(flags)
                or any(item["star_id"] not in rule["starIds"] or item["flag"] not in (0, 1) for item in flags)
                or row["star"] != sum(item["flag"] for item in flags)):
            raise ValueError("遺跡探索关卡身份、三星记录或状态无效")
        seen.add(row["id"])
        flags.sort(key=lambda item: item["star_id"])
    if value["all_star"] != sum(row["star"] for row in value["dun_info"]):
        raise ValueError("遺跡探索章节星数与明细不符")
    value["dun_info"].sort(key=lambda row: row["id"])
    return value


def prayer_state(codec, reply, rules=None):
    rules = load_rules() if rules is None else rules
    value = P.state(codec, 25219, reply)
    for row in value["recruit_list"]:
        config = rules["groups"].get(str(row["group_id"]))
        wishes = row["lucky_holy_eqm"]
        if (config is None or row["free_times"] > config["free"]
                or len({wish["pos"] for wish in wishes}) != len(wishes)
                or any(not 1 <= wish["pos"] <= config["wishSlots"] for wish in wishes)):
            raise ValueError("遺跡探索免费次数或心愿位置无效")
        wishes.sort(key=lambda wish: wish["pos"])
    return value


def ready_chapters(value):
    return [(row["id"], award["id"]) for row in value["chapter_info"]
            for award in row["award_info"] if award["flag"] == 1]


def confirmed_chapter(before, after, chapter, award):
    expected = deepcopy(before)
    row = next(row for row in expected["chapter_info"] if row["id"] == chapter)
    target = next(row for row in row["award_info"] if row["id"] == award)
    if target["flag"] != 1:
        return False
    target["flag"] = 2
    return expected == after


def confirmed_draw(before, after, group, now=None):
    expected = deepcopy(before)
    old = next(row for row in expected["recruit_list"] if row["group_id"] == group)
    new = next((row for row in after["recruit_list"] if row["group_id"] == group), None)
    if new is None or old["is_open"] != 1 or old["free_times"] <= 0:
        return False
    old["free_times"] -= 1
    old["all_award_count"] += 1
    # This countdown also depends on the random equipment grade returned.
    old["baodi_count"] = new["baodi_count"]
    if expected == after:
        return True
    if type(now) is not int:
        return False
    midnight = ((now + 28800) // 86400 + 1) * 86400 - 28800
    if old["reset_time"] > now:
        return False
    old["reset_time"] = midnight
    if expected == after:
        return True
    # Live 25219 confirms one free prayer can consume the shared daily cooldown.
    for row in expected["recruit_list"]:
        if row["group_id"] != group and row["free_times"] == 1 and row["reset_time"] <= now:
            row.update(free_times=0, reset_time=midnight)
    return expected == after


def run_heaven(r, params=None, log=None, stop=None, route="heaven"):
    session = _PinnedClaimSession(r, stop, "遺跡探索")
    summary = {"kind": "heaven", "route": route, "claims": 0, "progressClaims": 0,
               "draws": 0, "sweeps": 0, "rewards": []}
    log = log or (lambda _: None)
    done = 0
    try:
        ps = _options(params, ("claim", "claim_award", "claim_progress", "free_draw", "sweep",
                               "dry_run", "buy_count", "do_challenge"))
        claim_cap, draw_cap, sweep_cap = ps.get("max_claim", 144), ps.get("max_draw", 2), ps.get("max_sweep", 3)
        if (type(claim_cap) is not int or not 0 <= claim_cap <= 200
                or type(draw_cap) is not int or not 0 <= draw_cap <= 6
                or type(sweep_cap) is not int or not 0 <= sweep_cap <= 20):
            raise ValueError("遺跡探索领奖/免费祈禱/扫荡上限必须为0至200/6/20")
        preview = ps.get("dry_run", False)
        if not preview and (ps.get("buy_count", False) or ps.get("do_challenge", False)):
            raise ValueError("遺跡探索新关挑战与购买请在游戏内手动操作；未自动发包")
        rules, codec = load_rules(), session.reader.client.codec
        day = (session.reader.client.now() + 28800) // 86400

        def check():
            session.check()
            if (session.reader.client.now() + 28800) // 86400 != day:
                raise RuntimeError("遺跡探索任务已经跨日，未继续操作")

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
            if not valid_asset_snapshot(value) or not {"gold", "red_gold", "coin"} <= set(value):
                raise ValueError("遺跡探索金币及鑽石余额未确认")
            return value

        def tokens():
            value = query(10500)
            _typed_reward_reply(codec, 10500, value)
            ids = {bid for group in rules["groups"].values() for bid in group["tokens"]}
            return {bid: sum(row["quantity"] for row in bag_snapshot_rows(value) if row["base_id"] == bid)
                    for bid in ids}

        def no_spend(before, after):
            if any(after[key] < before[key] for key in ("gold", "red_gold", "coin")):
                raise ValueError("遺跡探索免费操作出现资源扣减，未继续操作")

        current = state(codec, query(25200), rules)
        summary["lastState"] = current
        claim = ps.get("claim_award" if route == "heavenruins" else "claim", True)
        while claim and not preview and summary["claims"] + summary["progressClaims"] < claim_cap:
            todo = ready_chapters(current)
            if not todo:
                break
            chapter, award = todo[0]
            fresh = state(codec, query(25200), rules)
            if fresh != current:
                raise ValueError("遺跡探索领奖前章节状态变化，未发送")
            reply = _typed_reward_reply(codec, 25215, query(25215, {"id": chapter, "award_id": award}))
            record = session.records[-1]
            record.update(before=fresh)
            if reply["code"] != 1 or reply["id"] != chapter:
                raise ValueError("遺跡探索章节奖励被拒绝或身份不符，未重发")
            after = state(codec, query(25200), rules)
            ack_flags = sorted(reply["award_info"], key=lambda row: row["id"])
            if (not confirmed_chapter(fresh, after, chapter, award) or ack_flags != next(
                    row["award_info"] for row in after["chapter_info"] if row["id"] == chapter)):
                raise ValueError("遺跡探索章节奖励新状态未确认，未重发")
            record.update(after=after, confirmed=True)
            done += 1
            summary["claims"] += 1
            current = after
            summary["lastState"] = current
            log(f"  遺跡探索第{chapter}章第{award}档奖励已确认")
        prayer = prayer_state(codec, query(25219), rules)
        summary["lastPrayer"] = prayer

        def progress_claims():
            nonlocal prayer, done
            while (ps.get("claim_progress", True) and not preview
                   and summary["claims"] + summary["progressClaims"] < claim_cap):
                plan = P.ready(25219, prayer)
                if not plan:
                    break
                command, values = plan[0]
                fresh = prayer_state(codec, query(25219), rules)
                if fresh != prayer:
                    raise ValueError("祈禱進度獎勵领取前状态已变化，未发送")
                reply = _typed_reward_reply(codec, command, query(command, values))
                record = session.records[-1]
                record["before"] = fresh
                if reply["flag"] != 1:
                    raise ValueError("祈禱進度獎勵被拒绝，未重发")
                after = prayer_state(codec, query(25219), rules)
                if not P.confirmed_after(command, fresh, after, values):
                    raise ValueError("祈禱進度獎勵新状态未确认，未重发")
                record.update(after=after, confirmed=True)
                prayer = after
                summary["lastPrayer"] = prayer
                summary["progressClaims"] += 1
                done += 1
                log("  祈禱進度獎勵已确认")

        progress_claims()
        groups = sorted((row["group_id"] for row in prayer["recruit_list"]
                         if row["is_open"] == 1 and row["free_times"] > 0), reverse=True)
        for group in groups[:draw_cap] if ps.get("free_draw", True) and not preview else []:
            fresh = prayer_state(codec, query(25219), rules)
            if fresh != prayer:
                raise ValueError("遺跡探索免费祈禱前状态已变化，未发送")
            if not any(row["group_id"] == group and row["free_times"] > 0
                       and row["is_open"] == 1 for row in fresh["recruit_list"]):
                continue
            bag, money = tokens(), assets()
            observed = session.reader.client.now()
            reply = _typed_reward_reply(codec, 25217, query(
                25217, {"group_id": group, "times": 1, "recruit_type": 1}))
            record = session.records[-1]
            record.update(before=fresh, beforeTokens=bag, beforeAssets=money, observedAt=observed)
            if (reply["group_id"] != group or reply["times"] != 1 or reply["recruit_type"] != 1
                    or not reply["rewards"]
                    or any(not row["base_id"] or not row["num"] for row in reply["rewards"])):
                raise ValueError("遺跡探索免费祈禱奖励或身份未确认，未重发")
            after = prayer_state(codec, query(25219), rules)
            after_bag, after_money = tokens(), assets()
            record.update(after=after, afterTokens=after_bag, afterAssets=after_money)
            no_spend(money, after_money)
            if not confirmed_draw(fresh, after, group, observed) or bag != after_bag:
                raise ValueError("遺跡探索免费次数、累计进度或信物余额未确认，未重发")
            record["confirmed"] = True
            prayer = after
            summary["lastPrayer"] = prayer
            summary["draws"] += 1
            summary["rewards"].extend(reply["rewards"])
            done += 1
            log(f"  {rules['groups'][str(group)]['name']}免费祈禱已确认，未消耗信物或鑽石")
        progress_claims()
        if ps.get("sweep", False) and not preview and sweep_cap and current["count"]:
            target = None
            for chapter in reversed(current["chapter_info"]):
                if chapter["all_star"] < 3:
                    continue
                detail = chapter_state(codec, query(25201, {"id": chapter["id"]}), chapter["id"], rules)
                if detail["all_star"] != chapter["all_star"]:
                    raise ValueError("遺跡探索扫荡章节星数已变化，未发送")
                todo = [row for row in detail["dun_info"] if row["state"] == 2 and row["star"] == 3]
                if todo:
                    target = (chapter["id"], todo[-1]["id"], detail)
                    break
            if target is None:
                raise ValueError("遺跡探索没有确认的三星扫荡关卡；未挑战新关，保留待办")
            chapter, order, detail = target
            while current["count"] and summary["sweeps"] < sweep_cap:
                fresh = state(codec, query(25200), rules)
                new_detail = chapter_state(codec, query(25201, {"id": chapter}), chapter, rules)
                if fresh != current or new_detail != detail:
                    raise ValueError("遺跡探索扫荡前次数或关卡状态变化，未发送")
                money = assets()
                reply = _typed_reward_reply(codec, 25208, query(25208, {"id": chapter, "order_id": order}))
                record = session.records[-1]
                record.update(before=fresh, chapterBefore=detail, beforeAssets=money)
                if reply["code"] != 1 or reply["count"] != current["count"] - 1:
                    raise ValueError("遺跡探索扫荡被拒绝或次数不符，未重发")
                after = state(codec, query(25200), rules)
                after_detail = chapter_state(codec, query(25201, {"id": chapter}), chapter, rules)
                after_money = assets()
                record.update(after=after, chapterAfter=after_detail, afterAssets=after_money)
                expected = dict(current, count=current["count"] - 1)
                no_spend(money, after_money)
                if after != expected or after_detail != detail:
                    raise ValueError("遺跡探索扫荡新次数或关卡未确认，未重发")
                record["confirmed"] = True
                done += 1
                summary["sweeps"] += 1
                current = after
                summary["lastState"] = current
                log("  遺跡探索三星关卡扫荡已确认，未购买次数")
        summary["remainingChapters"] = len(ready_chapters(current))
        summary["remainingProgress"] = len(P.ready(25219, prayer))
        detail = (f"遺跡探索确认章节奖{summary['claims']}、祈禱进度奖{summary['progressClaims']}、"
                  f"免费祈禱{summary['draws']}、扫荡{summary['sweeps']}；未购买")
        return TaskResult(True, done, detail, [summary] + session.records,
                          skipped=preview, idle=not preview and done == 0)
    except Exception as error:
        return TaskResult(False, done, "遺跡探索未完成：" + _error(error),
                          [summary] + session.records)
