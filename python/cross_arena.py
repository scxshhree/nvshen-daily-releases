"""跨服競技: reach today's participation target and verify free chest claims."""

import json
import re
import time

from query_runtime import QueryReader, bag_snapshot_rows

CMD_INFO, CMD_LIST, CMD_GET_FORM = 25600, 25601, 25605
CMD_FIGHT, CMD_AWARD_INFO, CMD_CLAIM = 25606, 25607, 25608
CMD_OPEN, CMD_RESULT = 25610, 25611
AWARD_TIERS = (1, 3, 5)


def _object(value):
    if (not isinstance(value, dict)
            or any(not isinstance(key, str) or key.startswith("_") for key in value)):
        raise ValueError("跨服競技回包缺失或不完整，未重发操作")
    return value


def _number(value, key, maximum=0xffffffff, minimum=0):
    result = value.get(key)
    if type(result) is not int or not minimum <= result <= maximum:
        raise ValueError("跨服競技计数或身份无效，未猜测进度")
    return result


def load_rules():
    from pathlib import Path
    from paths import lua_config_path
    from probe_grow import _grab, _split_top
    text = Path(lua_config_path("arena_cluster_data.lua")).read_text(encoding="utf-8")

    def entries(name):
        match = re.search(r"Config\.ArenaClusterData\." + name + r"\s*=\s*\{", text)
        if match is None:
            raise ValueError("跨服競技配置未完整加载")
        return _split_top(_grab(text, match.end() - 1))

    def array(entry, field):
        match = re.search(r"\b" + field + r"\s*=\s*(\{[\d{},\s]+\}|\d+)", entry)
        if match is None:
            raise ValueError("跨服競技配置数值未确认")
        raw = match.group(1)
        if raw.startswith("{"):
            raw = _grab(entry, match.start(1))
        return json.loads(raw.replace("{", "[").replace("}", "]"))

    constants = {}
    for entry in entries("data_const"):
        match = re.match(r'\["([a-z_]+)"\]\s*=', entry)
        if match and match[1] in ("season_time", "arena_ticketcost", "arena_skip_count", "lev_limt"):
            if match[1] in constants:
                raise ValueError("跨服競技配置重复")
            constants[match[1]] = array(entry, "val")
    awards = {}
    for entry in entries("data_daily_award"):
        match = re.match(r"\[(\d+)\]\s*=", entry)
        if not match or int(match[1]) in awards:
            raise ValueError("跨服競技宝箱配置无效")
        awards[int(match[1])] = array(entry, "items")
    if (set(awards) != set(AWARD_TIERS) or set(constants) != {
            "season_time", "arena_ticketcost", "arena_skip_count", "lev_limt"}
            or constants["season_time"] != [2, 4, 6]
            or type(constants["arena_skip_count"]) is not int or constants["arena_skip_count"] < 0
            or type(constants["lev_limt"]) is not int or constants["lev_limt"] <= 0):
        raise ValueError("跨服競技规则未确认")
    cost = constants["arena_ticketcost"]
    if (not isinstance(cost, list) or len(cost) != 1 or len(cost[0]) != 2
            or any(type(n) is not int or n <= 0 for n in cost[0])):
        raise ValueError("跨服競技挑战券费用未确认")
    return {"weekdays": constants["season_time"], "ticket": cost[0][0], "cost": cost[0][1],
            "skipAfter": constants["arena_skip_count"], "minimumLevel": constants["lev_limt"],
            "awards": awards}


def award_state(value):
    value = _object(value)
    had = _number(value, "had_combat_num", 65535)
    rows = value.get("num_list")
    if not isinstance(rows, list):
        raise ValueError("跨服競技宝箱状态未确认")
    got = []
    for row in rows:
        row = _object(row)
        tier = _number(row, "num", 255, 1)
        if tier not in AWARD_TIERS or tier > had or tier in got:
            raise ValueError("跨服競技宝箱档位无效")
        got.append(tier)
    return {"had": had, "claimed": sorted(got)}


