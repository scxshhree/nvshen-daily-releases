"""Trial-realm rewards and one battle using authoritative period state."""

import daily_runtime
import formation_data
from task_registry import TaskResult


FORMATION_TYPE = 21  # PartnerConst.Fun_Form.LimitExercise; combat type 29.
PERIOD_FIELDS = ("round", "difficulty", "endtime")


def _object(value):
    if (not isinstance(value, dict) or value.get("_dec_err")
            or value.get("_trailing")):
        raise ValueError("回包缺失或不完整")
    return value


def _integer(value, low=0, high=0xffffffff):
    if type(value) is not int or not low <= value <= high:
        raise ValueError("数值缺失或无效")
    return value


def state_snapshot(value):
    value = _object(value)
    for key in ("round", "difficulty", "order", "count", "buy_count"):
        _integer(value.get(key), 0, 255)
    for key in ("round_combat", "round_boss", "endtime"):
        _integer(value.get(key))
    _integer(value.get("order_type"), 0, 3)
    _integer(value.get("hp_per"), 0, 100000)
    _integer(value.get("status"), 0, 2)
    return dict(value)


def _same(left, right, keys):
    return all(left[key] == right[key] for key in keys)


def partner_snapshot(value):
    value = _object(value)
    if not isinstance(value.get("p_list"), list):
        raise ValueError("伙伴使用列表缺失")
    seen = set()
    for row in value["p_list"]:
        row = _object(row)
        partner = _integer(row.get("id"), 1)
        _integer(row.get("count"), 0, 255)
        if partner in seen:
            raise ValueError("伙伴使用列表重复")
        seen.add(partner)
    return value


def saved_team(value):
    value = _object(value)
    if _integer(value.get("type"), 0, 255) != FORMATION_TYPE:
        raise ValueError("試煉之境保存阵容类型不匹配，未借用其它队伍")
    form = _integer(value.get("formation_type"), 1, 255)
    config = formation_data.by_type(form)
    if not config or config["slots"] != 5:
        raise ValueError("試煉之境需要有效五人阵法，未改阵")
    _integer(value.get("hallows_id"))
    rows = value.get("pos_info")
    if not isinstance(rows, list) or not 1 <= len(rows) <= 5:
        raise ValueError("試煉之境保存队伍为空或人数无效")
    positions, partners = set(), set()
    allowed = {row["order"] for row in config["pos_list"]}
    for row in rows:
        row = _object(row)
        pos, partner = _integer(row.get("pos"), 1), _integer(row.get("id"), 1)
        if pos not in allowed or pos in positions or partner in partners:
            raise ValueError("保存队伍位置或伙伴重复，未更换队伍")
        positions.add(pos)
        partners.add(partner)
    return value


