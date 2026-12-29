"""Honor-temple challenges with explicit seat protection and real settlement."""

import daily_runtime
from task_registry import TaskResult


# PrimusData.data_upgrade, shared by the primary and hotfix client tables.
RANK_LIMITS = {1: 10, 2: 20, 3: 20, 4: 50, 5: 50, 6: 50}
SEAT_NAMES = {1: "聲振寰宇", 2: "名滿天下", 3: "名滿天下",
              4: "家喻戶曉", 5: "家喻戶曉", 6: "家喻戶曉"}


def _object(value):
    if (not isinstance(value, dict) or value.get("_dec_err")
            or value.get("_trailing")):
        raise ValueError("回包缺失或不完整")
    return value


def _integer(value, low=0, high=0xffffffff):
    if type(value) is not int or not low <= value <= high:
        raise ValueError("数值缺失或无效")
    return value


def identity(role):
    role = _object(role)
    rid = _integer(role.get("rid"), 1)
    server = role.get("srv_id")
    if not isinstance(server, str) or not server.strip():
        raise ValueError("角色区服缺失，不能判断神位归属")
    return rid, server


def seats_snapshot(reply):
    rows = _object(reply).get("list")
    if not isinstance(rows, list) or len(rows) != 6:
        raise ValueError("六个神位状态未完整返回")
    seats = {}
    owners = set()
    for row in rows:
        row = _object(row)
        pos = _integer(row.get("pos"), 1, 6)
        rid = _integer(row.get("rid"))
        _integer(row.get("num"))
        _integer(row.get("status"), 0, 255)
        if (pos in seats or not isinstance(row.get("srv_id"), str)
                or (rid and not row["srv_id"].strip())):
            raise ValueError("神位编号或归属无效")
        owner = rid, row["srv_id"]
        if rid and owner in owners:
            raise ValueError("同一角色出现在多个神位，未挑战")
        if rid:
            owners.add(owner)
        seats[pos] = dict(row)
    return seats


def _owned(seats, owner):
    return next((pos for pos, row in seats.items()
                 if (row["rid"], row["srv_id"]) == owner), None)


def run_primus(r, role, params=None, log=None, stop=None):
    log = log or (lambda _: None)
    stop = stop or (lambda: False)
    acts = []
    summary = {"attempted": 0, "settled": 0, "won": None, "dry": True}

    def outcome(ok, detail, *, skipped=False):
        return TaskResult(ok, summary["settled"], detail, [dict(summary)] + acts,
                          idle=ok and not summary["settled"] and not skipped,
                          skipped=skipped)

    def query(command, values=None):
        if stop():
            raise RuntimeError("已取消，未继续发包")
        reply = r.send(command, values or {}, secs=6)
        acts.append({"cmd": command, "reply": reply})
        if stop():
            raise RuntimeError("已取消；结果未确认，不再发包")
        return _object(reply)

    try:
        ps = {} if params is None else params
        if not isinstance(ps, dict):
            raise ValueError("名人堂参数无效")
        for key in ("fight", "dry_run", "allow_replace"):
            if key in ps and type(ps[key]) is not bool:
                raise ValueError("挑战、预览和替换开关必须为布尔值")
        target_pos = ps.get("target_pos", 0)
        _integer(target_pos, 0, 6)
        timeout = _integer(ps.get("wait_seconds", 90), 1, 600)
        owner = identity(role)
        fight, dry = ps.get("fight", False), ps.get("dry_run", False)
        summary["dry"] = dry
        state = query(20700)
        # The client does not use num as remaining attempts. Do not invent it.
        _integer(state.get("num"), 0, 255)
        _integer(state.get("time"))
        seats = seats_snapshot(query(20701))
        held = _owned(seats, owner)
        summary["ownedBefore"] = held
        if held and (target_pos == held or not target_pos or not ps.get("allow_replace", False)):
            return outcome(True, f"已持有【{SEAT_NAMES[held]}】神位，保留现有神位及称号")
        arena = query(20200)
        rank = _integer(arena.get("rank"))
        summary["rank"] = rank
        eligible = [pos for pos in RANK_LIMITS
                    if 0 < rank <= RANK_LIMITS[pos] and pos != held]
        if target_pos:
            eligible = [target_pos] if target_pos in eligible else []
        if not eligible:
            return outcome(True, "競技場排名未达到目标神位要求，未挑战")
        target_pos = eligible[0]
        summary["target"] = target_pos
        log(f"  名人堂：競技場第 {rank} 名，目标【{SEAT_NAMES[target_pos]}】")
        if not fight or dry:
            return outcome(True, "挑战未启用或仅预览，未改变神位及称号", skipped=True)
        combat = query(20030)
        if _integer(combat.get("is_in_combat"), 0, 1) != 0:
            raise ValueError("当前已有战斗，未挑战")
        fresh = seats_snapshot(query(20701))
        if _owned(fresh, owner) != held or fresh[target_pos] != seats[target_pos]:
            raise ValueError("神位状态已变化，未挑战；请重新确认目标")
        client = r.cli
        after = len(client.frames)
        summary["attempted"] = 1
        accepted = query(20702, {"pos": target_pos, "num": 1})
        if r.cli is not client:
            raise ValueError("连接已更换，挑战结果未确认")
        if _integer(accepted.get("code"), 0, 255) != 1:
            raise ValueError("挑战被拒绝，未重试")
        settled = daily_runtime.wait_battle(
            client, after, timeout=timeout, log=log, combat_type=17,
            stop=stop, idle_timeout=20,
            settlement_filter=lambda cmd, data: cmd != 20705 or data["pos"] == target_pos)
        if stop():
            raise RuntimeError("已取消，未继续复查或挑战")
        settled = _object(settled)
        command = settled.get("_settlement_cmd")
        if command == 20705:
            if not daily_runtime.primus_result_valid(settled) or settled["pos"] != target_pos:
                raise ValueError("目标神位结算未确认，未重试")
        elif (command != 20006 or settled.get("combat_type") != 17
              or type(settled.get("result")) is not int or settled["result"] not in (0, 1, 2)):
            raise ValueError("名人堂结算未确认，未重试")
        summary["settled"] = 1
        acts.append({"cmd": command, "settlement": settled})
        if command == 20006 and settled["result"] != 1:
            summary["won"] = False
            return outcome(True, "已结算一场，未获胜；未继续挑战或替换神位")
        after_seats = seats_snapshot(query(20701))
        if _owned(after_seats, owner) != target_pos:
            raise ValueError("已收到结算，但目标神位归属未独立确认；未重试")
        summary["won"] = True
        summary["ownedAfter"] = target_pos
        return outcome(True, f"已结算一场，并独立确认持有【{SEAT_NAMES[target_pos]}】神位")
    except Exception as error:
        detail = (str(error) if isinstance(error, (ValueError, RuntimeError))
                  else type(error).__name__ + "：结果未确认，未重试")
        log("  名人堂停止：" + detail)
        return outcome(False, detail)