def base_info(value):
    value = _object(value)
    for key, maximum in (("rank", 65535), ("max_rank", 65535), ("score", 0xffffffff),
                         ("can_combat_num", 255), ("buy_combat_num", 255),
                         ("start_time", 0xffffffff), ("end_time", 0xffffffff),
                         ("season_combat_num", 0xffffffff)):
        _number(value, key, maximum)
    _number(value, "is_auto", 1)
    return value


def formation(value):
    value = _object(value)
    if _number(value, "type", 2, 1) != 1 or not isinstance(value.get("formations"), list):
        raise ValueError("跨服競技进攻阵容未确认")
    orders, identities, populated = set(), set(), 0
    for team in value["formations"]:
        team = _object(team)
        order = _number(team, "order", 3, 1)
        if order in orders:
            raise ValueError("跨服競技阵容队号重复")
        orders.add(order)
        _number(team, "formation_type", 255)
        _number(team, "hallows_id")
        _number(team, "is_hidden", 1)
        rows = team.get("pos_info")
        if not isinstance(rows, list):
            raise ValueError("跨服競技阵位未确认")
        slots = set()
        for row in rows:
            row = _object(row)
            pos, pid = _number(row, "pos", 6, 1), _number(row, "id", minimum=1)
            if pos in slots or pid in identities:
                raise ValueError("跨服競技阵位或伙伴重复")
            slots.add(pos)
            identities.add(pid)
        if rows:
            if team["formation_type"] == 0:
                raise ValueError("跨服競技阵法未确认")
            populated += 1
    if populated < 2:
        raise ValueError("跨服競技至少需要两支已保存队伍，请先在游戏中布阵")
    return value


def opponents(value):
    value = _object(value)
    if _number(value, "type", 1) != 0 or not isinstance(value.get("f_list"), list):
        raise ValueError("跨服競技完整对手列表未确认")
    keys = set()
    for row in value["f_list"]:
        row = _object(row)
        rid = _number(row, "rid", minimum=1)
        _number(row, "idx", 255, 1)
        _number(row, "power")
        if not isinstance(row.get("srv_id"), str) or not isinstance(row.get("name"), str):
            raise ValueError("跨服競技对手身份未确认")
        key = (rid, row["srv_id"])
        if key in keys:
            raise ValueError("跨服競技对手重复")
        keys.add(key)
    return value["f_list"]


def _accepted(value):
    return type(value.get("code")) is int and value["code"] == 1 and isinstance(value.get("msg"), str)


def wait_match(bot, cursor, stop, log, recover=None):
    """Three team results at most, followed by the distinct match settlement."""
    import battle_info
    from endless_trail2 import unlocked_battle_speed
    rules = battle_info.types().get(28, {})
    round_limit = rules.get("max_action_count")
    if type(round_limit) is not int or not 1 <= round_limit <= 30:
        raise ValueError("跨服競技回合上限未确认，未继续战斗")
    for team in range(4):
        budget = 20 * round_limit if team < 3 else 20
        expires = time.monotonic() + budget
        result = bot.fight({20006, CMD_RESULT}, deadline=budget,
                           after=cursor, combat_type=28, stop=stop, tag="跨服競技",
                           idle_timeout=20, battle_speed=unlocked_battle_speed(bot.role),
                           max_actions=round_limit)
        # Each already acknowledged skill round owns at most one status probe.
        for _ in range(round_limit):
            ack = getattr(bot, "last_fight_ack", None)
            if (result is not None or stop() or recover is None
                    or getattr(bot, "last_fight_wait_reason", None) != "idle_timeout"
                    or not isinstance(ack, tuple) or len(ack) != 2 or ack[0] != 20005
                    or type(ack[1]) is not int or not 1 <= ack[1] <= round_limit
                    or time.monotonic() >= expires):
                break
            fresh = recover(min(6, expires - time.monotonic()), ack[1])
            remaining = expires - time.monotonic()
            if fresh is None or remaining <= 0:
                break
            result = bot.fight(
                {20006, CMD_RESULT}, deadline=remaining, after=fresh, combat_type=28,
                stop=stop, tag="跨服競技", idle_timeout=20,
                battle_speed=unlocked_battle_speed(bot.role), max_actions=round_limit,
                resume_action=ack[1])
        if result is None or stop():
            return False
        _object(result)
        _number(result, "result", 2)
        settled = getattr(bot, "settle", [])
        if not settled or settled[-1][1] is not result:
            raise ValueError("跨服競技结算来源未确认")
        command = settled[-1][0]
        if command == CMD_RESULT:
            return True
        if command != 20006 or team >= 3 or result.get("combat_type") != 28:
            raise ValueError("跨服競技队伍结算范围无效")
        log(f"  跨服競技：第 {team + 1} 队已结束，等待整场次数")
    return False


