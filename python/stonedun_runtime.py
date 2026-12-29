"""Resource dungeons with native limits and independently confirmed spending."""

from copy import deepcopy
from contextlib import contextmanager, ExitStack
import hashlib
import json
from pathlib import Path

from daily_rewards_runtime import _PinnedClaimSession, _options, _typed_reward_reply, _error
from paths import APP_DIR, res_path
from task_registry import TaskResult

PAID_RECEIPTS = Path(APP_DIR) / "stonedun_paid_receipts"


@contextmanager
def paid_receipt(role):
    from unattended_runtime import atomic_json
    if (not isinstance(role, dict) or type(role.get("rid")) is not int or role["rid"] <= 0
            or not isinstance(role.get("srv_id"), str) or not role["srv_id"]):
        raise ValueError("星神副本付费角色身份缺失")
    identity = [role["rid"], role["srv_id"]]
    path = PAID_RECEIPTS / (hashlib.sha256(json.dumps(identity).encode()).hexdigest() + ".json")
    path.parent.mkdir(parents=True, exist_ok=True)
    lock = path.with_suffix(".lock")
    handle = lock.open("x")
    try:
        receipt = json.loads(path.read_text(encoding="utf-8")) if path.exists() else {
            "schema": 1, "role": identity, "pending": None, "confirmed": []}
        if (not isinstance(receipt, dict) or receipt.get("schema") != 1
                or receipt.get("role") != identity or "pending" not in receipt
                or not isinstance(receipt.get("confirmed"), list)):
            raise ValueError("星神副本付费收据无效")
        if receipt["pending"] is not None:
            raise RuntimeError("星神副本有未确认扣款，未重发")

        def write(pending, confirmed=None):
            receipt["pending"] = pending
            if confirmed is not None:
                receipt["confirmed"].append(deepcopy(confirmed))
            atomic_json(path, receipt)
        yield write
    finally:
        handle.close()
        lock.unlink()


def current_vip(session):
    from panel_role import _latest_push, _role_base_valid
    base = _latest_push(session.reader.reader, 10301)
    if (not _role_base_valid(base)
            or tuple(base[key] for key in ("rid", "srv_id", "name")) != session.identity):
        raise ValueError("星神副本当前角色VIP未确认")
    return base["vip_lev"]


def attempt_limit(rules, kind, vip, star_full):
    if kind != 6 or not star_full:
        return rules["free"]
    attempts = rules["types"]["6"]["attempts"]
    limit = rules["free"]
    while str(limit + 1) in attempts and attempts[str(limit + 1)]["vip"] <= vip:
        limit += 1
    return limit


def load_rules():
    value = json.loads(Path(res_path("stonedun_cfg.json")).read_text(encoding="utf-8"))
    if (value.get("schema") != 1 or type(value.get("free")) is not int or value["free"] != 2
            or not isinstance(value.get("types"), dict)
            or set(value["types"]) != {str(i) for i in range(1, 7)}
            or value.get("order") != [1, 4, 2, 3, 5, 6]):
        raise ValueError("日常副本原生免费规则缺失或已改变")
    seen = set()
    for key, row in value["types"].items():
        if (not isinstance(row, dict) or type(row.get("id")) is not int or str(row["id"]) != key
                or not isinstance(row.get("name"), str) or not row["name"]
                or not isinstance(row.get("activate"), list) or len(row["activate"]) != 1
                or len(row["activate"][0]) != 2 or row["activate"][0][0] != "lev"
                or type(row["activate"][0][1]) is not int or row["activate"][0][1] <= 0
                or not isinstance(row.get("attempts"), dict) or not row["attempts"]
                or not isinstance(row.get("stages"), dict) or not row["stages"]):
            raise ValueError("日常副本身份、开启或关卡配置无效")
        for index, cost in row["attempts"].items():
            if (not index.isdecimal() or int(index) <= 0
                    or not isinstance(cost, dict)
                    or any(type(cost.get(field)) is not int or cost[field] < 0 for field in ("vip", "cost"))
                    or (int(index) <= value["free"] and (cost["vip"] or cost["cost"]))):
                raise ValueError("日常副本免费次数价格无效")
        if not {"1", "2"} <= set(row["attempts"]):
            raise ValueError("日常副本免费次数表不完整")
        for ident, stage in row["stages"].items():
            if (not isinstance(stage, dict)
                    or any(type(stage.get(field)) is not int or not 0 <= stage[field] <= 0xffffffff
                           for field in ("id", "dun_type", "difficulty", "pre_id", "lev_limit", "power"))
                    or stage["id"] <= 0 or str(stage["id"]) != ident or stage["id"] in seen
                    or stage["dun_type"] != row["id"] or stage["difficulty"] <= 0
                    or (stage["pre_id"] and str(stage["pre_id"]) not in row["stages"])):
                raise ValueError("日常副本关卡归属或前置配置无效")
            seen.add(stage["id"])
    return value


