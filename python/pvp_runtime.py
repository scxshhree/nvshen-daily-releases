"""Typed PvP overview and bounded delegation to confirmed battle engines."""

from copy import deepcopy
import time

from daily_rewards_runtime import _PinnedClaimSession, _error
from query_runtime import validate_fields
from task_registry import TaskResult


MODES = {
    "arena": ("競技場", 20200, 20201, (20220, 20221), 5),
    "elitematch": ("精英賽", 24900, 24901, (24911, 24940), 39),
    "ladder": ("跨服天梯", 24300, 24301, (24308, 24309), 33),
    "guildwar": ("公會戰", 24204, 24200, (24213, 24205), 30),
}
READS = frozenset({20030, 20060, 20200, 20201, 20220, 20221, 24900, 24901,
                   24905, 24911, 24920, 24930, 24940, 24300, 24301, 24308, 24309, 24312,
                   24204, 24200, 24213, 24205, 12900,
                   27220, 27221, 27223, 27243, 27251, 27255, 29000, 29025, 29026})


TEAM_MODES = {
    "arenateam": ("合縱連橫", 27220, 27252, 27253, 27224, 35, 2),
    "arenamany": ("多人擂臺", 29000, 29019, 29020, 29031, 42, 1),
}


def team_awards(rows):
    seen = {}
    for row in rows:
        if not row["award_id"] or row["award_id"] in seen or row["status"] not in (0, 1, 2):
            raise ValueError("竞技宝箱身份重复或领取状态未知")
        seen[row["award_id"]] = row["status"]
    return seen


def team_members(rows, *, required=False):
    identities, slots = set(), set()
    for row in rows:
        key = row["rid"], row["sid"]
        if (not key[0] or not key[1] or key in identities
                or row["pos"] not in (1, 2, 3) or row["pos"] in slots):
            raise ValueError("竞技队员身份或出战位置无效")
        identities.add(key)
        slots.add(row["pos"])
    if required and not rows:
        raise ValueError("竞技队伍尚未确认，未匹配或挑战")
    return identities


def team_state(codec, command, value):
    validate_fields(codec.recv[str(command)], value)
    if value["state"] not in (range(5) if command == 27220 else (0, 1)):
        raise ValueError("竞技开放状态未知，未当作未开放")
    if command == 27220 and value["is_sign"] not in (0, 1):
        raise ValueError("合縱連橫报名状态未知")
    team_awards(value["award_list"])
    team_members(value["team_members"])
    return value


def team_countdown_matches(before, after, elapsed):
    """27220 end_time is remaining seconds, unlike 29000's epoch time."""
    difference = before["end_time"] - after["end_time"]
    return (0 <= difference <= max(0, elapsed) + 2
            and dict(before, end_time=after["end_time"]) == after)


def team_snapshot(reader, mode, log=None, stop=None):
    """Shared read-only panel snapshot, never 29016 matching."""
    session = Session(reader, stop)
    name, command, _, _, _, _, opened = TEAM_MODES[mode]
    info = team_state(session.codec, command, session.request(command))
    result = {"info": info, "state": info["state"], "open": info["state"] == opened,
              "can": info["count"], "myteam": {}, "rivals": [], "match": {},
              "rank": {}, "logs": [], "note": "", "msg": "", "signed": info.get("is_sign", 0)}
    if mode == "arenateam":
        if info["tid"]:
            result["myteam"] = session.request(27221)
            result["rivals"] = session.request(27251)["rival_list"]
        result["rank"] = session.request(27223, {"start_rank": 1, "end_rank": 20})
        result["logs"] = session.request(27255)["arena_team_log"]
    else:
        result["rank"] = session.request(29025, {"start_num": 1, "end_num": 10})
        result["logs"] = session.request(29026)["holiday_arena_team_log"]
        result["note"] = name + "只读状态；未发起匹配"
    return result


