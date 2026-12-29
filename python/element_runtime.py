"""Bounded 陣營秘境 actions, using native camp rules and independently checked state."""

from copy import deepcopy
import json
from pathlib import Path
import time

from paths import res_path
from query_runtime import QueryReader, validate_fields
from task_registry import TaskResult


def load_rules():
    value = json.loads(Path(res_path("element_cfg.json")).read_text(encoding="utf-8"))
    if (value.get("schema") != 1 or len(value.get("temples", {})) != 5
            or len(value.get("groups", {})) != 20):
        raise ValueError("陣營秘境原生配置缺失")
    return value


def uint(value, maximum=0xffffffff):
    if type(value) is not int or not 0 <= value <= maximum:
        raise ValueError("陣營秘境数值无效")
    return value


def validate(client, command, value):
    if not isinstance(value, dict) or any(
            not isinstance(key, str) or key.startswith("_") for key in value):
        raise ValueError(f"陣營秘境 {command} 回包缺失或损坏，未重发")
    try:
        validate_fields(client.codec.recv[str(command)], value)
    except ValueError as error:
        raise ValueError(f"陣營秘境 {command} 字段无效，未使用部分回包") from error
    return value


def snapshot(reader, rules=None):
    rules = rules or load_rules()
    value = validate(reader.cli, 25000, reader.send(25000, {}, secs=6))
    if not 1 <= value["day"] <= 7:
        raise ValueError("陣營秘境开放日期无效")
    seen = set()
    for row in value["list"]:
        identity = row["type"]
        base = rules["temples"].get(str(identity))
        if base is None or identity in seen:
            raise ValueError("陣營秘境列表重复或类型未知")
        seen.add(identity)
        stages = rules["groups"].get(str(row["group"]))
        if row["group"] == 0 and row["endtime"] == 0 and row["boss_id"] == 0:
            continue
        if (row["group"] not in base["group"] or not stages
                or row["boss_id"] > max(map(int, stages))):
            raise ValueError("陣營秘境分组或已通关层数不在原生表中")
    if seen != set(range(1, 6)):
        raise ValueError("陣營秘境完整列表未返回全部五种秘境")
    return deepcopy(value)


def select_team(heroes, limits, size=6):
    """Choose unique species, satisfying minimum camps and filling every slot."""
    if type(size) is not int or not 1 <= size <= 6 or not isinstance(limits, list):
        raise ValueError("陣營秘境组队条件无效")
    requirements = {}
    for row in limits:
        if (not isinstance(row, (list, tuple)) or len(row) != 2
                or not 1 <= uint(row[0], 5) <= 5 or not 1 <= uint(row[1], size) <= size
                or row[0] in requirements):
            raise ValueError("陣營秘境阵营限制重复或无效")
        requirements[row[0]] = row[1]
    if sum(requirements.values()) > size:
        raise ValueError("陣營秘境阵营最低人数超过容量")
    ordered = sorted(heroes, key=lambda row: (-row["power"], -row["star"], -row["lev"]))
    selected, bids = [], set()
    for camp, need in requirements.items():
        count = 0
        for hero in ordered:
            if hero["camp"] == camp and hero["power"] > 0 and hero["bid"] not in bids:
                selected.append(hero)
                bids.add(hero["bid"])
                count += 1
                if count == need:
                    break
        if count != need:
            raise ValueError("陣營秘境指定阵营的不同种类伙伴不足，未发挑战")
    for hero in ordered:
        if len(selected) == size:
            break
        if hero["power"] > 0 and hero["bid"] not in bids:
            selected.append(hero)
            bids.add(hero["bid"])
    if len(selected) != size:
        raise ValueError("陣營秘境无法补满六人队，未发挑战")
    return selected


def wait_battle(client, cursor, check, trace, *, timeout=20, skip=True):
    if type(cursor) is not int or not 0 <= cursor <= len(client.frames):
        raise ValueError("陣營秘境战斗窗口无效")
    if type(timeout) not in (int, float) or not 0 <= timeout <= 20:
        raise ValueError("陣營秘境战斗等待不得超过20秒")
    index, initialized, skipped, pending = cursor, False, False, set()
    deadline = time.monotonic() + timeout
    while True:
        check()
        batch = client.frames[index:]
        index += len(batch)
        for command, raw in batch:
            check()
            if command not in (20013, 20027, 20020, 20002, 20004, 20006, 20001, 20028, 20062):
                continue
            data = raw if isinstance(raw, dict) else client.codec.decode(command, raw)
            validate(client, command, data)
            if command in (20001, 20028, 20062):
                if command in pending:
                    trace.append({"command": command, "reply": deepcopy(data)})
                    if type(data.get("code")) is not int or data["code"] != 1:
                        raise RuntimeError("陣營秘境准备或跳过被拒绝，未重发")
                    pending.remove(command)
                continue
            if data.get("combat_type") != 25:
                continue
            trace.append({"command": command, "reply": deepcopy(data)})
            reply = None
            if command in (20013, 20027, 20020):
                if initialized and skip:
                    raise RuntimeError("陣營秘境本次初始化重复，未重发准备")
                initialized = True
                reply = 20028 if command == 20013 else 20001
            elif command == 20002:
                if not initialized:
                    raise RuntimeError("陣營秘境缺少本次初始化，未跳过")
                if skip and not skipped:
                    skipped, reply = True, 20062
                elif not skip:
                    reply = 20019
            elif command == 20004 and not skip:
                reply = 20005
            elif command == 20006:
                if (not initialized or pending or type(data.get("result")) is not int
                        or data["result"] not in (0, 1, 2)):
                    raise ValueError("陣營秘境结算或准备应答未确认，未记完成")
                return data
            if reply is not None:
                if reply in (20001, 20028, 20062):
                    pending.add(reply)
                client.send(reply, {})
                check()
        if len(client.frames) > index:
            continue
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise RuntimeError("陣營秘境20秒内结算未确认，未重发挑战")
        client.pump(seconds=min(0.3, remaining), until=lambda code: code == 20006)


