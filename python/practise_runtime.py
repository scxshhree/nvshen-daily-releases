"""Single event-tower battle using its saved formation and dedicated result."""

import json
from pathlib import Path

import daily_runtime
import formation_data
import paths
from task_registry import TaskResult


FORMATION_TYPE = 39  # PartnerConst.Fun_Form.PractiseTower.


def config_path():
    return Path(paths.RES_DIR) / "practise_tower_cfg.json"


def _object(value):
    if (not isinstance(value, dict) or value.get("_dec_err")
            or value.get("_trailing")):
        raise ValueError("回包缺失或不完整")
    return value


def _integer(value, low=0, high=0xffffffff):
    if type(value) is not int or not low <= value <= high:
        raise ValueError("数值缺失或无效")
    return value


def load_rules():
    with config_path().open(encoding="utf-8") as stream:
        data = json.load(stream)
    floors = data.get("floors")
    if (data.get("schema") != 1 or not isinstance(floors, list) or not floors
            or any(type(floor) is not int for floor in floors)
            or floors != list(range(1, len(floors) + 1))
            or data.get("buyCost") != {"asset": "gold", "amount": 100}):
        raise ValueError("試煉之塔规则无效")
    return data


def state_snapshot(reply, max_floor):
    reply = _object(reply)
    for key in ("time", "last_buy_time", "last_unixtime"):
        _integer(reply.get(key))
    _integer(reply.get("id"), 0, max_floor)
    _integer(reply.get("flag"), 0, 255)
    _integer(reply.get("radio"), 0, 100)
    _integer(reply.get("is_recombat"), 0, 1)
    return dict(reply)


def formation_payload(reply):
    reply = _object(reply)
    if _integer(reply.get("type"), 0, 255) != FORMATION_TYPE:
        raise ValueError("保存阵容类型不匹配，未借用其它玩法阵容")
    form = _integer(reply.get("formation_type"), 1, 255)
    config = formation_data.by_type(form)
    if not config:
        raise ValueError("保存阵法不存在，未替换阵法")
    hallows = _integer(reply.get("hallows_id"))
    valid_positions = {row["order"] for row in config["pos_list"]}
    rows = reply.get("pos_info")
    if not isinstance(rows, list) or not rows or len(rows) > len(valid_positions):
        raise ValueError("保存阵容缺失或人数无效")
    positions, partners, plan = set(), set(), []
    for row in rows:
        row = _object(row)
        pos, partner = _integer(row.get("pos"), 1), _integer(row.get("id"), 1)
        if pos not in valid_positions or pos in positions or partner in partners:
            raise ValueError("保存阵容的位置或伙伴重复，未更换阵容")
        positions.add(pos)
        partners.add(partner)
        plan.append({"pos": pos, "id": partner})
    return {"formation_type": form, "pos_info": plan, "hallows_id": hallows}