def run_team_mode(reader, mode, params=None, log=None, stop=None, *, exclude_teams=()):
    """Native team modes on one session; preview never matches or reports fights."""
    log = log or (lambda _: None)
    name, info_cmd, fight_cmd, settle_cmd, claim_cmd, combat_type, open_state = TEAM_MODES[mode]
    summary = {"kind": mode + "-battles", "attempted": 0, "matched": 0,
               "fights": 0, "claimed": [], "signed": False, "skippedOpponents": [],
               "settlements": [], "bought": 0}
    session = None

    def outcome(ok, message, *, idle=False, preview=False):
        log("  " + message)
        return TaskResult(ok, summary["fights"] + len(summary["claimed"]) + int(summary["signed"]),
                          message, [summary] + (session.records if session else []),
                          idle=idle, skipped=preview)

    try:
        ps = _options(params, ("dry_run", "buy", "refresh_empty"))
        excluded = set(exclude_teams)
        refreshed = False
        maximum = ps.get("times", 3 if mode == "arenateam" else 2)
        if type(maximum) is not int or not 0 <= maximum <= 20 or ps.get("buy", False):
            raise ValueError(name + "只用现有次数，上限须为0至20；不自动购买")
        session = Session(reader, stop)
        observed = {}

        def state():
            value = deepcopy(team_state(session.codec, info_cmd, session.request(info_cmd)))
            observed[id(value)] = time.monotonic()
            return value

        def same_cycle(before, after):
            fields = ("state", "tid", "srv_id") if mode == "arenateam" else ("state", "end_time", "buy_count")
            if any(before[key] != after[key] for key in fields):
                raise ValueError(name + "活动周期或队伍已变化，未继续操作")
            if mode == "arenateam":
                elapsed = observed[id(after)] - observed[id(before)]
                if not 0 <= before["end_time"] - after["end_time"] <= max(0, elapsed) + 2:
                    raise ValueError(name + "活动倒计时变化异常，未继续操作")
            if team_members(before["team_members"]) != team_members(after["team_members"]):
                raise ValueError(name + "我方队伍已变化，未混用状态")
            old, new = team_awards(before["award_list"]), team_awards(after["award_list"])
            if set(old) != set(new) or any(new[key] < status for key, status in old.items()):
                raise ValueError(name + "宝箱进度回退，未继续操作")

        def claim(current):
            # Native many-people UI disables reward access outside the activity.
            if mode == "arenamany" and current["state"] == 0:
                return current
            for bid, status in team_awards(current["award_list"]).items():
                if status != 1:
                    continue
                fresh = state()
                same_cycle(current, fresh)
                if team_awards(fresh["award_list"])[bid] != 1:
                    raise ValueError(name + "可领奖励已变化，未发送领取")
                ack = session.request(claim_cmd, {"id": bid}, mutation=True)
                record = session.records[-1]
                if ack["code"] != 1 or ack["id"] != bid:
                    raise ValueError(name + "宝箱领取未获对应确认，未重发")
                after = state()
                same_cycle(fresh, after)
                if team_awards(after["award_list"])[bid] != 2:
                    raise ValueError(name + "宝箱领取后状态未确认，未重发")
                if mode == "arenamany" and team_awards(ack["award_list"]).get(bid) != 2:
                    raise ValueError(name + "宝箱回包与独立末态不一致")
                record["confirmed"] = True
                summary["claimed"].append(bid)
                current = after
                summary["after"] = deepcopy(current)
            return current

        current = state()
        summary["before"] = deepcopy(current)
        summary["after"] = deepcopy(current)
        summary["open"] = current["state"] == open_state
        if ps.get("dry_run", True):
            return outcome(True, name + "状态已查询，未报名、匹配、挑战或领奖", preview=True)
        current = claim(current)
        if not summary["open"]:
            label = ({0: "排行榜期", 1: "組隊期", 3: "上賽季排行", 4: "結算期"}
                     .get(current["state"], "未开放") if mode == "arenateam" else "未开放")
            summary["after"] = deepcopy(current)
            return outcome(True, name + "当前" + label + "，未挑战",
                           idle=not summary["claimed"])
        if maximum == 0:
            return outcome(True, name + "本轮挑战上限为零", idle=not summary["claimed"])

        own = (session.identity[0], session.identity[1])

        def team_detail(base):
            value = session.request(27221)
            if (value["tid"], value["srv_id"], value["is_sign"]) != (
                    base["tid"], base["srv_id"], base["is_sign"]):
                raise ValueError(name + "保存队伍与当前状态不匹配")
            members = value["arena_team_member"]
            if own not in team_members(members, required=True):
                raise ValueError(name + "保存队伍不含当前角色")
            if len(members) != 3 or any(not row["team_partner"] for row in members):
                raise ValueError(name + "需要三位已有出战阵容的队员，请先在游戏内组队布阵")
            return value

        for _ in range(maximum):
            session.check()
            if current["count"] == 0:
                break
            if mode == "arenateam" and not current["tid"]:
                return outcome(True, name + "尚未组队，请先在游戏内组队", idle=not summary["claimed"])
            if mode == "arenateam":
                saved = team_detail(current)
                if not current["is_sign"]:
                    if (saved["rid"], saved["sid"]) != own:
                        raise ValueError(name + "尚未报名，请由队长在游戏内报名")
                    ack = session.request(27240, mutation=True)
                    record = session.records[-1]
                    if ack["code"] != 1:
                        raise ValueError(name + "报名未确认，未重发")
                    after = state()
                    same_cycle(current, after)
                    if after["is_sign"] != 1 or after["count"] != current["count"]:
                        raise ValueError(name + "报名后状态未确认，未重发")
                    record["confirmed"], summary["signed"], current = True, True, after
                    saved = team_detail(current)
            busy = session.request(20030)
            if busy["is_in_combat"] != 0:
                raise ValueError(name + "已有战斗，未匹配或重复挑战")
            if mode == "arenateam":
                from pvp_modes import _pick_team

                def opponent():
                    rivals = session.request(27251)["rival_list"]
                    keys = set()
                    for row in rivals:
                        key = row["tid"], row["srv_id"]
                        if not key[0] or not key[1] or key in keys:
                            raise ValueError(name + "对手队伍无效或重复")
                        keys.add(key)
                        team_members(row["team_members"], required=True)
                    target, skipped = _pick_team(
                        [row for row in rivals if (row["tid"], row["srv_id"]) not in excluded], log)
                    summary["skippedOpponents"].extend(skipped)
                    return target

                target = opponent()
                if (target is None and ps.get("refresh_empty", False) and not refreshed
                        and (saved["rid"], saved["sid"]) == own):
                    refreshed = True
                    ack = session.request(27250, mutation=True)
                    record = session.records[-1]
                    if ack["code"] != 1:
                        raise ValueError(name + "刷新未确认，未重发")
                    target = opponent()
                    record["confirmed"] = True
                if target is None:
                    raise ValueError(name + "无允许挑战的对手，保留次数")
                values = {"tid": target["tid"], "srv_id": target["srv_id"], "is_auto": 1}
            else:
                # 29016 creates a match; it is deliberately absent from READS.
                summary["matched"] += 1
                match = session.request(29016, mutation=True)
                match_record = session.records[-1]
                if match["code"] != 1 or match["is_enter"] not in (0, 1):
                    raise ValueError(name + "匹配未确认，未重新匹配或挑战")
                atk = team_members(match["atk_team_members"], required=True)
                dfn = team_members(match["def_team_members"], required=True)
                if (own not in atk or atk & dfn or len(atk) != 3 or len(dfn) != 3
                        or match["end_time"] <= session.reader.client.now()):
                    raise ValueError(name + "匹配队伍或有效时间未确认")
                from pvp_modes import team_is_friend
                protected, hits = team_is_friend(match["def_team_members"], log, tag=name)
                if protected:
                    summary["skippedOpponents"].extend(hits)
                    raise ValueError(name + "敌方包含白名单角色，保留匹配供手动处理，未挑战")
                match_record["confirmed"] = True
                values = {"pos_info": [{"rid": row["rid"], "sid": row["sid"], "pos": row["pos"]}
                                       for row in match["atk_team_members"]]}
            fresh = state()
            same_cycle(current, fresh)
            if fresh["count"] != current["count"]:
                raise ValueError(name + "挑战前次数已变化，未继续挑战")
            if mode == "arenateam":
                if team_detail(fresh) != saved:
                    raise ValueError(name + "已保存阵容变化，未挑战")
            elif match["end_time"] <= session.reader.client.now():
                raise ValueError(name + "匹配已过期，未挑战")
            if session.request(20030)["is_in_combat"] != 0:
                raise ValueError(name + "已有战斗，未重复挑战")
            if mode == "arenamany" and match["is_enter"] == 0:
                record = {"cmd": 29018, "vals": {}, "attempted": True, "confirmed": False}
                session.records.append(record)
                # Native handle29018 is empty; no fabricated success response.
                session.reader.send(29018, {}, secs=0)
                session.check()
                if match["end_time"] <= session.reader.client.now():
                    raise ValueError(name + "确认对手后匹配已过期，未挑战")
            cursor = len(session.reader.client.frames)
            summary["attempted"] += 1
            ack = session.request(fight_cmd, values, mutation=True)
            record = session.records[-1]
            if ack["code"] != 1:
                raise ValueError(name + "挑战未获确认，未重发")
            settled = session.reader.call(
                session.bot.fight, {settle_cmd}, after=cursor, combat_type=combat_type,
                deadline=90, idle_timeout=20, tag=name, stop=session.interrupted)
            session.check()
            validate_fields(session.codec.recv[str(settle_cmd)], settled)
            window = session.reader.client.frames[cursor:]
            if not any(code == settle_cmd and (body if isinstance(body, dict)
                    else session.codec.decode(code, body)) == settled for code, body in window):
                raise ValueError(name + "结算不属于当前挑战窗口")
            if settled["result"] not in (0, 1, 2) or settled["win_count"] + settled["lose_count"] not in (2, 3):
                raise ValueError(name + "整场胜负局数未确认")
            if mode == "arenateam":
                if (team_members(settled["a_team_members"], required=True) != team_members(saved["arena_team_member"])
                        or team_members(settled["b_team_members"], required=True) != team_members(target["team_members"])
                        or settled["a_team_name"] != current["team_name"]
                        or settled["b_team_name"] != target["team_name"]):
                    raise ValueError(name + "结算双方队伍不匹配")
            after = state()
            same_cycle(fresh, after)
            if (after["count"] != fresh["count"] - 1 or mode == "arenateam"
                    and (after["do_count"] != fresh["do_count"] + 1
                         or after["score"] != settled["a_new_score"]
                         or after["rank"] != settled["a_new_rank"])):
                raise ValueError(name + "挑战后次数或整场进度未独立确认，未重发")
            if session.request(20030)["is_in_combat"] != 0:
                raise ValueError(name + "整场结算后仍未确认空闲，未继续挑战")
            record["confirmed"] = True
            summary["fights"] += 1
            summary["settlements"].append(deepcopy(settled))
            current = claim(after)
            summary["after"] = deepcopy(current)
        return outcome(True, f"{name}已确认 {summary['fights']} 场、领取 {len(summary['claimed'])} 个宝箱",
                       idle=not (summary["fights"] or summary["claimed"] or summary["signed"]))
    except Exception as error:
        return outcome(False, name + "：" + _error(error))


