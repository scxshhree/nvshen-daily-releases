"""跨服天梯: existing attempts, protected opponents and verified settlement."""

import time

from query_runtime import QueryReader

CMD_INFO, CMD_LIST, CMD_FIGHT, CMD_RESULT, CMD_OPEN = 24300, 24301, 24303, 24307, 24312


def _object(value):
    if (not isinstance(value, dict)
            or any(not isinstance(key, str) or key.startswith("_") for key in value)):
        raise ValueError("跨服天梯回包缺失或不完整，未重发操作")
    return value


def _number(value, key, maximum=0xffffffff, minimum=0):
    result = value.get(key)
    if type(result) is not int or not minimum <= result <= maximum:
        raise ValueError("跨服天梯计数或身份无效，未猜测进度")
    return result


def base_info(value):
    value = _object(value)
    for key, maximum in (("rank", 65535), ("best_rank", 65535),
                         ("can_combat_num", 255), ("buy_combat_num", 255)):
        _number(value, key, maximum)
    for key in ("ref_time", "combat_time"):
        result = value.get(key)
        if type(result) is not int or not -0x80000000 <= result <= 0x7fffffff:
            raise ValueError("跨服天梯周期信息无效")
    return value


def opponents(value):
    value = _object(value)
    if _number(value, "type", 1) != 0 or not isinstance(value.get("f_list"), list):
        raise ValueError("跨服天梯完整对手列表未确认")
    keys, slots, unique = {}, set(), []
    for row in value["f_list"]:
        row = _object(row)
        rid, idx = _number(row, "rid", minimum=1), _number(row, "idx", 255, 1)
        for field in ("rank", "power"):
            _number(row, field)
        if (not isinstance(row.get("srv_id"), str) or not row["srv_id"]
                or not isinstance(row.get("name"), str) or not row["name"]):
            raise ValueError("跨服天梯对手身份无效")
        key = (rid, row["srv_id"])
        if idx in slots:
            raise ValueError("跨服天梯对手身份或位置重复")
        slots.add(idx)
        if key in keys:
            previous = {k: v for k, v in keys[key].items() if k != "idx"}
            current = {k: v for k, v in row.items() if k != "idx"}
            if previous != current:
                raise ValueError("跨服天梯同一对手数据冲突")
            continue
        keys[key] = row
        unique.append(row)
    return unique


