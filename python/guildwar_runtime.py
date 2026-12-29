"""Guild-war rewards and battles confirmed by fresh authoritative state."""

import daily_runtime
from task_registry import TaskResult


CHALLENGE_LIMIT = 2  # GuildWarData.data_const.challange_time_limit.
STATUS_NAMES = {1: "未開啟", 2: "匹配中", 3: "匹配結果展示中", 4: "開戰中", 5: "結算中"}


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
        raise ValueError("角色区服未确认")
    return rid, server


def box_snapshot(data):
    data = _object(data)
    _integer(data.get("result"), 0, 1)
    _integer(data.get("status"), 0, 1)
    _integer(data.get("end_time"))
    if not isinstance(data.get("guild_war_box"), list):
        raise ValueError("公會戰宝箱列表缺失")
    rows = {}
    owners = set()
    for row in data["guild_war_box"]:
        row = _object(row)
        order = _integer(row.get("order"), 1, 65535)
        rid = _integer(row.get("rid"))
        sid = row.get("sid")
        if (order in rows or not isinstance(sid, str)
                or (rid and not sid.strip())):
            raise ValueError("宝箱序号重复或领取者区服缺失")
        _integer(row.get("item_id"))
        _integer(row.get("item_num"))
        if rid and (rid, sid) in owners:
            raise ValueError("同一角色重复占用宝箱，状态未确认")
        if rid:
            owners.add((rid, sid))
        rows[order] = dict(row)
    return dict(data, guild_war_box=[rows[key] for key in sorted(rows)])


def claimable_order(data, owner, now):
    snapshot = box_snapshot(data)
    _integer(now, 1)
    if (snapshot["status"] != 1 or snapshot["end_time"] <= now
            or any((row["rid"], row["sid"]) == owner for row in snapshot["guild_war_box"])):
        return None
    return next((row["order"] for row in snapshot["guild_war_box"] if row["rid"] == 0), None)


def box_claim_confirmed(before, after, order, owner):
    after = box_snapshot(after)
    row = next((row for row in after["guild_war_box"] if row["order"] == order), None)
    return (after["end_time"] == before["end_time"] and after["result"] == before["result"]
            and row is not None and (row["rid"], row["sid"]) == owner
            and row["item_id"] > 0 and row["item_num"] > 0)


def claim_box(query, owner, now, enabled=True, dry=False):
    boxes = box_snapshot(query(24220))
    order = claimable_order(boxes, owner, now())
    if not enabled or dry or order is None:
        return 0
    reply = query(24221, {"order": order})
    if _integer(reply.get("result"), 0, 255) != 1:
        raise ValueError("宝箱领取未获确认，未重发或改领其它箱")
    if not box_claim_confirmed(boxes, query(24220), order, owner):
        raise ValueError("宝箱受理后归属或奖励未独立确认，未重发")
    return 1


def run_guildwar_box(r, role, enabled=True, dry=False, stop=None):
    """Reward-only entry shared by the mixed guild-reward task."""
    acts = []
    stop = stop or (lambda: False)

    def query(command, values=None):
        if stop():
            raise RuntimeError("已取消，未继续领取宝箱")
        reply = r.send(command, values or {}, secs=6)
        acts.append({"cmd": command, "reply": reply})
        if stop():
            raise RuntimeError("已取消；宝箱结果未复查")
        return _object(reply)

    try:
        count = claim_box(query, identity(role), r.cli.now, enabled, dry)
        return TaskResult(True, count, f"公會戰宝箱确认 {count} 个", acts,
                          idle=count == 0 and not dry, skipped=dry)
    except Exception as error:
        detail = (str(error) if isinstance(error, (ValueError, RuntimeError))
                  else type(error).__name__ + "：宝箱结果未确认")
        return TaskResult(False, 0, detail, acts)


def phase_snapshot(data):
    data = _object(data)
    _integer(data.get("status"), 1, 5)
    _integer(data.get("flag"), 0, 1)
    for key in ("start_time", "end_time"):
        _integer(data.get(key))
    if data["end_time"] < data["start_time"]:
        raise ValueError("公會戰时间段无效")
    return dict(data)


def _seats(rows):
    if not isinstance(rows, list):
        raise ValueError("敌方据点列表缺失")
    result = {}
    for row in rows:
        row = _object(row)
        pos = _integer(row.get("pos"), 1, 255)
        _integer(row.get("rid"))
        if not isinstance(row.get("srv_id"), str) or (row["rid"] and not row["srv_id"]):
            raise ValueError("敌方角色身份无效")
        _integer(row.get("power"))
        _integer(row.get("status"), 0, 2)
        _integer(row.get("hp_max"), 1, 65535)
        _integer(row.get("hp"), 0, row["hp_max"])
        if pos in result:
            raise ValueError("敌方据点重复")
        result[pos] = dict(row)
    return result


def details_snapshot(data):
    data = _object(data)
    _integer(data.get("count"))
    _integer(data.get("result"), 0, 3)
    _integer(data.get("g_id"), 1)
    if not isinstance(data.get("g_sid"), str) or not data["g_sid"]:
        raise ValueError("敌方公会区服缺失")
    _seats(data.get("defense"))
    return dict(data)


def _same_match(left, right):
    return all(left[key] == right[key] for key in ("g_id", "g_sid"))


def _same_window(left, right):
    return all(left[key] == right[key] for key in ("start_time", "end_time"))