class Session(_PinnedClaimSession):
    def __init__(self, reader, stop=None):
        super().__init__(reader, stop, "競技")
        self.codec = self.reader.client.codec
        self.day = int(self.reader.client.now() + 28800) // 86400

    def check(self):
        super().check()
        if int(self.reader.client.now() + 28800) // 86400 != self.day:
            raise ValueError("競技操作已跨日，未混用前后状态")

    def request(self, command, values=None, *, mutation=False, secs=6, retry_read=True):
        values = {} if values is None else values
        if not mutation and command not in READS:
            raise ValueError("不是已确认的競技只读协议")
        validate_fields(self.codec.send[str(command)], values)
        for attempt in range(1 if mutation or not retry_read else 2):
            self.check()
            record = {"cmd": command, "vals": deepcopy(values), "reply": None,
                      "confirmed": False}
            if mutation:
                record["attempted"] = True
            elif attempt:
                record["missingReadRetry"] = True
            self.records.append(record)
            reply = self.reader.send(command, values, secs=secs)
            record["reply"] = reply
            self.check()
            if reply is not None:
                break
        validate_fields(self.codec.recv[str(command)], reply)
        self.records[-1].update(confirmed=not mutation, observedAt=self.reader.client.now())
        if mutation:
            self.records[-1]["attempted"] = True
        return reply

    def interrupted(self):
        self.check()
        return False