def run_ladder(r, bot, log=None, want=10, dry=False, stop=None, excluded=None,
               rank_first=False, players_first=False, retry_busy=False, clear_attempts=False,
               refresh_limit=0):
    """Use existing attempts; optionally refresh the list when its cooldown is clear."""
    log, stop = log or (lambda _: None), stop or (lambda: False)
    out = {"ok": False, "open": False, "idle": False, "fights": 0, "accepted": 0,
           "wins": 0, "losses": 0, "bought": 0, "skipped": [], "evidence": [],
           "before": None, "after": None, "msg": ""}
    cli = getattr(r, "cli", None)
    sock = getattr(cli, "sock", None)
    identity = tuple((getattr(bot, "role", {}) or {}).get(key)
                     for key in ("rid", "srv_id", "name"))

    def invalid():
        return (stop() or getattr(bot, "cli", None) is not cli
                or getattr(cli, "sock", None) is not sock
                or bool(getattr(cli, "_transport_err", None))
                or tuple((getattr(bot, "role", {}) or {}).get(key)
                         for key in ("rid", "srv_id", "name")) != identity)

    reader = QueryReader(r, invalid)

    def drain(deadline):
        while getattr(cli, "rx", b""):
            reader.check()
            remaining = deadline - time.monotonic()
            if remaining <= 0 or not callable(getattr(cli, "pump", None)):
                raise ValueError("跨服天梯半包未收完整，未继续操作或重发")
            reader.call(cli.pump, seconds=min(.25, remaining))

    def request(command, values=None):
        reader.check()
        deadline = time.monotonic() + 8
        drain(deadline)
        start = len(cli.frames)
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise ValueError("跨服天梯请求期限已到，未继续发包")
        value = reader.send(command, values or {}, secs=remaining)
        drain(deadline)
        for code, body in cli.frames[start:]:
            if code == command:
                value = _object(body if isinstance(body, dict) else cli.codec.decode(code, body))
        value = _object(value)
        out["evidence"].append({"cmd": command, "reply": value, "frameStart": start})
        return value

    def opened():
        return _number(request(CMD_OPEN), "code", 1) == 1

    def info():
        current = base_info(request(CMD_INFO))
        out["after"] = current
        out.update(can=current["can_combat_num"], rank=current["rank"], best=current["best_rank"])
        return current

    def same_cycle(current):
        if (current["combat_time"] != out["before"]["combat_time"]
                or current["buy_combat_num"] != out["before"]["buy_combat_num"]):
            raise ValueError("跨服天梯周期或购买计数变化，未继续挑战")

    try:
        if (type(want) is not int or not 1 <= want <= 20 or type(dry) is not bool
                or type(rank_first) is not bool or type(players_first) is not bool
                or type(retry_busy) is not bool or type(clear_attempts) is not bool
                or type(refresh_limit) is not int or not 0 <= refresh_limit <= 3):
            raise ValueError("跨服天梯目标须为 1 至 20 次，只读开关须为布尔值")
        reader.check()
        if (type(identity[0]) is not int or identity[0] <= 0
                or not all(isinstance(value, str) and value for value in identity[1:])
                or not isinstance(getattr(cli, "frames", None), list)):
            raise ValueError("当前角色或连接记录未确认，未执行跨服天梯")
        if not opened():
            out.update(ok=True, idle=True, msg="跨服天梯当前未开放，未挑战或购买")
            return out
        out["open"] = True
        current = info()
        out["before"] = current
        if dry:
            out.update(ok=True, idle=True, msg=f"只查看：跨服天梯排名 {out['rank']}，现有次数 {out['can']}")
            return out
        import whitelist
        owned = whitelist.owned_roles()
        attempted = set(excluded or ())
        refreshed = 0
        while out["fights"] < want:
            reader.check()
            same_cycle(current)
            if current["can_combat_num"] == 0:
                out.update(ok=True, idle=out["fights"] == 0, msg="跨服天梯现有次数已用完，未购买")
                return out
            pool = opponents(request(CMD_LIST))
            pool = [row for row in pool if row["rank"] > 0 and row["power"] > 0
                    and (row["rid"], row["srv_id"]) not in attempted
                    and not whitelist.is_owned_role(row, owned)]
            better = [row for row in pool if not current["rank"] or row["rank"] < current["rank"]]
            if not clear_attempts:
                pool = better
            def priority(row):
                robot = int(row["srv_id"].lower() in whitelist.ROBOT_SRV)
                order = ((row["rank"], row["power"]) if rank_first
                         else (row["power"], row["rank"]))
                return (robot if players_first else 0, *order, row["idx"])
            pool.sort(key=priority)
            target, skipped = whitelist.pick_target(pool, log=log)
            out["skipped"].extend(skipped)
            if target is None:
                if refreshed < refresh_limit and callable(getattr(cli, "now", None)):
                    if not opened():
                        raise ValueError("跨服天梯已关闭")
                    fresh = info()
                    same_cycle(fresh)
                    if (fresh["can_combat_num"] != current["can_combat_num"]
                            or request(20060, {"combat_type": 18}) != {"combat_type": 18, "type": 0}):
                        raise ValueError("跨服天梯次数已变化或仍在战斗，未刷新")
                    if fresh["ref_time"] <= cli.now():
                        refreshed += 1
                        if _number(request(24304), "code", 1) != 1:
                            raise ValueError("跨服天梯对手刷新未确认，未重发")
                        current = info()
                        same_cycle(current)
                        if current["can_combat_num"] != fresh["can_combat_num"]:
                            raise ValueError("对手刷新后次数变化，未继续")
                        continue
                detail = ("没有可挑战的非本人对手" if clear_attempts
                          else "没有可挑战的更高排名非本人对手")
                out.update(ok=True, idle=out["fights"] == 0, msg=detail + "，未刷新或购买")
                return out
            log(f"  跨服天梯选择 {target['name']}，排名 {target['rank']}，战力 {target['power']}")
            if not opened():
                raise ValueError("跨服天梯已关闭，未继续挑战")
            fresh = info()
            same_cycle(fresh)
            if fresh["can_combat_num"] != current["can_combat_num"]:
                raise ValueError("跨服天梯挑战次数被其它操作改变，未继续挑战")
            busy = _object(request(20060, {"combat_type": 18}))
            if (_number(busy, "combat_type", 255) != 18 or _number(busy, "type", 1) != 0):
                raise ValueError("跨服天梯已有战斗，未重复挑战、恢复或退出")
            ack = request(CMD_FIGHT, {"rid": target["rid"], "srv_id": target["srv_id"]})
            attempted.add((target["rid"], target["srv_id"]))
            cursor = out["evidence"][-1]["frameStart"]
            rematched = ack.get("msg") in ("您的排名已發生較大變動， 已為您重新匹配對手",
                                           "該玩家排名發生較大變動，已為您重新匹配對手")
            if (retry_busy and ack.get("code") == 0 and type(ack.get("code")) is int
                    and (rematched or ack.get("msg") in ("當前玩家正在被挑戰，請稍後嘗試",
                                                         "該排名玩家正在被挑戰，請稍後挑戰"))):
                current = info()
                same_cycle(current)
                busy = request(20060, {"combat_type": 18})
                if (current["can_combat_num"] != fresh["can_combat_num"]
                        or not rematched and current["rank"] != fresh["rank"]
                        or busy != {"combat_type": 18, "type": 0}):
                    raise ValueError("跨服天梯拒绝后次数或战斗状态变化，未继续")
                log("  跨服天梯请求明确未受理且未扣次数，读取最新对手继续")
                continue
            if (_number(ack, "code", 255) != 1 or not isinstance(ack.get("msg"), str)):
                raise ValueError("跨服天梯挑战未确认受理，未重发或换对手")
            out["accepted"] += 1
            result = reader.call(
                bot.fight, {CMD_RESULT}, deadline=180, after=cursor, combat_type=18,
                stop=invalid, tag="跨服天梯", idle_timeout=20)
            result = _object(result)
            verdict = _number(result, "result", 2, 1)
            if (result.get("def_name") != target["name"]
                    or result.get("rid") != target["rid"]
                    or result.get("srv_id") != target["srv_id"]
                    or not getattr(bot, "settle", [])
                    or bot.settle[-1][0] != CMD_RESULT or bot.settle[-1][1] is not result):
                raise ValueError("跨服天梯结算来源或对手未确认")
            rank = _number(result, "atk_rank", 65535)
            current = info()
            same_cycle(current)
            if (current["can_combat_num"] != fresh["can_combat_num"] - 1
                    or current["rank"] != rank):
                raise ValueError("跨服天梯结算后次数或排名未独立确认，未重发")
            out["fights"] += 1
            out["wins" if verdict == 1 else "losses"] += 1
            out["evidence"].append({"cmd": CMD_RESULT, "reply": result, "confirmed": True})
            log(f"  跨服天梯已确认 {out['fights']} 场，排名 {out['rank']}，剩余 {out['can']} 次")
        out.update(ok=True, msg=f"跨服天梯已确认 {out['fights']} 场，胜 {out['wins']} / 负 {out['losses']}")
    except Exception as error:
        out["msg"] = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
        log("  跨服天梯未全部确认：" + out["msg"])
    return out


if __name__ == "__main__":
    raise SystemExit("请从保存主号的任务卡运行「跨服天梯」；本模块不再维护独立账号或重复登录。")