def run_limitexercise(r, params=None, log=None, stop=None):
    log = log or (lambda _: None)
    stop = stop or (lambda: False)
    summary = {"claimed": 0, "attempted": 0, "settled": 0, "won": None}
    acts = []

    def outcome(ok, detail, skipped=False):
        count = summary["claimed"] + summary["settled"]
        return TaskResult(ok, count, detail, [dict(summary)] + acts,
                          idle=ok and count == 0 and not skipped, skipped=skipped)

    def query(command, values=None):
        if stop():
            raise RuntimeError("已取消，未继续发包")
        reply = r.send(command, values or {}, secs=6)
        acts.append({"cmd": command, "reply": reply})
        if stop():
            raise RuntimeError("已取消；结果未复查，不再发包")
        return _object(reply)

    def unexpired(info):
        return info["endtime"] > _integer(r.cli.now(), 1)

    try:
        ps = {} if params is None else params
        if not isinstance(ps, dict):
            raise ValueError("試煉之境参数无效")
        for key in ("claim", "fight", "dry_run"):
            if key in ps and type(ps[key]) is not bool:
                raise ValueError("领奖、挑战和预览开关必须为布尔值")
        timeout = _integer(ps.get("wait_seconds", 180), 1, 600)
        info = state_snapshot(query(25410))
        summary.update(orderBefore=info["order"], statusBefore=info["status"],
                       countBefore=info["count"], endTime=info["endtime"])
        if ((unexpired(info) or info["status"] == 1)
                and any(info[key] == 0 for key in ("round", "difficulty", "order", "order_type"))):
            raise ValueError("活动轮次或关卡未确认，未操作")
        dry = ps.get("dry_run", False)
        if ps.get("claim", True) and info["status"] == 1 and not dry:
            accepted = query(25412)
            if _integer(accepted.get("code"), 0, 255) != 1:
                raise ValueError("领奖未获确认，未重发或继续挑战")
            fresh = state_snapshot(query(25410))
            if (not _same(info, fresh, PERIOD_FIELDS + ("order", "round_combat", "round_boss"))
                    or fresh["status"] != 2):
                raise ValueError("领奖后的同轮已领状态未独立确认，未重发")
            summary["claimed"] = 1
            info = fresh
        if not unexpired(info):
            return outcome(True, f"本轮已结束，确认领奖 {summary['claimed']} 次；未挑战或购买")
        if not ps.get("fight", False) or dry:
            return outcome(True, f"确认领奖 {summary['claimed']} 次；挑战未启用或仅预览",
                           skipped=summary["claimed"] == 0)
        if info["status"] != 0 or info["hp_per"] == 0 or info["count"] == 0:
            return outcome(True, "本轮已结算、目标无血量或免费次数为零，未购买或挑战")
        partner_snapshot(query(25414))
        if _integer(query(20030).get("is_in_combat"), 0, 1) != 0:
            raise ValueError("当前已有战斗，未发起試煉之境挑战")
        saved_team(query(11211, {"type": FORMATION_TYPE}))
        before = state_snapshot(query(25410))
        if before != info or not unexpired(before):
            raise ValueError("本轮、关卡或次数已变化，未发起挑战")
        client = r.cli
        after = len(client.frames)
        summary["attempted"] = 1
        accepted = query(25413)
        if r.cli is not client or _integer(accepted.get("code"), 0, 255) != 1:
            raise ValueError("挑战未获确认，未重发、购买或退出")
        settled = daily_runtime.wait_battle(
            client, after, timeout=timeout, combat_type=29, stop=stop,
            idle_timeout=20, log=log)
        if stop():
            raise RuntimeError("已取消，未继续复查或挑战")
        settled = _object(settled)
        if (settled.get("combat_type") != 29 or type(settled.get("result")) is not int
                or settled["result"] not in (0, 1, 2)):
            raise ValueError("試煉之境真实战斗结算未确认，未重试")
        won = settled["result"] == 1
        summary.update(settled=1, won=won)
        acts.append({"cmd": 20006, "settlement": settled})
        final = state_snapshot(query(25410))
        if (not _same(before, final, PERIOD_FIELDS + ("buy_count",))
                or final["count"] != before["count"] - 1
                or final["round_combat"] != before["round_combat"] + 1):
            raise ValueError("已结算一场，但同轮挑战次数未独立确认")
        if won:
            if (final["round_boss"] != before["round_boss"] + 1
                    or final["order"] != before["order"] + 1):
                raise ValueError("已结算获胜，但新击败数和关卡未独立确认")
        elif (final["order"] != before["order"]
              or final["round_boss"] != before["round_boss"]
              or final["hp_per"] > before["hp_per"]):
            raise ValueError("已结算未通关，但目标关卡或剩余血量未独立确认")
        summary["orderAfter"] = final["order"]
        return outcome(True, "已结算并复查一场；" + (
            "确认通过本关" if won else "未通关，保留剩余血量，未追加挑战"))
    except Exception as error:
        detail = (str(error) if isinstance(error, (ValueError, RuntimeError))
                  else type(error).__name__ + "：结果未确认，未重试")
        log("  試煉之境停止：" + detail)
        return outcome(False, detail)