def _options(params, keys):
    ps = {} if params is None else params
    if not isinstance(ps, dict) or any(type(ps.get(key, False)) is not bool for key in keys):
        raise ValueError("競技开关必须为布尔值")
    return ps


def elite_formation(codec, value, kind, *, required=True):
    from formation_runtime import _team
    validate_fields(codec.recv["24920"], value)
    if value["type"] != kind:
        raise ValueError("精英賽保存阵容类型不匹配")
    teams, seen, partners = [], set(), set()
    for raw in value["formations"]:
        order = raw["order"]
        if order not in range(1, kind + 1) or order in seen:
            raise ValueError("精英賽保存队伍身份无效或重复")
        seen.add(order)
        team = _team(raw, order)
        for row in team["pos_info"]:
            if row["id"] in partners:
                raise ValueError("精英賽队伍重复使用伙伴")
            partners.add(row["id"])
        teams.append(team)
    if required and not any(team["order"] == 1 and team["pos_info"] for team in teams):
        raise ValueError("精英賽缺少已保存出战阵容，请先在游戏内布阵")
    return sorted(teams, key=lambda row: row["order"])


def run_elite(reader, params=None, log=None, stop=None):
    import elite_receipts
    if not isinstance(params, dict) or params.get("dry_run", True) is not False:
        return _run_elite(reader, params, log, stop)
    try:
        with elite_receipts.exclusive(reader.bot.role) as folder:
            return _run_elite(reader, params, log, stop, folder)
    except Exception as error:
        return TaskResult(False, 0, "序列段位未完成：" + _error(error))