def state(codec, reply, rules=None):
    rules = load_rules() if rules is None else rules
    value = deepcopy(_typed_reward_reply(codec, 13030, reply))
    seen = set()
    for row in value["list"]:
        if (str(row["type"]) not in rules["types"] or row["type"] in seen
                or row["day_num"] > len(rules["types"][str(row["type"])]["attempts"])):
            raise ValueError("日常副本类型、次数未知或重复")
        seen.add(row["type"])
    passed = [row["id"] for row in value["pass_list"]]
    known = {int(ident) for row in rules["types"].values() for ident in row["stages"]}
    if len(set(passed)) != len(passed) or not set(passed) <= known:
        raise ValueError("日常副本通关列表未知或重复")
    value["list"].sort(key=lambda row: row["type"])
    value["pass_list"].sort(key=lambda row: row["id"])
    return value


def select_stage(current, kind, level, power, sweep, challenge, rules):
    passed = {row["id"] for row in current["pass_list"]}
    rows = sorted(rules["types"][str(kind)]["stages"].values(),
                  key=lambda row: (row["difficulty"], row["id"]))
    eligible = [row for row in rows if row["lev_limit"] <= level and row["power"] <= power]
    if sweep:
        completed = [row for row in eligible if row["id"] in passed]
        if completed:
            return 13032, completed[-1]
    if challenge:
        fresh = [row for row in eligible if row["id"] not in passed
                 and (not row["pre_id"] or row["pre_id"] in passed)]
        if fresh:
            return 13031, fresh[0]
    return None


def confirmed(before, after, kind, command, ident, won=True):
    expected = deepcopy(before)
    row = next(row for row in expected["list"] if row["type"] == kind)
    row["day_num"] += 1
    if command == 13031 and won:
        expected["pass_list"].append({"id": ident})
        expected["pass_list"].sort(key=lambda row: row["id"])
    return expected == after