def run_practise(r, params=None, log=None, stop=None):
    log = log or (lambda _: None)
    stop = stop or (lambda: False)
    summary = {"attempted": 0, "settled": 0, "bought": 0, "won": None}
    acts = []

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
            raise RuntimeError("已取消；结果未复查，不再发包")
        return _object(reply)

    try:
        ps = {} if params is None else params
        if not isinstance(ps, dict):
            raise ValueError("試煉之塔参数无效")
        for key in ("fight", "buy_count", "dry_run"):
            if key in ps and type(ps[key]) is not bool:
                raise ValueError("挑战、购买和预览开关必须为布尔值")
        timeout = _integer(ps.get("wait_seconds", 180), 1, 600)
        rules = load_rules()
        max_floor = len(rules["floors"])
        info = state_snapshot(query(29100), max_floor)
        summary["floorBefore"] = info["id"]
        now = _integer(r.cli.now(), 1)
        if info["last_unixtime"] <= now:
            return outcome(True, "活动已结束，未挑战或购买")
        if info["id"] == max_floor:
            return outcome(True, f"已通关全部 {max_floor} 层，未重复挑战")
        if not ps.get("fight", False) or ps.get("dry_run", False):
            return outcome(True, "挑战未启用或仅预览，未购买或挑战", skipped=True)
        if (info["time"] == 0 and info["is_recombat"] == 0
                and (not ps.get("buy_count", False) or info["last_buy_time"] == 0)):
            return outcome(True, "免费次数已用尽，未购买、重挑或挑战")
        combat = query(20030)
        if _integer(combat.get("is_in_combat"), 0, 1) != 0:
            raise ValueError("当前已有战斗，未购买或挑战")
        plan = formation_payload(query(11211, {"type": FORMATION_TYPE}))
        before = state_snapshot(query(29100), max_floor)
        if (before["id"], before["time"], before["last_buy_time"], before["last_unixtime"]) != (
                info["id"], info["time"], info["last_buy_time"], info["last_unixtime"]):
            raise ValueError("活动或次数状态已变化，未购买或挑战")
        if before["last_unixtime"] <= _integer(r.cli.now(), 1):
            raise ValueError("活动已结束，未购买或挑战")
        if before["time"] == 0 and before["is_recombat"] == 0:
            log(f"  显式允许购买一次挑战次数，配置费用 {rules['buyCost']['amount']} 鑽石")
            from spending import spending
            guarded = getattr(r.cli, "_requires_budget", False)
            before_money = r.assets(refresh=True) if guarded else {"gold": 0}
            cost = rules["buyCost"]["amount"]
            with spending(r.cli, "other", cost, before_money["gold"]) as debit:
                debit.sent()
                accepted = query(29104)
                if _integer(accepted.get("flag"), 0, 255) != 1:
                    raise ValueError("购买次数未获确认，未重试")
                fresh = state_snapshot(query(29100), max_floor)
                if (fresh["time"] != before["time"] + 1
                        or fresh["last_buy_time"] != before["last_buy_time"] - 1
                        or fresh["id"] != before["id"]
                        or fresh["last_unixtime"] != before["last_unixtime"]):
                    raise ValueError("购买后的次数未独立确认，未继续挑战")
                if guarded:
                    after_money = r.assets(refresh=True)
                    if (before_money["gold"] - after_money["gold"] != cost
                            or before_money["red_gold"] != after_money["red_gold"]):
                        raise ValueError("购买挑战次数的实际钻石扣款未确认")
                debit.confirm(cost)
            summary["bought"] = 1
            before = fresh
        client = r.cli
        after = len(client.frames)
        target = before["id"] + 1
        summary.update(attempted=1, target=target)
        accepted = query(29101, dict(plan, id=target))
        if r.cli is not client:
            raise ValueError("连接已更换，战斗结果未确认")
        if _integer(accepted.get("flag"), 0, 255) != 1:
            raise ValueError("挑战被拒绝，未重试、重挑或退出")
        result = daily_runtime.wait_battle(
            client, after, timeout=timeout, combat_type=43, stop=stop,
            log=log, idle_timeout=20,
            settlement_filter=lambda cmd, data: cmd != 29102 or data["number"] == target)
        if stop():
            raise RuntimeError("已取消，未继续复查或挑战")
        result = _object(result)
        command = result.get("_settlement_cmd")
        if command == 29102:
            if not daily_runtime.practise_result_valid(result) or result["number"] != target:
                raise ValueError("目标楼层结算未确认")
            won = result["flag"] == 1
        elif (command == 20006 and result.get("combat_type") == 43
              and type(result.get("result")) is int and result["result"] in (0, 1, 2)):
            won = result["result"] == 1
        else:
            raise ValueError("試煉之塔结算未确认，未重试")
        summary.update(settled=1, won=won)
        acts.append({"cmd": command, "settlement": result})
        final = state_snapshot(query(29100), max_floor)
        if (final["last_unixtime"] != before["last_unixtime"]
                or final["time"] != before["time"] - int(before["is_recombat"] == 0)
                or final["id"] != (target if won else before["id"])):
            raise ValueError("已结算一场，但新次数或楼层未独立确认，未继续挑战")
        summary["floorAfter"] = final["id"]
        return outcome(True, "已结算并复查一场；" + (
            f"确认通关第 {target} 层" if won else "未通关，未重挑或继续挑战"))
    except Exception as error:
        detail = (str(error) if isinstance(error, (ValueError, RuntimeError))
                  else type(error).__name__ + "：结果未确认，未重试")
        log("  試煉之塔停止：" + detail)
        return outcome(False, detail)