def _run_elite(reader, params=None, log=None, stop=None, folder=None):
    """Use existing free attempts; acceptance alone never counts as settlement."""
    log = log or (lambda _: None)
    summary = {"kind": "elite-battles", "attempted": 0, "matched": 0, "fights": 0,
               "wins": 0, "bought": 0, "settlements": [], "skippedOpponents": []}
    records = [summary]
    session = None

    def outcome(ok, detail, idle=False, skipped=False):
        return TaskResult(ok, summary["fights"], detail,
                          records + (session.records if session else []), idle=idle, skipped=skipped)

    try:
        ps = _options(params, ("dry_run", "buy"))
        maximum = ps.get("times", 3)
        if type(maximum) is not int or not 0 <= maximum <= 20 or ps.get("buy", False):
            raise ValueError("精英賽本轮只用现有次数，挑战上限须为0至20；不自动购买")
        if maximum == 0:
            return outcome(True, "精英賽本轮上限为零，未挑战", idle=True)
        session = Session(reader, stop)

        def base():
            from daily_rewards_runtime import elite_rank_state
            return elite_rank_state(session.codec, session.request(24900))

        def opened():
            value = session.request(24905)
            if value["state"] not in (0, 1):
                raise ValueError("精英賽开放状态未知")
            return value["state"] == 1

        def same_cycle(before, after, decrement=0):
            pinned = ("period", "start_time", "end_time", "day_buy_count",
                      "day_max_buy_count", "rmb_status")
            if (any(before[key] != after[key] for key in pinned)
                    or after["day_combat_count"] != before["day_combat_count"] - decrement):
                raise ValueError("精英賽周期或挑战次数变化未确认")

        current = base()
        summary["before"] = deepcopy(current)
        if folder is not None:
            import elite_receipts
            from unattended_runtime import atomic_json
            existing = elite_receipts.pending(folder, session.bot.role)
            if existing:
                path, receipt = existing
                match = session.request(24901)
                target = receipt.get("target")
                if target is None and len(match["rand_list"]) == 1:
                    found = match["rand_list"][0]
                    receipt["target"] = {key: found[key] for key in ("rid", "srv_id", "name")}
                    atomic_json(path, receipt)
                    target = receipt["target"]
                log_reply = session.request(24930, {"type": 1})
                now = session.reader.client.now()
                role = session.bot.role
                rows = [row for row in log_reply["arena_elite_log"]
                        if target and (row["rid"], row["srv_id"]) == (role["rid"], role["srv_id"])
                        and (row["def_rid"], row["def_srv_id"], row["def_name"])
                            == (target["rid"], target["srv_id"], target["name"])
                        and row["combat_type"] == receipt["combatType"] and row["ret"] in (1, 2)
                        and receipt["started"] <= row["time"] <= now]
                if (len(rows) != 1 or log_reply["type"] != 1
                        or match["is_match"] != 0 or match["rand_list"]
                        or session.request(20030)["is_in_combat"] != 0
                        or (current["period"], current["start_time"], current["end_time"])
                           != (receipt["period"], receipt["startTime"], receipt["endTime"])):
                    raise ValueError("上一场序列段位尚未通过战报核实，未重新匹配或挑战")
                receipt.update(status="finished", recoveredLog=rows[0], recoveredAt=now)
                atomic_json(path, receipt)
                summary["recovered"] = deepcopy(rows[0])
                return outcome(True, "上一场序列段位已由战报核实，本次未重复匹配或挑战", idle=True)
        if not opened():
            return outcome(True, "精英賽当前未开战", idle=True)
        kind = 2 if current["state"] == 3 and current["is_king"] == 1 else 1
        combat_type = 24 if kind == 2 else 23
        summary["combatType"] = combat_type
        saved_team = elite_formation(
            session.codec, session.request(24920, {"type": kind}), kind, required=False)
        summary["formation"] = deepcopy(saved_team)
        summary["formationConfigured"] = any(team["order"] == 1 and team["pos_info"] for team in saved_team)
        if ps.get("dry_run", True):
            return outcome(True, "精英賽状态已查询，未匹配或挑战" + (
                "" if summary["formationConfigured"] else "；需先在游戏内布阵"), skipped=True)
        if not summary["formationConfigured"]:
            raise ValueError("精英賽缺少已保存出战阵容，请先在游戏内布阵")
        import whitelist
        owned = whitelist.owned_roles()
        settled_matches = set()
        for _ in range(maximum):
            pending_record = None
            session.check()
            if current["period"] == 0:
                raise ValueError("精英賽赛季未确认，未挑战")
            busy = session.request(20030)
            if busy["is_in_combat"] != 0:
                raise ValueError("已有战斗，未匹配或重复挑战")
            enemy = session.request(24901)
            if enemy["day_combat_count"] != current["day_combat_count"] or enemy["is_match"] not in (0, 1):
                raise ValueError("精英賽匹配状态或次数不一致")
            matching = enemy["is_match"] == 1 or not enemy["rand_list"]
            if matching:
                record = None
                if enemy["is_match"] == 0:
                    if current["day_combat_count"] == 0:
                        return outcome(True, "精英賽现有匹配次数已用完，未购买", idle=not summary["fights"])
                    if enemy["match_cd_time"] > session.reader.client.now():
                        return outcome(True, "精英賽匹配仍在冷却，留待下次", idle=not summary["fights"])
                    # Native 24902 has no reply; never resend an in-progress match.
                    if current["is_skip"] not in (0, 1):
                        raise ValueError("精英賽匹配阵容模式未知")
                    session.check()
                    summary["matched"] += 1
                    record = {"cmd": 24902, "vals": {"type": current["is_skip"]},
                              "attempted": True, "confirmed": False}
                    session.records.append(record)
                    pending_record = elite_receipts.reserve(
                        folder, session.bot.role, session.reader.client.now(), combat_type, current)
                    session.reader.send(24902, record["vals"], secs=0)
                    session.check()
                deadline = time.monotonic() + 20
                while time.monotonic() < deadline:
                    remaining = deadline - time.monotonic()
                    enemy = session.request(24901, secs=min(6, remaining), retry_read=False)
                    if (enemy["day_combat_count"] not in (
                            current["day_combat_count"], current["day_combat_count"] - 1)
                            or enemy["is_match"] not in (0, 1)):
                        raise ValueError("精英賽匹配后状态或次数不一致")
                    if enemy["is_match"] == 0 and enemy["rand_list"]:
                        break
                    end = min(deadline, time.monotonic() + .25)
                    while time.monotonic() < end:
                        session.check()
                        time.sleep(min(.05, max(0, end - time.monotonic())))
                if enemy["is_match"] != 0 or not enemy["rand_list"]:
                    raise ValueError("已请求匹配，对手暂未确认，未重复匹配或挑战")
                if record is not None:
                    record["confirmed"] = True
            pool = enemy["rand_list"]
            identities = [(row["rid"], row["srv_id"]) for row in pool]
            if (len(set(identities)) != len(pool)
                    or any(not rid or not srv for rid, srv in identities)
                    or any(not row["name"] for row in pool)):
                raise ValueError("精英賽对手身份无效或重复")
            if pending_record and len(pool) == 1:
                pending_record[1]["target"] = {key: pool[0][key] for key in ("rid", "srv_id", "name")}
                atomic_json(*pending_record)
            candidates = [row for row in pool if whitelist.is_owned_role(row, owned)]
            if candidates:
                target, skipped = candidates[0], []
            else:
                target, skipped = whitelist.pick_target(pool, log=log)
            summary["skippedOpponents"].extend(skipped)
            if target is None:
                return outcome(True, "精英賽对手在白名单内，未重匹配或挑战", idle=not summary["fights"])
            if len(pool) != 1:
                raise ValueError("精英賽当前匹配不唯一，未猜测挑战对象")
            match_identity = (target["rid"], target["srv_id"], target["end_time"],
                              enemy["to_combat_time"])
            if match_identity in settled_matches:
                return outcome(True, "精英賽本次匹配已结算，等待服务端更新对手")
            fresh = base()
            # Native rules charge an attempt when matching, not on the challenge.
            decrement = current["day_combat_count"] - enemy["day_combat_count"]
            if decrement not in ((0, 1) if matching and record is None else (1,) if matching else (0,)):
                raise ValueError("精英賽匹配消耗次数未独立确认")
            same_cycle(current, fresh, decrement)
            if not opened():
                raise ValueError("精英賽已关闭，未挑战")
            if elite_formation(session.codec, session.request(24920, {"type": kind}), kind) != saved_team:
                raise ValueError("精英賽保存阵容已变化，未挑战")
            verify = session.request(24901)
            if verify != enemy:
                raise ValueError("精英賽匹配已变化，未挑战")
            busy = session.request(20030)
            if busy["is_in_combat"] != 0:
                raise ValueError("已有战斗，未重复挑战")
            cursor = len(session.reader.client.frames)
            if pending_record is None:
                pending_record = elite_receipts.reserve(
                    folder, session.bot.role, session.reader.client.now(), combat_type, current,
                    {key: target[key] for key in ("rid", "srv_id", "name")})
            summary["attempted"] += 1
            ack = session.request(24903, mutation=True)
            attempt = session.records[-1]
            if ack["code"] != 1:
                raise ValueError("精英賽挑战未获确认，未重发")
            # Keep the request's original frame window, including coalesced results.
            try:
                value = session.reader.call(
                    session.bot.fight, {24906}, after=cursor, combat_type=combat_type,
                    deadline=90, idle_timeout=20, tag="精英賽", stop=session.interrupted)
            finally:
                summary["battleFrames"] = [
                    {"cmd": code, "reply": deepcopy(raw if isinstance(raw, dict)
                        else session.codec.decode(code, raw))}
                    for code, raw in session.reader.client.frames[cursor:]
                    if code in {20000, 20013, 20020, 20027, 20002, 20004, 20006,
                                20001, 20028, 24903, 24906, 12741}]
            session.check()
            if value is None:
                raise ValueError("精英賽本场结算未确认，未重发挑战")
            validate_fields(session.codec.recv["24906"], value)
            if (value["combat_type"] != combat_type or value["result"] not in (0, 1, 2)
                    or value["target_role_name"] != target["name"]):
                raise ValueError("精英賽本场结算归属或结果未确认")
            after = base()
            same_cycle(fresh, after)
            if (after["lev"] != value["new_elite_lev"] or after["score"] != value["end_score"]
                    or session.request(20030)["is_in_combat"] != 0):
                raise ValueError("精英賽结算后段位、积分或空闲状态未确认")
            summary["settlements"].append(deepcopy(value))
            settled_matches.add(match_identity)
            attempt.update(confirmed=True, before=deepcopy(fresh), after=deepcopy(after),
                           settlement=deepcopy(value))
            pending_record[1].update(status="finished", settlement=deepcopy(value), after=deepcopy(after))
            atomic_json(*pending_record)
            summary["fights"] += 1
            summary["wins"] += int(value["result"] == 1)
            summary["after"] = deepcopy(after)
            current = after
            log("  精英賽：独立确认结算" + str(summary["fights"]) + "场")
        return outcome(True, f"精英賽确认结算{summary['fights']}场，获胜{summary['wins']}场")
    except Exception as error:
        return outcome(False, "精英賽未完成：" + _error(error))