def run_stonedun(r, params=None, log=None, stop=None):
    session = _PinnedClaimSession(r, stop, "日常副本")
    summary = {"kind": "stonedun", "confirmed": 0, "swept": 0, "battles": 0,
               "lost": False, "perType": {}, "blocked": [], "paid": 0, "spentGold": 0}
    log = log or (lambda _: None)
    try:
        ps = _options(params, ("sweep", "do_challenge", "dry_run", "clear_free", "star_full"))
        rounds, only, legacy_id = ps.get("max_sweep", 6), ps.get("types"), ps.get("dun_id", 1)
        timeout = ps.get("wait_seconds", 60)
        if (type(rounds) is not int or not 0 <= rounds <= 12
                or type(legacy_id) is not int or legacy_id != 1
                or type(timeout) is not int or not 1 <= timeout <= 180
                or only is not None and (not isinstance(only, list)
                    or any(type(kind) is not int or kind not in range(1, 7) for kind in only)
                    or len(set(only)) != len(only))):
            raise ValueError("日常副本轮数须为0至12，类型须唯一且为1至6；旧副本ID仅兼容1")
        rules, codec = load_rules(), session.reader.client.codec
        star_full = ps.get("star_full", False) and ps.get("sweep", True)
        day = (session.reader.client.now() + 28800) // 86400

        def check():
            session.check()
            if (session.reader.client.now() + 28800) // 86400 != day:
                raise RuntimeError("日常副本已经跨日，未继续操作")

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
            if (not valid_asset_snapshot(value) or not {"lev", "gold", "coin", "red_gold"} <= set(value)
                    or value["lev"] <= 0):
                raise ValueError("日常副本等级、金币及鑽石未确认")
            return value

        def power():
            from panel_role import fetch_power
            check()
            value = fetch_power(session.reader.reader)
            check()
            if not value or type(value.get("max_power")) is not int:
                raise ValueError("日常副本当前连接最高战力未确认")
            return value["max_power"]

        current = state(codec, query(13030), rules)
        summary["lastState"] = current
        kinds = [kind for kind in rules["order"] if only is None or kind in only]
        if (ps.get("dry_run", False) or not rounds or not kinds
                or not ps.get("sweep", True) and not ps.get("do_challenge", True)):
            return TaskResult(True, 0, "日常副本仅查看；未挑战、扫荡或购买",
                              [summary] + session.records, skipped=ps.get("dry_run", False),
                              idle=not ps.get("dry_run", False))
        selected = {row["type"]: row["day_num"] for row in current["list"] if row["type"] in kinds}
        if (not (star_full and 6 in kinds) and selected
                and all(count >= rules["free"] for count in selected.values()) and set(selected) == set(kinds)):
            return TaskResult(True, 0, "日常副本所选免费次数已用完，未购买",
                              [summary] + session.records, idle=True)
        money = assets()
        unlocked = [kind for kind in kinds if money["lev"] >= rules["types"][str(kind)]["activate"][0][1]]
        missing = set(unlocked) - {row["type"] for row in current["list"]}
        if missing:
            raise ValueError("日常副本已开启类型回包不完整，未假定免费次数")
        vip = current_vip(session) if star_full and 6 in unlocked else 0
        limits = {kind: attempt_limit(rules, kind, vip, star_full) for kind in unlocked}
        summary["limits"] = limits
        # The star-god switch owns its full native quota; other types retain the saved round cap.
        for index in range(max(rounds, limits.get(6, 0) if star_full else 0)):
            changed = False
            for kind in unlocked:
                used = next(row["day_num"] for row in current["list"] if row["type"] == kind)
                if (used >= limits[kind] or str(kind) in summary["blocked"]
                        or index >= rounds and not (kind == 6 and star_full)):
                    continue
                cost = rules["types"][str(kind)]["attempts"].get(str(used + 1))
                paid = bool(cost and cost["cost"])
                if (not cost or paid and not (kind == 6 and star_full and cost["vip"] <= vip)
                        or not paid and cost["vip"] != 0):
                    raise ValueError("日常副本下一次并非原生免费次数，未发送")
                money = assets()
                if paid and (money["gold"] < cost["cost"] or money["red_gold"]):
                    raise ValueError("星神副本鑽石不足或含未确认支付顺序的紅鑽，保留剩余次数")
                route = select_stage(current, kind, money["lev"], power(),
                                     ps.get("sweep", True), ps.get("do_challenge", True) and not paid, rules)
                if route is None:
                    summary["blocked"].append(str(kind))
                    continue
                command, target = route
                fresh = state(codec, query(13030), rules)
                if fresh != current:
                    raise ValueError("日常副本使用前次数或通关状态已变化，未发送")
                if command == 13031:
                    busy = _typed_reward_reply(codec, 20030, query(20030))
                    if busy["is_in_combat"] != 0:
                        raise ValueError("当前已有战斗，未发起日常副本挑战")
                cursor = len(session.reader.client.frames)
                with ExitStack() as stack:
                    debit = write = None
                    if paid:
                        from spending import spending
                        write = stack.enter_context(paid_receipt(getattr(session.bot, "role", None)))
                        debit = stack.enter_context(spending(session.reader.client, "stargod",
                                                           cost["cost"], money["gold"]))
                        check()
                        if current_vip(session) != vip:
                            raise ValueError("星神副本VIP已变化，未继续付费")
                        write({"day": day, "before": fresh, "target": target["id"],
                               "cost": cost["cost"], "gold": money["gold"]})
                        debit.sent()
                    reply = query(command, {"id": target["id"]})
                    record = session.records[-1]
                    record.update(before=fresh, beforeAssets=money, type=kind,
                                  target=target["id"], cost=cost["cost"])
                    _typed_reward_reply(codec, command, reply)
                    if reply["code"] != 1 or command == 13032 and reply["id"] != target["id"]:
                        raise ValueError("日常副本请求被拒绝或身份不符，未降级轮试或重发")
                    if paid:
                        after, after_money = state(codec, query(13030), rules), assets()
                        record.update(after=after, afterAssets=after_money)
                        if (not confirmed(fresh, after, kind, command, target["id"])
                                or money["gold"] - after_money["gold"] != cost["cost"]
                                or after_money["red_gold"] != money["red_gold"]
                                or after_money["coin"] < money["coin"]):
                            raise ValueError("星神副本次数或实际扣钻未确认，保留收据且未重发")
                        check()
                        debit.confirm(cost["cost"])
                        write(None, {"day": day, "target": target["id"], "cost": cost["cost"],
                                     "before": fresh, "after": after})
                        summary["paid"] += 1
                        summary["spentGold"] += cost["cost"]
                won = True
                if command == 13031:
                    import daily_runtime
                    def stopped():
                        check()
                        return False
                    result = daily_runtime.wait_battle(session.reader.client, cursor, timeout=timeout,
                                                      combat_type=14, stop=stopped, idle_timeout=20, log=log)
                    check()
                    if result is None:
                        raise ValueError("日常副本结算未确认，未重复挑战")
                    record["settlement"] = result
                    won = result["result"] == 1
                if not paid:
                    after, after_money = state(codec, query(13030), rules), assets()
                record.update(after=after, afterAssets=after_money)
                if (not confirmed(fresh, after, kind, command, target["id"], won)
                        or not paid and any(after_money[key] < money[key] for key in ("gold", "red_gold", "coin"))):
                    raise ValueError("日常副本新次数、通关或免费资源未确认，未重发")
                record["confirmed"] = True
                summary["confirmed"] += 1
                summary["swept" if command == 13032 else "battles"] += 1
                summary["perType"][str(kind)] = summary["perType"].get(str(kind), 0) + 1
                current = after
                summary["lastState"] = current
                changed = True
                log(f"  {rules['types'][str(kind)]['name']}确认{'付费' if paid else '免费'}"
                    f"{'扫荡' if command == 13032 else '挑战'}1次")
                if not won:
                    summary["lost"] = True
                    raise ValueError("日常副本本场未通关，保留真实结果，未追加挑战")
            if not changed:
                break
        if summary["blocked"]:
            names = "、".join(rules["types"][kind]["name"] for kind in summary["blocked"])
            raise ValueError(names + "没有符合条件的扫荡或挑战关卡；保留待办")
        detail = (f"日常副本确认免费{summary['confirmed'] - summary['paid']}次；"
                  f"星神副本付费{summary['paid']}次，消耗{summary['spentGold']}鑽石")
        return TaskResult(True, summary["confirmed"], detail, [summary] + session.records,
                          idle=summary["confirmed"] == 0)
    except Exception as error:
        return TaskResult(False, summary["confirmed"], "日常副本未完成：" + _error(error),
                          [summary] + session.records)
