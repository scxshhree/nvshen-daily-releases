"""Eight-level tutorial flow using tutorial units, not the player's saved team."""

import json
from pathlib import Path

import daily_runtime
import paths
from task_registry import TaskResult


def config_path():
    return Path(paths.RES_DIR) / "training_camp_cfg.json"


def _object(value):
    if (not isinstance(value, dict) or value.get("_dec_err")
            or value.get("_trailing")):
        raise ValueError("回包缺失或不完整")
    return value


def _integer(value, low=0, high=0xffffffff):
    if type(value) is not int or not low <= value <= high:
        raise ValueError("数值缺失或无效")
    return value


def load_config(path=None):
    with Path(path or config_path()).open(encoding="utf-8") as stream:
        data = json.load(stream)
    if data.get("schema") != 1 or not isinstance(data.get("levels"), list):
        raise ValueError("訓練營配置无效")
    levels = {}
    for row in data["levels"]:
        lid = _integer(row.get("id"), 1, 8)
        if lid in levels or not isinstance(row.get("name"), str) or not row["name"]:
            raise ValueError("訓練營关卡重复或名称无效")
        for field in ("partner_id", "required_partner", "ban_pos", "unlock"):
            if not isinstance(row.get(field), list):
                raise ValueError("訓練營规则列表无效")
        for requirement in row["unlock"]:
            _integer(requirement, 1, lid - 1)
        for pos in row["ban_pos"]:
            _integer(pos, 1, 5)
        allowed = {_integer(unit, 1) for unit in row["partner_id"]}
        required = {}
        for pair in row["required_partner"]:
            if not isinstance(pair, list) or len(pair) != 2:
                raise ValueError("必选伙伴规则无效")
            unit, pos = _integer(pair[0], 1), _integer(pair[1], 1, 5)
            if pos in required or pos in row["ban_pos"]:
                raise ValueError("必选伙伴位置冲突")
            required[pos] = unit
            allowed.add(unit)
        plan = _object(row.get("plan"))
        formation = _integer(plan.get("formation_type"), 1, 6)
        flag = _integer(row.get("flag"), 0, 1)
        fixed_formation = _integer(row.get("formation"), 0, 6)
        if flag == 0 and formation != fixed_formation:
            raise ValueError("固定教程阵法不能更改")
        positions = {}
        units = set()
        if not isinstance(plan.get("pos_info"), list) or not plan["pos_info"]:
            raise ValueError("教程阵容不能为空")
        for slot in plan["pos_info"]:
            slot = _object(slot)
            pos, unit = _integer(slot.get("pos"), 1, 5), _integer(slot.get("id"), 1)
            if (pos in positions or pos in row["ban_pos"]
                    or unit not in allowed or unit in units):
                raise ValueError("教程伙伴或站位不合法")
            positions[pos] = unit
            units.add(unit)
        if any(positions.get(pos) != unit for pos, unit in required.items()):
            raise ValueError("教程必选伙伴不能替换或移动")
        levels[lid] = row
    if set(levels) != set(range(1, 9)):
        raise ValueError("訓練營八关配置不完整")
    return levels


def completed_ids(reply, levels):
    reply = _object(reply)
    _integer(reply.get("flag"), 0, 1)
    if not isinstance(reply.get("ids"), list):
        raise ValueError("已完成关卡列表无效")
    completed = set()
    for row in reply["ids"]:
        lid = _integer(_object(row).get("id"), 1, 8)
        if lid not in levels or lid in completed:
            raise ValueError("已完成关卡编号未知或重复")
        completed.add(lid)
    return completed