def _challenge(key, session, log):
    if key == "arena":
        import arena_runtime
        value = arena_runtime.run_arena(
            session.reader, log, target_fights=1, max_fights=1, max_buy=0,
            daily_only=False, stop=session.interrupted)
        return TaskResult(value["ok"], value["completed"], value["msg"], [value], idle=value["idle"])
    if key == "elitematch":
        return run_elite(session.reader, {"times": 1, "dry_run": False}, log, session.interrupted)
    if key == "ladder":
        import cross_ladder
        value = cross_ladder.run_ladder(
            session.reader, session.bot, log, want=1, stop=session.interrupted)
        return TaskResult(value["ok"], value["fights"], value["msg"], [value], idle=value["idle"])
    import guildwar_runtime
    return guildwar_runtime.run_guildwar(
        session.reader, session.bot.role, {"fight": True, "claim_box": False, "max_fight": 1},
        log, session.interrupted)


def run_overview(reader, params=None, log=None, stop=None):
    log = log or (lambda _: None)
    summary = {"kind": "pvp-overview", "confirmedQueries": 0, "modes": [], "fights": 0}
    records, session = [summary], None
    try:
        ps = _options(params, ("fight", "dry_run"))
        if "show_rank" in ps and type(ps["show_rank"]) is not bool:
            raise ValueError("競技排行榜开关必须为布尔值")
        selected = ps.get("only", [])
        if (not isinstance(selected, list) or any(not isinstance(key, str) or key not in MODES for key in selected)
                or len(set(selected)) != len(selected)):
            raise ValueError("競技总览分类未知或重复")
        selected = selected or list(MODES)
        session = Session(reader, stop)
        execute = ps.get("fight", False) and not ps.get("dry_run", True)
        for key in selected:
            name, command, opponent, ranks, rank_type = MODES[key]
            row = {"key": key, "name": name, "queries": [], "available": True}
            summary["modes"].append(row)

            def query(code, values=None):
                value = session.request(code, values)
                summary["confirmedQueries"] += 1
                row["queries"].append(code)
                return value

            info = query(command)
            if key == "ladder":
                code = query(24312)["code"]
                if code not in (0, 1):
                    raise ValueError("跨服天梯开放状态未知")
                row["available"] = code == 1
            elif key == "elitematch":
                code = query(24905)["state"]
                if code not in (0, 1):
                    raise ValueError("精英賽开放状态未知")
                row["available"] = code == 1
            elif key == "guildwar":
                from guildwar_runtime import phase_snapshot
                phase_snapshot(info)
                row["available"] = info["flag"] == 1 and info["status"] in (3, 4, 5)
            if row["available"]:
                query(opponent)
                if ps.get("show_rank", True):
                    for rank in ranks:
                        values = {}
                        if key == "elitematch":
                            if info["period"] == 0 or rank == 24911 and info["zone_id"] < 0:
                                row.setdefault("unavailableRankQueries", []).append(rank)
                                continue
                            values = {"period": info["period"]}
                            if rank == 24911:
                                values.update(start_rank=1, end_rank=10, zone_id=info["zone_id"])
                        value = query(rank, values)
                        if key == "elitematch" and value["period"] != info["period"]:
                            raise ValueError("精英賽排行榜赛季不匹配")
                        if rank == 24911 and value["zone_id"] != info["zone_id"]:
                            raise ValueError("精英賽排行榜分区不匹配")
                    value = query(12900, {"type": rank_type, "start": 1, "num": 10,
                                          "is_cluster": int(key == "ladder")})
                    if (value["type"] != rank_type or value["start"] != 1 or value["num"] != 10
                            or value["is_cluster"] != int(key == "ladder")):
                        raise ValueError(name + "排行榜身份不匹配")
            log("  " + name + "：状态已查询" + ("" if row["available"] else "，当前未开放或未匹配"))
            if execute:
                result = _challenge(key, session, log)
                row["execution"] = {"ok": result.ok, "done": result.done,
                                    "detail": result.detail, "verification": result.replies}
                summary["fights"] += result.done
                if not result.ok:
                    raise ValueError(name + "：" + result.detail)
                session.check()
        return TaskResult(True, summary["fights"],
                          f"競技总览确认{summary['confirmedQueries']}个查询，结算{summary['fights']}场",
                          records + session.records)
    except Exception as error:
        return TaskResult(False, summary["fights"], "競技总览未完成：" + _error(error),
                          records + (session.records if session else []))