def run_arena(r, bot, log=None, want=5, dry=False, stop=None, players_first=False,
              excluded=None, refresh_limit=0):
    """Never purchase, change formation, replay an unknown send or reconnect."""
    log = log or (lambda _: None)
    stop = stop or (lambda: False)
    out = {"ok": False, "idle": False, "open": False, "fights": 0, "accepted": 0,
           "resumed": 0, "continued": 0, "awards": [], "before": None, "after": None,
           "evidence": [], "msg": ""}
    cli = getattr(r, "cli", None)
    sock = getattr(cli, "sock", None)
    identity = tuple((getattr(bot, "role", {}) or {}).get(key) for key in ("rid", "srv_id", "name"))

    def invalid():
        return (stop() or bot.cli is not cli or getattr(cli, "sock", None) is not sock
                or tuple((getattr(bot, "role", {}) or {}).get(key)
                         for key in ("rid", "srv_id", "name")) != identity
                or bool(getattr(cli, "_transport_err", None)))

    reader = QueryReader(r, invalid)

    def drain(deadline):
        while getattr(cli, "rx", b""):
            reader.check()
            remaining = deadline - time.monotonic()
            if remaining <= 0 or not callable(getattr(cli, "pump", None)):
                raise ValueError("跨服競技回包尚未完整，未继续操作或重发")
            reader.call(cli.pump, seconds=min(.25, remaining))

    def request(command, values=None, seconds=6):
        reader.check()
        deadline = time.monotonic() + seconds
        drain(deadline)
        start = len(cli.frames)
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise ValueError("跨服競技查询时间已用尽，未继续发包")
        value = reader.send(command, values or {}, secs=remaining)
        drain(deadline)
        # Bag readers already merge 10504 into 10500; the raw base is incomplete.
        if command != 10500:
            for code, body in cli.frames[start:]:
                if code == command:
                    value = _object(body if isinstance(body, dict) else cli.codec.decode(code, body))
        value = _object(value)
        out["evidence"].append({"cmd": command, "reply": value})
        return value

    def state():
        value = award_state(request(CMD_AWARD_INFO))
        if out["after"] is not None and (value["had"] < out["after"]["had"]
                or not set(out["after"]["claimed"]) <= set(value["claimed"])):
            raise ValueError("跨服競技日进度发生回退，未跨日继续挑战或领奖")
        out["after"], out["had"] = value, value["had"]
        return value

    probed_rounds = set()
    refreshed = 0

    def recover_current(seconds, acknowledged_round):
        from query_runtime import validate_fields

        reader.check()
        probe_cursor = len(cli.frames)
        previous = []
        for index, (code, body) in enumerate(cli.frames[cursor:probe_cursor], cursor):
            if code not in (20027, 20013):
                continue
            value = body if isinstance(body, dict) else cli.codec.decode(code, body)
            validate_fields(cli.codec.recv[str(code)], value)
            if value["combat_type"] == 28:
                previous.append((index, value))
        if not previous or not all(previous[-1][1].get(key) for key in (
                "actor_role_name", "target_role_name")):
            return None
        initial = max((index for index, (code, _) in enumerate(cli.frames[cursor:probe_cursor], cursor)
                       if code == 20027), default=cursor)
        token = initial, acknowledged_round
        if token in probed_rounds:
            return None
        import battle_info
        limit = battle_info.types()[28]["max_action_count"]
        last_round = previous[-1][1].get("action_count", 0)
        for code, body in cli.frames[previous[-1][0] + 1:probe_cursor]:
            if code == 20002:
                value = body if isinstance(body, dict) else cli.codec.decode(code, body)
                validate_fields(cli.codec.recv["20002"], value)
                if value["combat_type"] == 28:
                    last_round = _number(value, "action_count", limit + 1, 1)
        if last_round != acknowledged_round:
            return None
        probed_rounds.add(token)
        status = request(20060, {"combat_type": 28}, seconds=seconds)
        validate_fields(cli.codec.recv["20060"], status)
        if status != {"combat_type": 28, "type": 1}:
            return None
        frames, rounds = [], []
        for code, body in cli.frames[probe_cursor:]:
            if code in (20013, 20002):
                value = body if isinstance(body, dict) else cli.codec.decode(code, body)
                validate_fields(cli.codec.recv[str(code)], value)
                (frames if code == 20013 else rounds).append(value)
        if frames:
            if len(frames) != 1 or frames[0]["combat_type"] != 28 or any(
                    frames[0][key] != previous[-1][1][key]
                    for key in ("actor_role_name", "target_role_name")):
                return None
        elif any(
                value["combat_type"] != 28
                or not last_round < _number(value, "action_count", limit + 1, 1)
                for value in rounds):
            return None
        reader.check()
        out["continued"] += 1
        log("  跨服競技：已确认服务端仍在同一对局，未追加挑战")
        return probe_cursor

    def claim(current):
        for tier in AWARD_TIERS:
            if tier > current["had"] or tier in current["claimed"]:
                continue
            ack = request(CMD_CLAIM, {"num": tier})
            if not _accepted(ack):
                raise ValueError("跨服競技宝箱领取未获确认，未重发")
            current = state()
            if tier not in current["claimed"]:
                raise ValueError("跨服競技宝箱领取后状态未确认，未重发")
            out["awards"].append(tier)
            log(f"  跨服競技：{tier} 次宝箱已确认领取")
        return current

    try:
        if (type(want) is not int or not 1 <= want <= 5 or type(dry) is not bool
                or type(players_first) is not bool):
            raise ValueError("跨服競技目标必须为当天累计 1 至 5 次，只读开关须为布尔值")
        reader.check()
        rules = load_rules()
        status = _number(request(CMD_OPEN), "code", 2)
        out["open"] = status == 1
        if status != 1:
            out.update(ok=True, idle=True, msg="跨服競技未开放或暂停，未挑战或领奖")
            return out
        info = base_info(request(CMD_INFO))
        current = state()
        out["before"] = current
        log(f"  跨服競技：今日 {current['had']}/5，已领宝箱 {current['claimed']}")
        if dry:
            out["formation"] = request(CMD_GET_FORM, {"type": 1})
            out["inventory"] = request(10500)
            bag_snapshot_rows(out["inventory"])
            out["info"] = info
            out.update(ok=True, idle=True, msg="只读：已查询跨服競技次数、宝箱、阵容和挑战券")
            return out
        current = claim(current)
        while current["had"] < want and out["accepted"] < want:
            reader.check()
            if _number(getattr(bot, "role", {}) or {}, "lev") < rules["minimumLevel"]:
                raise ValueError("跨服競技角色等级未满足，未挑战")
            if _number(request(CMD_OPEN), "code", 2) != 1:
                raise ValueError("跨服競技已关闭或暂停，未继续挑战")
            cursor = len(cli.frames)
            battle = request(20060, {"combat_type": 28})
            if _number(battle, "combat_type", 65535) != 28:
                raise ValueError("跨服競技战斗类型未确认，未重复挑战")
            if _number(battle, "type", 1) == 1:
                before = current["had"]
                # 20060 returns a fresh20013 reconnect frame for the current
                # battle. Resume only that window; never initiate another fight.
                resumable = False
                for command, body in cli.frames[cursor:]:
                    if command == 20013:
                        data = body if isinstance(body, dict) else cli.codec.decode(command, body)
                        resumable = _object(data).get("combat_type") == 28
                if not resumable:
                    raise ValueError("跨服競技仍有战斗进行但无当前续战数据，未重复挑战")
                log("  跨服競技：继续当前未结束场次，未发起新挑战")
                wait_match(bot, cursor, invalid, log, recover_current)
                reader.check()
                current = state()
                if current["had"] != before + 1:
                    raise ValueError("跨服競技续战后次数未确认，未重复挑战")
                out["resumed"] += 1
                current = claim(current)
                continue
            info = base_info(request(CMD_INFO))
            inventory = bag_snapshot_rows(request(10500))
            tickets = sum(row["quantity"] for row in inventory if row["base_id"] == rules["ticket"])
            if tickets < rules["cost"]:
                raise ValueError("跨服競技现有挑战券不足，未购买或继续挑战")
            formation(request(CMD_GET_FORM, {"type": 1}))
            import whitelist
            pool = [row for row in opponents(request(CMD_LIST))
                    if (row["rid"], row["srv_id"]) not in (excluded or ())]
            if players_first:
                pool = sorted(pool, key=lambda row: (
                    int(row["srv_id"].lower() in whitelist.ROBOT_SRV),
                    -_number(row, "score"), row["power"], row["idx"]))
            target, _ = whitelist.pick_target(pool, log=log)
            if target is None:
                if refreshed < refresh_limit and info["ref_time"] <= cli.now():
                    refreshed += 1
                    refresh = request(25609)
                    if not _accepted(refresh):
                        raise ValueError("跨服競技刷新未确认")
                    continue
                raise ValueError("跨服競技没有允许挑战的对手，未刷新或购买")
            # Re-read daily progress immediately before the one irreversible send.
            current = state()
            if current["had"] >= want:
                break
            before = current["had"]
            cursor = len(cli.frames)
            auto = int(info["season_combat_num"] >= rules["skipAfter"])
            ack = request(CMD_FIGHT, {"rid": target["rid"], "srv_id": target["srv_id"],
                                     "is_auto": auto}, seconds=2)
            if not _accepted(ack):
                raise ValueError("跨服競技挑战未获确认，未重发")
            out["accepted"] += 1
            # Existing playback engine sends only matching readiness/round ACKs.
            # Participation and chests, not wins, are the success authority.
            if not callable(getattr(bot, "fight", None)):
                raise ValueError("跨服競技缺少战斗读取器，挑战结果未确认")
            wait_match(bot, cursor, invalid, log, recover_current)
            reader.check()
            current = state()
            if current["had"] != before + 1:
                raise ValueError("跨服競技挑战后次数未独立确认，未重发")
            out["fights"] += 1
            log(f"  跨服競技：今日 {current['had']}/5，不计输赢")
            current = claim(current)
        current = claim(current)
        required = {tier for tier in AWARD_TIERS if tier <= want}
        out["ok"] = current["had"] >= want and required <= set(current["claimed"])
        out["idle"] = out["ok"] and not out["fights"] and not out["resumed"] and not out["awards"]
        out["msg"] = (f"跨服競技：今日 {current['had']}/5，已领宝箱 {current['claimed']}"
                      if out["ok"] else "跨服競技次数或宝箱尚未达成，未追加挑战")
    except Exception as error:
        out["msg"] = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
        transport_error = getattr(cli, "_transport_err", None)
        if stop():
            out["failure"] = {"kind": "stopped"}
            out["msg"] = "已停止跨服競技；已确认的次数和宝箱保留，未重发挑战"
        elif transport_error:
            out["failure"] = {"kind": "transport_error", "error": str(transport_error),
                              "command": getattr(cli, "_transport_err_cmd", None)}
            out["msg"] = f"跨服競技连接失效（{transport_error}）；已确认进度保留，未重发未知操作"
        elif (getattr(bot, "cli", None) is not cli or getattr(cli, "sock", None) is not sock
              or tuple((getattr(bot, "role", {}) or {}).get(key)
                       for key in ("rid", "srv_id", "name")) != identity):
            out["failure"] = {"kind": "source_changed"}
            out["msg"] = "跨服競技角色或连接已变化；已确认的进度保留，未混用会话或重发"
    log("  " + out["msg"])
    return out
