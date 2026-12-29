"""Daily guild-boss actions on one pinned session, without mutation retries."""

from copy import deepcopy
from contextlib import contextmanager, ExitStack
import hashlib
import json
from pathlib import Path
import time

from query_runtime import QueryReader, validate_fields
from paths import APP_DIR

PAID_RECEIPTS = Path(APP_DIR) / "guildboss_paid_receipts"


def same_paid_state(before, after, elapsed):
    """Other guild members can lower HP; personal counters and boss IDs stay pinned."""
    hp_before = {row["boss_id"]: row["hp"] for row in before["info"]}
    hp_after = {row["boss_id"]: row["hp"] for row in after["info"]}
    return (dict(before, ref_time=after["ref_time"], info=after["info"]) == after
            and 0 <= before["ref_time"] - after["ref_time"] <= elapsed + 3
            and hp_before.keys() == hp_after.keys()
            and all(0 <= hp_after[key] <= hp_before[key] for key in hp_before))


@contextmanager
def paid_receipt(role):
    from unattended_runtime import atomic_json
    if (not isinstance(role, dict) or type(role.get("rid")) is not int or role["rid"] <= 0
            or not isinstance(role.get("srv_id"), str) or not role["srv_id"]):
        raise ValueError("公會Boss付费角色身份缺失")
    identity = [role["rid"], role["srv_id"]]
    path = PAID_RECEIPTS / (hashlib.sha256(json.dumps(identity).encode()).hexdigest() + ".json")
    path.parent.mkdir(parents=True, exist_ok=True)
    lock = path.with_suffix(".lock")
    handle = lock.open("x")
    try:
        state = json.loads(path.read_text(encoding="utf-8")) if path.exists() else {
            "schema": 1, "role": identity, "pending": None}
        if (not isinstance(state, dict) or state.get("schema") != 1
                or state.get("role") != identity or "pending" not in state):
            raise ValueError("公會Boss付费收据无效")
        if state["pending"] is not None:
            raise RuntimeError("公會Boss存在未确认的付费扫荡，未重发")
        def write(pending):
            atomic_json(path, dict(state, pending=pending))
        yield write
    finally:
        handle.close()
        lock.unlink()