def run_guildwar(r, role, params=None, log=None, stop=None):
    log = log or (lambda _: None)
    stop = stop or (lambda: False)
    summary = {"claimed": 0, "fights": 0, "wins": 0, "attempted": 0}
    acts = []

    def outcome(ok, detail, *, skipped=False):
        count = summary["claimed"] + summary["fights"]
        return TaskResult(ok, count, detail, [dict(summary)] + acts,
                          idle=ok and count == 0 and not skipped, skipped=skipped)

    def query(cmd, values=None):
        if stop():
            raise RuntimeError("已取消，未继续发包")
        data = r.send(cmd, values or {}, secs=6)
        acts.append({"cmd": cmd, "reply": data})
        if stop():
            raise RuntimeError("已取消；已发操作未复查，不再继续")
        return _object(data)

    def active(phase):
        now = _integer(r.cli.now(), 1)
        return (phase["status"] == 4 and phase["flag"] == 1
                and phase["start_time"] <= now < phase["end_time"])

    try:
        ps = {} if params is None else params
        if not isinstance(ps, dict):
            raise ValueError("公會戰参数无效")
        for key in ("fight", "claim_box", "dry_run"):
            if key in ps and type(ps[key]) is not bool:
                raise ValueError("出战、领奖和预览开关必须为布尔值")
        difficulty = _integer(ps.get("difficulty", 1), 1, 3)
        budget = _integer(ps.get("max_fight", 1), 0, 5)
        timeout = _integer(ps.get("wait_seconds", 180), 1, 600)
        owner = identity(role)
        phase = phase_snapshot(query(24204))
        summary["phase"] = phase["status"]
        summary["matched"] = phase["flag"] == 1
        details = None
        if phase["flag"] == 1 and phase["status"] in (3, 4, 5):
            details = details_snapshot(query(24200))
            own = query(24208)
            _integer(own.get("hp"), 0, 65535)
            if not isinstance(own.get("defense"), list):
                raise ValueError("本方据点状态缺失")
            if not isinstance(query(24213).get("ranks"), list):
                raise ValueError("公會戰排名列表缺失")
        dry = ps.get("dry_run", False)
        summary["claimed"] = claim_box(query, owner, r.cli.now, ps.get("claim_box", True), dry)
        if summary["claimed"]:
            log("  公會戰：已独立确认领取本期唯一宝箱")
        if not ps.get("fight", False) or dry or budget == 0 or not active(phase):
            return outcome(True, f"状态：{STATUS_NAMES[phase['status']]}；"
                           f"确认宝箱 {summary['claimed']} 个；未发起挑战",
                           skipped=dry)
        while summary["fights"] < min(budget, CHALLENGE_LIMIT):
            if details["count"] >= CHALLENGE_LIMIT:
                break
            idle = query(20030)
            if _integer(idle.get("is_in_combat"), 0, 1) != 0:
                raise ValueError("当前已有战斗，未发起公會戰挑战")
            fresh = details_snapshot(query(24200))
            if not _same_match(details, fresh) or fresh["count"] != details["count"]:
                raise ValueError("对阵或挑战次数已变化，未挑战")
            seats = _seats(fresh["defense"])
            candidates = [row for row in seats.values()
                          if row["hp"] >= difficulty and row["status"] == 0]
            if not candidates:
                break
            target = min(candidates, key=lambda row: (row["power"], row["pos"]))
            position = query(24201, {"pos": target["pos"]})
            if (any(position.get(key) != target[key]
                    or type(position.get(key)) is not type(target[key])
                    for key in ("pos", "rid", "srv_id", "hp", "hp_max"))
                    or position["hp"] < difficulty):
                raise ValueError("目标据点已变化，未挑战或转打废墟")
            latest_phase = phase_snapshot(query(24204))
            if not _same_window(phase, latest_phase) or not active(latest_phase):
                raise ValueError("公會戰阶段已变化，未挑战")
            client = r.cli
            after = len(client.frames)
            summary["attempted"] += 1
            accepted = query(24202, {"pos": target["pos"], "hp": difficulty, "flag": 0})
            if (r.cli is not client or _integer(accepted.get("code"), 0, 255) != 1
                    or _integer(accepted.get("count")) != fresh["count"] + 1):
                raise ValueError("公會戰挑战未获确认，未重试")
            settled = daily_runtime.wait_battle(
                client, after, timeout=timeout, combat_type=16, stop=stop,
                idle_timeout=20, log=log)
            if stop():
                raise RuntimeError("已取消，未继续复查或挑战")
            settled = _object(settled)
            command = settled.get("_settlement_cmd")
            if command == 24203:
                valid = daily_runtime.guildwar_result_valid(settled)
            else:
                valid = (command == 20006 and settled.get("combat_type") == 16
                         and type(settled.get("result")) is int
                         and settled["result"] in (0, 1, 2))
            if not valid:
                raise ValueError("公會戰结算未确认，未继续挑战")
            summary["fights"] += 1
            won = settled["result"] == 1
            summary["wins"] += int(won)
            acts.append({"cmd": command, "settlement": settled})
            updated = details_snapshot(query(24200))
            if not _same_match(fresh, updated) or updated["count"] != fresh["count"] + 1:
                raise ValueError("已结算一场，但新挑战次数未独立确认")
            if won:
                final_seat = _seats(updated["defense"]).get(target["pos"])
                if (final_seat is None
                        or any(final_seat[key] != target[key] for key in ("rid", "srv_id", "hp_max"))
                        or final_seat["hp"] > target["hp"] - difficulty):
                    raise ValueError("已结算获胜，但据点星数变化未独立确认")
            details = updated
            if not won:
                break
        return outcome(True, f"确认宝箱 {summary['claimed']} 个，"
                       f"战斗结算 {summary['fights']} 场，获胜 {summary['wins']} 场")
    except Exception as error:
        detail = (str(error) if isinstance(error, (ValueError, RuntimeError))
                  else type(error).__name__ + "：结果未确认，未重试")
        log("  公會戰停止：" + detail)
        return outcome(False, detail)