def run_task(r, params=None, log=None, stop=None):
    log, stop = log or (lambda _: None), stop or (lambda: False)
    reader = QueryReader(r, stop)
    client = reader.client
    role = deepcopy(getattr(reader.bot, "role", None))
    out = {"fights": 0, "sweeps": 0, "bought": 0, "stages": [], "attemptedCommands": [],
           "temple": 0, "remaining": None, "before": None, "after": None}
    actions = []

    def outcome(ok, detail, *, idle=False, skipped=False):
        return TaskResult(ok, out["fights"] + out["sweeps"], detail,
                          [{"modeResult": deepcopy(out)}] + deepcopy(actions),
                          idle=idle, skipped=skipped)

    def check():
        reader.check()
        if (getattr(client, "_transport_err", None)
                or getattr(reader.bot, "role", None) != role):
            raise RuntimeError("陣營秘境连接或角色已变化，未继续操作")

    def now():
        check()
        return client.now() if callable(getattr(client, "now", None)) else int(time.time())

    def state():
        check()
        value = snapshot(reader, rules)
        check()
        out["after"], out["remaining"] = value, value["num"]
        return value

    def send(command, body):
        check()
        record = {"command": command, "request": deepcopy(body),
                  "confirmed": False, "before": deepcopy(current)}
        actions.append(record)
        out["attemptedCommands"].append(command)
        value = reader.send(command, body, secs=6)
        record["reply"] = deepcopy(value)
        check()
        validate(client, command, value)
        if value["code"] != 1:
            raise RuntimeError("陣營秘境操作被拒绝：" + value["msg"] + "；未重发或改打其它目标")
        return record

    def identities(before, after, target=None, cleared=None):
        if (before["day"] != after["day"] or len(before["list"]) != len(after["list"])
                or {row["type"] for row in before["list"]} != {row["type"] for row in after["list"]}):
            return False
        new = {row["type"]: row for row in after["list"]}
        for row in before["list"]:
            expected = dict(row)
            if row["type"] == target:
                expected["boss_id"] = cleared
            if new[row["type"]] != expected:
                return False
        return True

    try:
        ps = {} if params is None else params
        if not isinstance(ps, dict):
            raise ValueError("陣營秘境参数无效")
        for key in ("dry_run", "challenge", "sweep", "buy_count", "skip_animation"):
            if key in ps and type(ps[key]) is not bool:
                raise ValueError("陣營秘境开关必须为布尔值")
        dry, challenge, sweep = ps.get("dry_run", False), ps.get("challenge", True), ps.get("sweep", False)
        maximum, sweep_max = uint(ps.get("max_fight", 10), 20), uint(ps.get("max_sweep", 10), 20)
        temple_limit = uint(ps.get("max_challenge", 5), 5)
        want, buys = uint(ps.get("temple", 0), 5), uint(ps.get("buy_limit", 0), 8)
        rules = load_rules()
        current = out["before"] = state()
        if dry:
            return outcome(True, "只查看陣營秘境开放状态和剩余次数，未布阵或挑战", skipped=True)
        if not ((challenge and maximum and temple_limit) or (sweep and sweep_max)):
            return outcome(True, "陣營秘境操作未启用或预算为0，未消耗", idle=True)
        heroes, settings, visited, finished = None, {}, set(), set()
        while out["fights"] < maximum or out["sweeps"] < sweep_max:
            check()
            opened = [row for row in current["list"] if row["endtime"] > now()
                      and current["day"] in rules["temples"][str(row["type"])]["open_day"]
                      and (not want or row["type"] == want) and row["type"] not in finished]
            if not opened:
                break
            target = min(opened, key=lambda row: (row["endtime"], row["type"]))
            temple = target["type"]
            if temple not in visited and len(visited) >= temple_limit:
                break
            stages = rules["groups"][str(target["group"])]
            stage = target["boss_id"] + 1
            next_stage = stages.get(str(stage))
            do_fight = bool(challenge and out["fights"] < maximum and next_stage)
            do_sweep = bool(sweep and out["sweeps"] < sweep_max and target["boss_id"] >= 10)
            if not do_fight and not do_sweep:
                finished.add(temple)
                continue
            if current["num"] == 0 and (not ps.get("buy_count", False) or out["bought"] >= buys):
                break
            if do_fight:
                if next_stage["limit_dun_id"] > target["boss_id"]:
                    raise ValueError("陣營秘境前置关卡未确认，未挑战")
                if heroes is None:
                    from panel_partner import fetch_partners
                    heroes = fetch_partners(reader, log=log, stop=stop)
                    check()
                picked = select_team(heroes, next_stage["limit"])
                if temple not in settings:
                    saved = reader.send(11211, {"type": temple + 11}, secs=6)
                    validate(client, 11211, saved)
                    if saved["type"] != temple + 11:
                        raise ValueError("陣營秘境保存设置归属不匹配")
                    import formation_data as FD
                    config = FD.by_type(saved["formation_type"])
                    ft = saved["formation_type"] if config and config["slots"] == 6 else 11
                    config = FD.by_type(ft)
                    if not config or config["slots"] != 6:
                        raise ValueError("陣營秘境六人阵法未确认")
                    settings[temple] = (ft, saved["hallows_id"],
                                       [row["order"] for row in config["pos_list"]])
                ft, hallows, positions = settings[temple]
                body = {"type": temple, "boss_id": stage, "formation_type": ft,
                        "hallows_id": hallows, "pos_info": [
                            {"pos": pos, "id": hero["partner_id"]} for pos, hero in zip(positions, picked)]}
                command = 25001
            else:
                body, command = {"type": temple, "boss_id": target["boss_id"]}, 25002
            # Recheck after roster/planning I/O; never act on an outdated stage or timer.
            before = state()
            if before != current or target["endtime"] <= now():
                raise RuntimeError("陣營秘境规划期间状态变化，未使用旧目标")
            idle = reader.send(20030, {}, secs=3)
            validate(client, 20030, idle)
            if uint(idle["is_in_combat"], 1) != 0:
                raise RuntimeError("已有战斗未结束，未发陣營秘境挑战")
            if current["num"] == 0:
                normal = str(current["buy_num"] + 1)
                privileged = str(current["pr_buy_num"] + 1)
                normal_buy = normal in rules["buyCost"]
                price = rules["buyCost"].get(normal) if normal_buy else rules["privilegeCost"].get(privileged)
                if price is None:
                    break
                record = send(25003, {})
                record["nativePrice"] = price
                after = state()
                if (after["num"] != current["num"] + 1 or not identities(current, after)
                        or after["buy_num"] != current["buy_num"] + int(normal_buy)
                        or after["pr_buy_num"] != current["pr_buy_num"] + int(not normal_buy)):
                    raise RuntimeError("陣營秘境购买已受理但次数未确认，未重发")
                record["confirmed"], record["after"] = True, after
                out["bought"] += 1
                current = after
            visited.add(temple)
            out["temple"] = temple
            cursor = len(client.frames)
            record = send(command, body)
            if command == 25001:
                record["battleTrace"] = []
                record["settlement"] = wait_battle(
                    client, cursor, check, record["battleTrace"], skip=ps.get("skip_animation", True))
            after = state()
            record["after"] = after
            if command == 25001 and record["settlement"]["result"] != 1:
                out["actualLoss"] = True
                raise RuntimeError("陣營秘境实际战败，已保留先前进度，未重打或转扫荡")
            expected = stage if command == 25001 else target["boss_id"]
            if (not identities(current, after, temple, expected)
                    or after["num"] != current["num"] - 1
                    or after["buy_num"] != current["buy_num"]
                    or after["pr_buy_num"] != current["pr_buy_num"]):
                raise RuntimeError("陣營秘境关卡或次数未独立确认，未重发")
            record["confirmed"] = True
            out["fights" if command == 25001 else "sweeps"] += 1
            if command == 25001:
                out["stages"].append(stage)
            current = after
            log(f"{rules['temples'][str(temple)]['name']} 第{body['boss_id']}关"
                f"{'挑战' if command == 25001 else '扫荡'}已确认；剩余{current['num']}次")
        count = out["fights"] + out["sweeps"]
        return outcome(True, f"陣營秘境确认挑战{out['fights']}关、扫荡{out['sweeps']}次；"
                       f"剩余{out['remaining']}次；购买{out['bought']}次", idle=count == 0)
    except Exception as error:
        detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else (
            type(error).__name__ + "：陣營秘境结果未确认，未重发")
        log(detail)
        return outcome(False, detail)