def run_guildboss(session, log=None, dry=False, want=3, buy_limit=0, stop=None):
    import daily_runtime as DR
    import formation_data as FD
    import panel_partner as PP

    log = log or (lambda _: None)
    reader = QueryReader(session, stop)
    client = reader.client
    bot = getattr(session, "bot", None) or getattr(session, "_bot", None)
    role = deepcopy(getattr(bot, "role", None))
    out = {"ok": False, "idle": False, "dry": dry, "bought": 0, "fought": 0,
           "swept": 0, "gold": 0, "msg": "", "evidence": [], "attempted": 0}
    records = out["evidence"]
    initial_day = None
    info_read_at = None

    def check():
        reader.check()
        if getattr(bot, "role", None) != role:
            raise RuntimeError("公會Boss角色已变化，未继续操作")
        if getattr(client, "_transport_err", None):
            raise RuntimeError("公會Boss连接异常，未重发操作")
        if initial_day is not None and (client.now() + 28800) // 86400 != initial_day:
            raise RuntimeError("公會Boss已跨日，未继续付费操作")

    def can_buy(state):
        return buy_limit == 1 and state["buy_count"] == 0 and out["bought"] == 0

    def money():
        value = reader.assets(refresh=True)
        validate_fields(client.codec.recv["10302"], value)
        return value

    def paid_sweep(fresh, boss, current):
        nonlocal initial_day
        before_read = info_read_at
        now = client.now()
        if type(now) is not int or now < 0:
            raise ValueError("公會Boss服务器日期未确认")
        initial_day = (now + 28800) // 86400
        with paid_receipt(role) as write, ExitStack() as stack:
            before = money()
            if before["gold"] < 20 or before["red_gold"]:
                raise ValueError("公會Boss可用钻石不足20或含未确认支付顺序的紅鑽，未购买")
            preflight = info()
            records.append({"phase": "paidPreflight", "before": fresh, "after": preflight})
            if (not same_paid_state(fresh, preflight, time.monotonic() - before_read)
                    or not any(row["boss_id"] == boss and row["hp"] > 0 for row in preflight["info"])
                    or daily() != current):
                raise RuntimeError("公會Boss付费前状态变化，未扫荡")
            check()
            from spending import spending
            debit = stack.enter_context(spending(client, "guildboss", 20, before["gold"]))
            write({"day": initial_day, "boss": boss, "max_gold": 20,
                   "before": deepcopy(fresh), "gold": before["gold"]})
            cursor = len(client.frames)
            out["attempted"] += 1
            debit.sent()
            reply = query(21317, {"boss_id": boss})
            if reply["code"] != 1 or reply["do_count"] != 1:
                raise RuntimeError("公會Boss付费扫荡未确认，未重发")
            after_daily, after = advance(current, 1), info()
            same_target(fresh, after, boss)
            if after["count"] != 0 or after["buy_count"] != 1:
                raise RuntimeError("公會Boss付费扫荡购买计数未确认")
            pushes = [body for command, body in client.frames[cursor:] if command == 10302]
            if not pushes:
                reader.call(client.send, 10300, {})
                reader.call(client.pump, seconds=6, until=lambda command: command == 10302)
                pushes = [body for command, body in client.frames[cursor:] if command == 10302]
            if not pushes:
                raise RuntimeError("公會Boss付费后缺少新资产回包")
            after_money = pushes[-1]
            if isinstance(after_money, bytes):
                after_money = client.codec.decode(10302, after_money)
            validate_fields(client.codec.recv["10302"], after_money)
            spent = before["gold"] - after_money["gold"]
            if not 0 <= spent <= 20 or after_money["red_gold"] != before["red_gold"]:
                raise RuntimeError("公會Boss钻石变化超出20钻授权，停止后续操作")
            check()
            records.append({"phase": "paidSweepConfirmed", "gold": spent,
                            "before": fresh, "after": after, "dailyAfter": after_daily})
            debit.confirm(spent)
            write(None)
            out["bought"] += 1
            out["swept"] += 1
            out["gold"] += spent
            return after_daily

    def query(command, values=None, seconds=6):
        check()
        record = {"cmd": command, "vals": deepcopy(values or {}), "confirmed": False}
        records.append(record)
        value = reader.send(command, values or {}, secs=seconds)
        check()
        record["reply"] = value
        fields = client.codec.recv.get(str(command))
        if not isinstance(fields, list) or not fields:
            raise ValueError("公會Boss协议定义缺失")
        try:
            validate_fields(fields, value)
        except ValueError as error:
            raise ValueError(f"公會Boss {command} 回包未确认，未重发") from error
        record["confirmed"] = True
        return value

    def daily():
        data = query(10400)
        rows = [row for row in data["quest_list"] if row["id"] == 90013]
        if len(rows) != 1:
            raise ValueError("公會Boss日常身份未确认")
        row = rows[0]
        if row["finish"] == 2 and not row["progress"]:
            return row
        if row["finish"] not in (0, 1, 2) or len(row["progress"]) != 1:
            raise ValueError("公會Boss日常状态无效")
        progress = row["progress"][0]
        if progress["target_val"] != 3 or not 0 <= progress["value"] <= 3:
            raise ValueError("公會Boss日常进度无效")
        if (row["finish"] in (1, 2)) != (progress["value"] == 3):
            raise ValueError("公會Boss日常完成状态与进度冲突")
        return row

    def progress_value(row):
        return 3 if row["finish"] == 2 else row["progress"][0]["value"]

    def info():
        nonlocal info_read_at
        value = query(21300)
        info_read_at = time.monotonic()
        for field in ("info", "combat_info"):
            ids = [row["boss_id"] for row in value[field]]
            if any(ident == 0 for ident in ids) or len(set(ids)) != len(ids):
                raise ValueError("公會Boss列表身份无效")
        return value

    def same_target(before, after, boss):
        if (before["fid"] != after["fid"]
                or not any(row["boss_id"] == boss for row in after["info"])):
            raise RuntimeError("公會Boss章节或目标已变化，未继续操作")

    def consumption(before, boss):
        after = info()
        same_target(before, after, boss)
        if (before["count"] <= 0 or after["count"] != before["count"] - 1
                or after["buy_count"] != before["buy_count"]):
            raise RuntimeError("公會Boss免费次数消耗或购买计数异常，未继续操作")
        return after

    def idle():
        deadline = time.monotonic() + 20
        while True:
            check()
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise RuntimeError("公會Boss战斗锁20秒内未释放，未继续操作")
            value = query(20030, seconds=min(3, remaining))
            if value["is_in_combat"] not in (0, 1):
                raise ValueError("公會Boss战斗锁状态无效")
            if value["is_in_combat"] == 0:
                return
            reader.call(client.pump, seconds=min(.25, max(0, deadline - time.monotonic())))

    def squad():
        # PartnerConst.Fun_Form.GuildDun_AD is 4; 7 is the legacy endless mode.
        saved = query(11211, {"type": 4})
        if saved["type"] != 4:
            raise ValueError("公會Boss保存阵容类型不匹配")
        heroes = reader.call(PP.fetch_partners, reader, log)
        owned = {hero["partner_id"]: hero for hero in heroes}
        if saved["pos_info"]:
            # Native check6team() uses the six-slot layout but retains the wire ID.
            layout_type = saved["formation_type"]
            if layout_type < 10:
                layout_type += 10
            formation = FD.by_type(layout_type)
            if formation is None:
                raise ValueError("公會Boss保存阵法无效")
            legal = {row["order"] for row in formation["pos_list"]}
            positions, ids, bids = set(), set(), set()
            for row in saved["pos_info"]:
                hero = owned.get(row["id"])
                if (row["pos"] not in legal or row["pos"] in positions
                        or row["id"] in ids or hero is None or hero["bid"] in bids):
                    raise ValueError("公會Boss保存阵容不合法，未截断或覆盖")
                positions.add(row["pos"])
                ids.add(row["id"])
                bids.add(hero["bid"])
            return {key: deepcopy(saved[key])
                    for key in ("formation_type", "pos_info", "hallows_id")}
        picked, bids = [], set()
        for hero in sorted(heroes, key=lambda row: -row["power"]):
            if hero["power"] > 0 and hero["bid"] not in bids:
                picked.append(hero)
                bids.add(hero["bid"])
            if len(picked) == 6:
                break
        if len(picked) != 6:
            raise ValueError("公會Boss没有合法六人临时阵容")
        return {"formation_type": 11, "hallows_id": saved["hallows_id"],
                "pos_info": [{"pos": index, "id": hero["partner_id"]}
                             for index, hero in enumerate(picked, 1)]}

    def advance(before, amount):
        after = daily()
        if progress_value(after) != progress_value(before) + amount:
            raise RuntimeError("公會Boss操作后日常进度未独立确认，未重发")
        return after

    def outcome(ok, message, idle_state=False):
        out.update(ok=ok, msg=message, idle=idle_state)
        log("  " + message)
        return out

    try:
        if (type(dry) is not bool or type(want) is not int or not 0 <= want <= 20
                or type(buy_limit) is not int or not 0 <= buy_limit <= 1):
            raise ValueError("公會Boss参数无效；只允许首档20钻扫荡")
        check()
        if want == 0:
            return outcome(True, "公會Boss次数为零，未查询或操作", True)
        current = out["before"] = daily()
        out["after"] = current
        if current["finish"] in (1, 2):
            return outcome(True, "公會Boss日常已达标，未重复挑战或扫荡", True)
        remaining = min(want, 3 - progress_value(current))
        state = info()
        if not state["info"]:
            raise ValueError("公會Boss当前无目标，未挑战或扫荡")
        boss = state["info"][0]["boss_id"]
        if dry:
            return outcome(True, f"公會Boss预览：最多补{remaining}次，未操作")
        dps = next((row["dps"] for row in state["combat_info"]
                    if row["boss_id"] == boss), 0)
        if state["count"] == 0 and (dps > 0 or progress_value(current) > 0) and not can_buy(state):
            return outcome(True, f"公會Boss免费次数已用完；确认挑战0次、扫荡0次；"
                           f"日常仍缺{3 - progress_value(current)}次，未自动购买", True)
        if dps == 0:
            if state["count"] == 0:
                raise RuntimeError("公會Boss没有免费挑战次数，未购买")
            team = squad()
            idle()
            fresh = info()
            same_target(state, fresh, boss)
            if (fresh["count"] != state["count"] or fresh["buy_count"] != state["buy_count"]
                    or daily() != current):
                raise RuntimeError("公會Boss挑战前状态已变化，未挑战")
            cursor = len(client.frames)
            out["attempted"] += 1
            ack = query(21308, dict(team, boss_id=boss))
            if ack["code"] != 1:
                raise RuntimeError("公會Boss挑战被拒绝，未重发")
            # Preserve the native battle's existing total ceiling. Each idle
            # playback step is bounded, and cancellation is checked per frame.
            def stopped():
                check()
                return False
            settled = DR.wait_battle(client, cursor, timeout=70, idle_timeout=20,
                                     combat_type=9, stop=stopped, log=log)
            check()
            records.append({"battle": settled})
            if settled is None:
                raise RuntimeError("公會Boss本次结算未确认，未重发挑战或扫荡")
            initialized, ready, result_seen, ready_command = False, False, False, None
            for command, raw in client.frames[cursor:]:
                if command not in (20027, 20020, 20013, 20001, 20028, 20006):
                    continue
                value = raw if isinstance(raw, dict) else client.codec.decode(command, raw)
                if not isinstance(value, dict) or any(key.startswith("_") for key in value):
                    raise ValueError("公會Boss本次战斗数据不完整")
                if command in (20001, 20028):
                    if initialized and command == ready_command:
                        if type(value.get("code")) is not int or value["code"] != 1:
                            raise ValueError("公會Boss本次战斗准备未确认")
                        ready = True
                elif type(value.get("combat_type")) is int and value["combat_type"] == 9:
                    if command in (20027, 20020, 20013):
                        initialized = True
                        ready = False
                        ready_command = 20028 if command == 20013 else 20001
                    elif command == 20006 and initialized and ready and value == settled:
                        result_seen = True
            if not result_seen:
                raise RuntimeError("公會Boss缺少本次准备应答或结算，未继续扫荡")
            current = advance(current, 1)
            out["after"] = current
            consumption(fresh, boss)
            out["fought"] = 1
            remaining -= 1
            log("公會Boss本次挑战及日常进度已确认")
        while remaining:
            idle()
            fresh = info()
            same_target(state, fresh, boss)
            if daily() != current:
                raise RuntimeError("公會Boss扫荡前日常状态已变化，未操作")
            # Native 21317 buys inline when count=0, even without a 21312 request.
            if fresh["count"] == 0:
                if can_buy(fresh):
                    current = paid_sweep(fresh, boss, current)
                    out["after"] = current
                    remaining -= 1
                    continue
                return outcome(True, f"公會Boss免费次数已用完；确认挑战{out['fought']}次、"
                               f"扫荡{out['swept']}次；日常仍缺{3 - progress_value(current)}次，"
                               "未自动购买", not (out["fought"] or out["swept"]))
            out["attempted"] += 1
            from spending import spending
            with spending(client, "guildboss", 0, 0) as debit:
                debit.sent()
                reply = query(21317, {"boss_id": boss})
                debit.confirm(0)
            if reply["code"] != 1 or reply["do_count"] != 1:
                raise RuntimeError("公會Boss扫荡被拒绝或次数未知，未重发")
            current = advance(current, 1)
            out["after"] = current
            consumption(fresh, boss)
            out["swept"] += 1
            remaining -= 1
            log(f"公會Boss扫荡已确认{out['swept']}次")
        return outcome(True, f"公會Boss确认挑战{out['fought']}次、扫荡{out['swept']}次；"
                       f"购买{out['bought']}次，钻石支出{out['gold']}")
    except Exception as error:
        detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
        return outcome(False, detail)