def run_training(r, params=None, log=None, stop=None):
    log = log or (lambda _: None)
    stop = stop or (lambda: False)
    acts = []
    summary = {"completed": [], "attempted": 0, "dry": True}

    def outcome(ok, detail, *, skipped=False):
        count = len(summary["completed"])
        return TaskResult(ok, count, detail, [dict(summary)] + acts,
                          idle=(ok and count == 0 and not skipped), skipped=skipped)

    def query(command, values=None):
        if stop():
            raise RuntimeError("已取消，未继续发包")
        reply = r.send(command, values or {}, secs=6)
        acts.append({"cmd": command, "reply": reply})
        if stop():
            raise RuntimeError("已取消；已发操作如未复查，不能计为完成")
        return _object(reply)

    try:
        ps = {} if params is None else params
        if not isinstance(ps, dict):
            raise ValueError("訓練營参数无效")
        for key in ("fight", "dry_run"):
            if key in ps and type(ps[key]) is not bool:
                raise ValueError("挑战和预览开关必须为布尔值")
        fight, dry = ps.get("fight", False), ps.get("dry_run", True)
        budget = _integer(ps.get("max_fight", 3), 0, 8)
        timeout = _integer(ps.get("wait_seconds", 90), 1, 600)
        summary["dry"] = dry
        levels = load_config()
        completed = completed_ids(query(27600), levels)
        summary["before"] = sorted(completed)
        summary["remaining"] = sorted(set(levels) - completed)
        log(f"  訓練營：已通关 {len(completed)}/8，剩余 {len(summary['remaining'])} 关")
        if not summary["remaining"]:
            return outcome(True, "八关教程已全部完成，不重复挑战")
        if not fight or not budget:
            return outcome(True, f"已通关 {len(completed)}/8；挑战未启用或次数为零",
                           skipped=True)
        if dry:
            return outcome(True, f"预览：尚余 {len(summary['remaining'])} 关，未进入或挑战",
                           skipped=True)

        while len(summary["completed"]) < budget and set(levels) - completed:
            available = [row for lid, row in sorted(levels.items())
                         if lid not in completed and set(row["unlock"]).issubset(completed)]
            if not available:
                raise ValueError("剩余教程尚未解锁，未挑战")
            level = available[0]
            state = query(20030)
            if _integer(state.get("is_in_combat"), 0, 1) != 0:
                raise ValueError("当前已有战斗，未进入訓練營")
            entry = query(27602, {"id": level["id"]})
            if _integer(entry.get("flag"), 0, 1) != 1:
                raise ValueError("进入教程被拒绝，未挑战")
            _integer(entry.get("is_first"), 0, 1)
            _integer(entry.get("is_formation"), 0, 1)
            if level["flag"] == 1:
                if stop():
                    raise RuntimeError("已取消，未更换教程阵法")
                if hasattr(r, "_pace"):
                    r._pace()
                if stop():
                    raise RuntimeError("已取消，未更换教程阵法")
                r.cli.send(27603, {"id": level["id"]})
                acts.append({"cmd": 27603, "notified": True})
            client = r.cli
            after = len(client.frames)
            summary["attempted"] += 1
            plan = dict(level["plan"], id=level["id"])
            accepted = query(27601, plan)
            if r.cli is not client:
                raise ValueError("连接已更换，教程挑战结果未确认")
            if _integer(accepted.get("flag"), 0, 1) != 1:
                raise ValueError("教程挑战被拒绝，未重试")
            settlement = daily_runtime.wait_battle(
                client, after, timeout=timeout, log=log, combat_type=36,
                stop=stop, idle_timeout=20)
            if stop():
                raise RuntimeError("已取消，未继续复查或挑战")
            if (not isinstance(settlement, dict) or settlement.get("_dec_err")
                    or settlement.get("_trailing")
                    or type(settlement.get("result")) is not int
                    or settlement.get("combat_type") != 36):
                raise ValueError("教程战斗结算未确认，未重试或退出")
            if settlement["result"] != 1:
                raise ValueError("教程战斗已结算但未获胜，未重试下一关")
            fresh = completed_ids(query(27600), levels)
            if level["id"] not in fresh or not completed.issubset(fresh):
                raise ValueError("战斗获胜但新通关记录未确认，未继续挑战")
            completed = fresh
            summary["completed"].append(level["id"])
            summary["remaining"] = sorted(set(levels) - completed)
            log(f"  已独立确认通关【{level['name']}】，总进度 {len(completed)}/8")
        return outcome(True, f"确认新增通关 {len(summary['completed'])} 关；"
                       f"总进度 {len(completed)}/8")
    except Exception as error:
        detail = (str(error) if isinstance(error, (ValueError, RuntimeError))
                  else type(error).__name__ + "：结果未确认，未重试")
        log("  訓練營停止：" + detail)
        return outcome(False, detail)
