"""Native-table-driven exploration with per-action authoritative confirmation."""

from copy import deepcopy
import json
from pathlib import Path
import time

from paths import res_path
from query_runtime import QueryReader


def load_rules():
    value = json.loads(Path(res_path("planes_cfg.json")).read_text(encoding="utf-8"))
    if (value.get("schema") != 1 or type(value.get("maxFloor")) is not int
            or not 1 <= value["maxFloor"] <= 10 or not value.get("events")
            or not value.get("buffs") or not value.get("orders")):
        raise ValueError("星際開拓原生配置缺失")
    return value


def uint(value, maximum=0xffffffff):
    if type(value) is not int or not 0 <= value <= maximum:
        raise ValueError("星際開拓状态数值无效")
    return value


def mapping(value):
    if not isinstance(value, dict) or any(
            not isinstance(key, str) or key.startswith("_") for key in value):
        raise ValueError("星際開拓回包缺失或损坏，未重发")
    return value


def map_state(value):
    value = mapping(value)
    for key in ("floor", "line", "index", "map_id"):
        uint(value.get(key))
    for key in ("is_can_reward", "is_reward"):
        uint(value.get(key), 1)
    rows, seen = value.get("tile_list"), set()
    if not isinstance(rows, list):
        raise ValueError("星際開拓格子列表缺失")
    for row in rows:
        mapping(row)
        for key in ("line", "index", "evt_id", "combat_power"):
            uint(row.get(key))
        for key in ("is_hide", "is_walk"):
            uint(row.get(key), 1)
        pos = row["line"], row["index"]
        if not all(pos) or pos in seen:
            raise ValueError("星際開拓格子重复或身份无效")
        seen.add(pos)
    if value["floor"] == 0:
        if rows or value["line"] or value["index"] or value["is_can_reward"] or value["is_reward"]:
            raise ValueError("星際開拓未进入状态相互矛盾")
    elif not rows or (value["line"], value["index"]) not in seen:
        raise ValueError("星際開拓当前位置未在完整地图中")
    return deepcopy(value)


def team_state(value, heroes=None):
    import formation_data as FD
    value = mapping(value)
    uint(value.get("formation_type"), 255)
    uint(value.get("hallows_id"))
    rows = value.get("pos_info")
    if not isinstance(rows, list):
        raise ValueError("星際開拓阵容列表缺失")
    if not rows:
        return deepcopy(value)
    config = FD.by_type(value["formation_type"])
    capacity = config.get("slots") if config else 0
    if capacity not in (5, 6) or len(rows) > capacity:
        raise ValueError("星際開拓保存阵容容量无效，未覆盖")
    seen, positions, bids = set(), set(), set()
    owned = {(row["flag"], row["partner_id"]): row for row in heroes or []}
    for row in rows:
        mapping(row)
        pos, pid, flag = uint(row.get("pos"), capacity), uint(row.get("id")), uint(row.get("flag"), 1)
        if not pos or not pid or pos in positions or (flag, pid) in seen:
            raise ValueError("星際開拓阵容位置或伙伴重复")
        seen.add((flag, pid))
        positions.add(pos)
        if heroes is not None:
            hero = owned.get((flag, pid))
            if not hero or hero["hp_per"] == 0 or hero["bid"] in bids:
                raise ValueError("星際開拓阵容有阵亡、未知或同种伙伴")
            bids.add(hero["bid"])
    return deepcopy(value)


def hero_state(value):
    rows, seen = mapping(value).get("partners"), set()
    if not isinstance(rows, list):
        raise ValueError("星際開拓伙伴背包缺失")
    for row in rows:
        mapping(row)
        for key in ("partner_id", "bid", "power"):
            uint(row.get(key))
        uint(row.get("hp_per"), 100)
        uint(row.get("flag"), 1)
        identity = row["flag"], row["partner_id"]
        if not row["partner_id"] or not row["bid"] or identity in seen:
            raise ValueError("星際開拓伙伴身份重复")
        seen.add(identity)
    return deepcopy(rows)


def reachable(current, tile):
    return (tile["line"] <= current["line"] or
            (tile["line"] == current["line"] + 1
             and abs(tile["index"] - current["index"]) == 1))


def party_strength(heroes, capacity=6):
    best = {}
    for hero in heroes:
        score = hero["power"] * hero["hp_per"]
        best[hero["bid"]] = max(best.get(hero["bid"], 0), score)
    return sum(sorted(best.values(), reverse=True)[:capacity])


def recovery_gain(config, heroes, capacity=6):
    """Compare power-weighted living HP, including a random native revival."""
    kind, ext = config["type"], config.get("ext")
    expected = "all_add_hp" if kind == 3 else "revive"
    if (not isinstance(ext, list) or len(ext) != 1 or not isinstance(ext[0], list)
            or len(ext[0]) != (2 if kind == 3 else 3) or ext[0][0] != expected
            or any(type(value) is not int or not 1 <= value <= 100 for value in ext[0][1:])):
        raise ValueError("星際開拓回复事件的原生效果未确认")
    before = party_strength(heroes, capacity)
    if kind == 3:
        after = [dict(hero, hp_per=min(100, hero["hp_per"] + ext[0][1]))
                 if hero["hp_per"] else hero for hero in heroes]
        return party_strength(after, capacity) - before
    dead = [index for index, hero in enumerate(heroes) if not hero["hp_per"]]
    if dead:
        choices, hp = dead, ext[0][1]
    else:
        minimum = min((hero["hp_per"] for hero in heroes), default=100)
        choices, hp = [index for index, hero in enumerate(heroes) if hero["hp_per"] == minimum], ext[0][2]
    gains = []
    for index in choices:
        after = list(heroes)
        after[index] = dict(heroes[index], hp_per=hp)
        gains.append(party_strength(after, capacity) - before)
    return sum(gains) / len(gains) if gains else 0


def choose_tile(current, rules, *, fight=True, heroes=None, capacity=6):
    events = rules["events"]
    candidates = []
    for tile in current["tile_list"]:
        if tile["is_hide"] != 0 or not reachable(current, tile):
            continue
        config = events.get(str(tile["evt_id"]))
        if config is None:
            raise ValueError("星際開拓出现未知事件，未猜测协议")
        kind = config["type"]
        if kind == 0:
            continue
        if not fight and kind in (1, 2):
            continue
        if kind not in (1, 2, 3, 4, 5, 6, 7):
            raise ValueError("星際開拓事件类型未实现")
        # An uncollected relic blocks forward progress, including at our position.
        gain = recovery_gain(config, heroes, capacity) if heroes is not None and kind in (3, 4) else 0
        rank = (0 if kind == 6 else 1 if gain > 0 else
                1 if tile["line"] <= current["line"] and kind not in (1, 2) else
                2 if kind in (1, 2) else 3 if kind in (3, 4) else 4)
        candidates.append((rank, -gain, -tile["line"], tile["combat_power"], tile["index"], tile))
    return min(candidates, key=lambda item: item[:-1])[-1] if candidates else None


class Session:
    def __init__(self, reader, stop, out):
        self.reader = QueryReader(reader, stop)
        self.client = self.reader.cli
        self.role = deepcopy(getattr(self.reader.bot, "role", None))
        self.out = out
        self.out["attemptedCommands"] = []
        self.out["actions"] = []
        self.rules = load_rules()
        self.cycle = None

    def check(self):
        self.reader.check()
        if (getattr(self.client, "_transport_err", None)
                or getattr(self.reader.bot, "role", None) != self.role):
            raise RuntimeError("星際開拓连接或角色已变化，未继续操作")

    def validate(self, command, value):
        from query_runtime import validate_fields
        value = mapping(value)
        validate_fields(self.client.codec.recv[str(command)], value)
        return value

    def query(self, command, body=None, *, write=False):
        self.check()
        action = {"command": command, "request": deepcopy(body or {}), "confirmed": False}
        if write:
            self.out["attemptedCommands"].append(command)
            self.out["actions"].append(action)
        value = self.reader.send(command, body or {}, secs=6)
        self.check()
        action["reply"] = deepcopy(value)
        value = self.validate(command, value)
        if write:
            field = "code" if command == 28600 else "flag"
            if type(value.get(field)) is not int or value[field] != 1:
                raise RuntimeError("星際開拓操作被拒绝：" + value.get("msg", "") + "；未重发")
            if command == 28600 and any(value[key] != body[key] for key in ("line", "index", "action")):
                raise RuntimeError("星際開拓操作应答身份不匹配，未重发")
        return value, action

    def snapshot(self):
        return map_state(self.query(28603)[0])

    def heroes(self):
        rows = hero_state(self.query(28613)[0])
        if not rows:
            raise ValueError("星際開拓伙伴列表为空，未当作全员阵亡")
        return rows

    def capacity(self):
        import formation_data as FD
        saved = team_state(self.query(28612)[0])
        config = FD.by_type(saved["formation_type"] or 11)
        if not config:
            raise ValueError("星際開拓阵法容量未确认")
        return config["slots"]

    def confirm_exhausted(self, current, heroes):
        if any(hero["hp_per"] for hero in heroes):
            return False
        if self.query(20030)[0]["is_in_combat"] != 0 or self.snapshot() != current:
            raise RuntimeError("星際開拓全员阵亡状态或战斗锁尚未确认")
        if self.heroes() != heroes:
            raise RuntimeError("星際開拓阵亡伙伴状态已变化，未判本轮结束")
        self.cycle_check()
        self.out.update(exhausted=True, terminalVerified=True, terminalReason="all_fallen",
                        terminalHeroes=deepcopy(heroes))
        self.out.pop("pending", None)
        return True

    def cycle_check(self):
        value = self.query(28602)[0]
        now = self.client.now() if callable(getattr(self.client, "now", None)) else int(time.time())
        if not value["update_time"] or now >= value["update_time"] - 600:
            raise RuntimeError("星際開拓已进入重置前10分钟，未继续")
        if self.cycle is not None and value["update_time"] != self.cycle:
            raise RuntimeError("星際開拓周期已变化，未继续")
        self.cycle = value["update_time"]
        self.out["resetAt"] = self.cycle
        return value

    def frames(self, cursor, command, predicate=lambda _: True, timeout=20, playback=False,
               skip_playback=False):
        index, deadline = cursor, time.monotonic() + timeout
        hard_deadline = deadline + 100 if playback else deadline
        pending = set()
        skipped = False
        acknowledgements = {20027: 20001, 20020: 20001, 20013: 20028,
                            20002: 20019, 20004: 20005}
        while True:
            self.check()
            batch = self.client.frames[index:]
            index += len(batch)
            for code, raw in batch:
                if playback and code in set(acknowledgements) | {20001, 20028, 20062}:
                    self.check()
                    value = raw if isinstance(raw, dict) else self.client.codec.decode(code, raw)
                    self.validate(code, value)
                    if code in (20001, 20028, 20062):
                        if code in pending:
                            if value["code"] != 1:
                                raise RuntimeError("星際開拓战斗准备被拒绝，未重发")
                            pending.remove(code)
                    elif value["combat_type"] == 40:
                        deadline = min(hard_deadline, time.monotonic() + timeout)
                        reply = acknowledgements[code]
                        if skip_playback and code == 20002 and not skipped:
                            reply, skipped = 20062, True
                        self.out.setdefault("battleTrace", []).append(
                            {"command": code, "reply": deepcopy(value), "sent": reply})
                        self.client.send(reply, {})
                        self.check()
                        if reply in (20001, 20028, 20062):
                            pending.add(reply)
                    continue
                if code != command:
                    continue
                value = raw if isinstance(raw, dict) else self.client.codec.decode(code, raw)
                self.validate(code, value)
                if predicate(value):
                    if pending:
                        raise RuntimeError("星際開拓战斗准备应答缺失，结算未确认")
                    return value
            if len(self.client.frames) > index:
                continue
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise RuntimeError("星際開拓本次推送未确认，未重发")
            self.client.pump(seconds=min(0.3, remaining), until=lambda code: code == command)

    def ensure_team(self):
        saved = team_state(self.query(28612)[0])
        heroes = self.heroes()
        import formation_data as FD
        ft = saved["formation_type"] or 11
        config = FD.by_type(ft)
        if not config:
            raise ValueError("星際開拓空阵容阵法无效")
        owned = {(hero["flag"], hero["partner_id"]): hero for hero in heroes}
        chosen, seen = [], set()
        for row in saved["pos_info"]:
            hero = owned.get((row["flag"], row["id"]))
            if hero is None or hero["bid"] in seen:
                raise ValueError("星際開拓保存队伍含未知或同种伙伴，未覆盖")
            seen.add(hero["bid"])
            if hero["hp_per"]:
                chosen.append(deepcopy(row))
        if len(chosen) == config["slots"]:
            return team_state(saved, heroes)
        seen = {owned[(row["flag"], row["id"])]["bid"] for row in chosen}
        positions = {row["pos"] for row in chosen}
        for hero in sorted(heroes, key=lambda row: -row["power"]):
            if hero["hp_per"] and hero["power"] and hero["bid"] not in seen:
                seen.add(hero["bid"])
                pos = next(number for number in range(1, config["slots"] + 1) if number not in positions)
                positions.add(pos)
                chosen.append({"pos": pos, "id": hero["partner_id"], "flag": hero["flag"]})
                if len(chosen) == config["slots"]:
                    break
        if not chosen:
            raise ValueError("星際開拓没有存活伙伴，未消耗复活道具")
        chosen.sort(key=lambda row: row["pos"])
        if team_state(self.query(28612)[0]) != saved:
            raise RuntimeError("星際開拓保存阵容已变化，未覆盖")
        target = dict(saved, formation_type=ft, pos_info=chosen)
        team_state(target, heroes)
        _, action = self.query(28611, target, write=True)
        after = team_state(self.query(28612)[0], heroes)
        if (after["formation_type"] != target["formation_type"]
                or after["hallows_id"] != target["hallows_id"]
                or sorted(after["pos_info"], key=lambda row: row["pos"]) != chosen):
            raise RuntimeError("星際開拓保存阵容未独立确认，未重发")
        action["confirmed"] = True
        return after

    def claim_order(self):
        before = self.query(28616)[0]
        tiers = self.rules["orders"].get(str(before["period"]))
        if tiers is None:
            # An unknown period with no unlocked tiers is not evidence to invent claims.
            if before["lev"] == 0 and not before["list"]:
                return
            raise ValueError("星際戰令周期未在原生配置中，未猜测档位")
        ids = [row["id"] for row in before["list"]]
        if len(ids) != len(set(ids)) or any(str(key) not in tiers for key in ids):
            raise ValueError("星際戰令档位重复或未知")
        states = {row["id"]: row for row in before["list"]}
        for row in states.values():
            uint(row["award_status"], 1)
            uint(row["rmb_award_status"], 1)
        eligible = {int(key) for key, score in tiers.items()
                    if int(key) <= before["lev"] and score <= before["win_count"]}
        wanted = {(key, field) for key in eligible for field in
                  (("award_status", "rmb_award_status") if before["rmb_status"] == 1
                   else ("award_status",)) if states.get(key, {}).get(field, 0) == 0}
        if not wanted:
            return
        _, action = self.query(28617, {"id": 0}, write=True)
        after = self.query(28616)[0]
        if any(after[key] != before[key] for key in
               ("period", "cur_day", "end_time", "lev", "rmb_status", "win_count")):
            raise RuntimeError("星際戰令领取期间身份变化，未确认")
        new = {row["id"]: row for row in after["list"]}
        if len(new) != len(after["list"]) or any(str(key) not in tiers for key in new):
            raise ValueError("星際戰令领取后档位无效")
        for key in set(states) | set(new) | eligible:
            for field in ("award_status", "rmb_award_status"):
                expected = 1 if (key, field) in wanted else states.get(key, {}).get(field, 0)
                if new.get(key, {}).get(field, 0) != expected:
                    raise RuntimeError("星際戰令已受理但独立领取状态未确认")
        action["confirmed"] = True
        self.out["orderRewards"] += len(wanted)

    def tile_action(self, current, tile, options, heroes=None):
        floor, line, index = current["floor"], tile["line"], tile["index"]
        original_position = current["line"], current["index"]
        kind = self.rules["events"][str(tile["evt_id"])]["type"]
        before_heroes = heroes if heroes is not None else self.heroes() if kind in (1, 2, 3, 4) else None
        ext, result = [], None
        identity = lambda data: data.get("floor") == floor and (
            data.get("line"), data.get("index")) == (line, index)
        if kind in (1, 2):
            team = self.ensure_team()
            ext = [{"type": 1, "val1": team["formation_type"], "val2": 0},
                   {"type": 2, "val1": team["hallows_id"], "val2": 0}]
            ext.extend({"type": 4 if row["flag"] == 1 else 3,
                        "val1": row["pos"], "val2": row["id"]} for row in team["pos_info"])
            if options["skip_fight"]:
                ext.append({"type": 10, "val1": 0, "val2": 0})
        if kind in (5, 6, 7):
            cursor = len(self.client.frames)
            _, request = self.query(28600, {"line": line, "index": index, "action": 0, "ext_list": []}, write=True)
            request["informational"] = True
            if kind == 6:
                offer = self.frames(cursor, 28614, identity)
                choices = [row["val1"] for row in offer["ext_list"] if row["type"] == 1]
                if not choices or len(choices) != len(set(choices)) or any(
                        str(key) not in self.rules["buffs"] for key in choices):
                    raise ValueError("星際開拓本次遗物候选无效")
                selected = max(choices, key=lambda key: (
                    self.rules["buffs"][str(key)]["quality"],
                    not self.rules["buffs"][str(key)]["range"], -key))
                ext = [{"type": 5, "val1": selected, "val2": 0}]
            elif kind == 7:
                matches = lambda data: (data.get("line"), data.get("index")) == (line, index)
                offer = self.frames(cursor, 28621, matches)
                uint(offer["is_select"], 1)
                if offer["is_select"] == 0:
                    if self.snapshot() != current:
                        raise RuntimeError("星際開拓前往商人前地图已变化，未继续")
                    self.cycle_check()
                    cursor = len(self.client.frames)
                    _, enter = self.query(28600, {
                        "line": line, "index": index, "action": 1,
                        "ext_list": [{"type": 6, "val1": 0, "val2": 0}]}, write=True)
                    self.frames(cursor, 28621, lambda data: matches(data) and data["is_select"] == 1)
                    current = self.snapshot()
                    selected_tile = next((row for row in current["tile_list"] if (
                        row["line"], row["index"]) == (line, index)), None)
                    if (current["floor"] != floor or not selected_tile
                            or selected_tile["is_hide"] != 0
                            or selected_tile["evt_id"] != tile["evt_id"]):
                        raise RuntimeError("星際開拓选中商人后格子身份变化，未放弃或购买")
                    cursor = len(self.client.frames)
                    self.query(28600, {
                        "line": line, "index": index, "action": 0, "ext_list": []}, write=True)
                    self.frames(cursor, 28621, lambda data: matches(data) and data["is_select"] == 1)
                    enter["confirmed"], enter["after"] = True, current
                    self.out["after"] = current
                ext = [{"type": 8, "val1": 0, "val2": 0}]
            else:
                offer = self.frames(cursor, 28622, lambda data: (data.get("line"), data.get("index")) == (line, index))
                rows = offer["planes_load_partner"]
                if not rows:
                    raise RuntimeError("星際開拓没有可选僱傭伙伴，未猜测")
                selected = max(rows, key=lambda row: row["power"])
                ext = [{"type": 9, "val1": selected["pos"], "val2": 0}]
            request["confirmed"] = True
        before = self.snapshot()
        if before != current:
            raise RuntimeError("星際開拓规划期间地图已变化，未使用旧目标")
        self.cycle_check()
        if kind in (1, 2):
            idle = self.query(20030)[0]
            if uint(idle["is_in_combat"], 1) != 0:
                raise RuntimeError("已有战斗未结束，未启动星際開拓挑战")
        cursor = len(self.client.frames)
        _, action = self.query(28600, {
            "line": line, "index": index, "action": 1, "ext_list": ext}, write=True)
        if kind in (1, 2):
            result = self.frames(cursor, 28608, lambda data: (
                data["line"], data["index"]) == (line, index), playback=not options["skip_fight"],
                skip_playback=options.get("skip_playback", False))
            action["settlement"] = result
            if result["result"] not in (1, 2):
                raise RuntimeError("星際開拓战斗结果未知，未重发")
        after = self.snapshot()
        new = next((row for row in after["tile_list"] if (
            row["line"], row["index"]) == (line, index)), None)
        lost = kind in (1, 2) and result["result"] == 2
        expected = tile["evt_id"] if lost else self.rules["events"][str(tile["evt_id"])]["exchange_id"]
        if after["floor"] != floor or not new or new["evt_id"] != expected:
            raise RuntimeError("星際開拓事件变化未独立确认，未重发")
        if kind not in (1, 2) and (after["line"], after["index"]) != (line, index):
            raise RuntimeError("星際開拓位置变化未独立确认")
        if expected == tile["evt_id"] and not lost:
            raise RuntimeError("星際開拓没有确认进展，未循环重试")
        if kind in (1, 2, 3, 4):
            after_heroes = self.heroes()
            action.update(heroesBefore=deepcopy(before_heroes), heroesAfter=deepcopy(after_heroes))
            if kind in (3, 4):
                self.verify_recovery(kind, tile, before_heroes, after_heroes)
            elif lost:
                verify_loss_health(before_heroes, after_heroes, team)
                self.out["battles"] += 1
                self.out["losses"] += 1
                action.update(confirmed=True, after=after)
                self.confirm_exhausted(after, after_heroes)
                return after
        action["confirmed"], action["after"] = True, after
        self.out["moves"] += (after["line"], after["index"]) != original_position
        self.out["fights" if kind in (1, 2) else "relics" if kind == 6 else "events"] += 1
        if kind in (1, 2):
            self.out["battles"] += 1
        return after

    def verify_recovery(self, kind, tile, before, after):
        old = {(row["flag"], row["partner_id"]): row for row in before}
        new = {(row["flag"], row["partner_id"]): row for row in after}
        if old.keys() != new.keys() or any(
                {key: value for key, value in old[ident].items() if key != "hp_per"} !=
                {key: value for key, value in new[ident].items() if key != "hp_per"} for ident in old):
            raise RuntimeError("星際開拓回复后伙伴身份变化，未确认事件")
        ext = self.rules["events"][str(tile["evt_id"])]["ext"][0]
        if kind == 3:
            if any(abs(new[key]["hp_per"] - (min(100, row["hp_per"] + ext[1])
                       if row["hp_per"] else 0)) > (1 if row["hp_per"] else 0)
                   for key, row in old.items()):
                raise RuntimeError("星際開拓回復泉水的生命回复未确认")
        else:
            changed = [key for key in old if old[key]["hp_per"] != new[key]["hp_per"]]
            dead = [key for key in old if not old[key]["hp_per"]]
            minimum = min(row["hp_per"] for row in before)
            eligible = dead or [key for key in old if old[key]["hp_per"] == minimum]
            expected = ext[1] if dead else ext[2]
            if (not changed and (dead or minimum < expected)
                    or changed and (len(changed) != 1 or changed[0] not in eligible
                                    or abs(new[changed[0]]["hp_per"] - expected) > 1)):
                raise RuntimeError("星際開拓七星續命燈的复活或回复未确认")


def verify_loss_health(before, after, team):
    old = {(row["flag"], row["partner_id"]): row for row in before}
    new = {(row["flag"], row["partner_id"]): row for row in after}
    active = {(row["flag"], row["id"]) for row in team["pos_info"]}
    # A timed-out defeat can leave the surviving deployed partners healthier.
    if (old.keys() != new.keys() or not active or not active <= old.keys()
            or any({k: v for k, v in old[key].items() if k != "hp_per"} !=
                   {k: v for k, v in new[key].items() if k != "hp_per"} for key in old)
            or not any(new[key]["hp_per"] != old[key]["hp_per"] for key in active)
            or any(new[key]["hp_per"] != old[key]["hp_per"] for key in old if key not in active)
            or any(not old[key]["hp_per"] and new[key]["hp_per"] for key in old)):
        raise RuntimeError("星際開拓战败后的伙伴生命变化未确认，未重复挑战")


def run(reader, log=None, dry=False, max_floors=3, max_rounds=80, stop=None,
        options=None, out=None):
    log = log or (lambda _: None)
    out = out if out is not None else {"ok": False, "floors": 0, "moves": 0,
                                      "fights": 0, "relics": 0, "events": 0}
    out.setdefault("orderRewards", 0)
    out.setdefault("chests", 0)
    out.setdefault("battles", 0)
    out.setdefault("losses", 0)
    ps = dict(do_fight=True, skip_fight=True, claim_box=True, claim_order=True,
              next_floor=True, fail_limit=3)
    if options:
        ps.update(options)
    original_client = getattr(reader, "cli", None)
    no_socket = object()
    original_socket = getattr(original_client, "sock", no_socket)
    original_bot = getattr(reader, "bot", None)
    try:
        if type(dry) is not bool or any(type(ps[key]) is not bool for key in (
                "do_fight", "skip_fight", "claim_box", "claim_order", "next_floor")):
            raise ValueError("星際開拓开关必须是布尔值")
        if (type(max_floors) is not int or not 1 <= max_floors <= 3
                or type(max_rounds) is not int or not 1 <= max_rounds <= 500
                or type(ps["fail_limit"]) is not int or not 1 <= ps["fail_limit"] <= 20):
            raise ValueError("星際開拓操作预算无效")
        session = Session(reader, stop, out)
        session.cycle_check()
        current = out["before"] = session.snapshot()
        if dry:
            out.update(ok=True, preview=True, after=current, msg="只查询本轮地图，未进入、布阵或探索")
            return out
        if ps["claim_order"]:
            session.claim_order()
        if not current["floor"]:
            _, action = session.query(28601, write=True)
            current = session.snapshot()
            if current["floor"] != 1:
                raise RuntimeError("星際開拓进入受理但第一层未确认，未重发")
            action["confirmed"] = True
        entered = current["floor"]
        defeats = {}
        for _ in range(max_rounds):
            session.check()
            out["after"] = current
            if current["floor"] - entered >= max_floors:
                break
            if out.get("exhausted"):
                break
            final_reward = current["floor"] == session.rules["maxFloor"] and current["is_reward"] == 1
            heroes = None if final_reward else session.heroes()
            if (heroes is not None and ps["do_fight"] and not current["is_can_reward"]
                    and session.confirm_exhausted(current, heroes)):
                break
            health_tiles = [row for row in current["tile_list"] if not row["is_hide"]
                            and reachable(current, row)
                            and session.rules["events"].get(str(row["evt_id"]), {}).get("type") in (3, 4)]
            capacity = session.capacity() if heroes is not None and health_tiles else 6
            extra = choose_tile(current, session.rules, fight=False, heroes=heroes, capacity=capacity)
            if extra is not None and (
                    session.rules["events"][str(extra["evt_id"])]["type"] == 6
                    or current["is_can_reward"] == 1 and extra["line"] <= current["line"]):
                current = session.tile_action(current, extra, ps, heroes)
                out["after"] = current
                log(f"星際開拓 第{current['floor']}层交互已独立确认")
                continue
            if current["is_can_reward"] == 1 and current["is_reward"] == 0:
                if ps["claim_box"]:
                    session.cycle_check()
                    _, action = session.query(28605, {"floor": current["floor"]}, write=True)
                    after = session.snapshot()
                    if (after["floor"] != current["floor"] or after["is_reward"] != 1
                            or current["is_reward"] != 0):
                        raise RuntimeError("星際開拓层奖励未独立确认，未重发")
                    action["confirmed"] = True
                    out["chests"] += 1
                    current = after
                    out["after"] = current
                else:
                    out["pending"] = "通关宝箱未启用领取"
                    break
            if current["is_reward"] == 1:
                out["floors"] += 1
                if current["floor"] == session.rules["maxFloor"]:
                    out["allFinished"] = True
                    break
                if heroes is not None and ps["do_fight"] and session.confirm_exhausted(current, heroes):
                    break
                if not ps["next_floor"] or out["floors"] >= max_floors:
                    break
                session.cycle_check()
                target = current["floor"] + 1
                _, action = session.query(28604, {"floor": target, "difficulty": 1}, write=True)
                current = session.snapshot()
                if current["floor"] != target or current["is_reward"]:
                    raise RuntimeError("星際開拓下一层未独立确认，未重发")
                action["confirmed"] = True
                continue
            tile = choose_tile(current, session.rules, fight=ps["do_fight"], heroes=heroes, capacity=capacity)
            if tile is None:
                if ps["do_fight"]:
                    raise RuntimeError("星際開拓无可确认路线，不当作通关")
                out["pending"] = "自动战斗未启用，未推进怪物格"
                break
            target = (current["floor"], tile["line"], tile["index"])
            if defeats.get(target, 0) >= ps["fail_limit"]:
                out["pending"] = "星際開拓同一格达到连续战败上限，保留进度"
                break
            if tile in health_tiles:
                log("星際開拓选择%s，按主力战力加权生命估算回复收益 %.0f" % (
                    session.rules["events"][str(tile["evt_id"])]["name"],
                    recovery_gain(session.rules["events"][str(tile["evt_id"])], heroes, capacity)))
            losses = out["losses"]
            current = session.tile_action(current, tile, ps, heroes)
            if out["losses"] > losses:
                defeats[target] = defeats.get(target, 0) + 1
            else:
                defeats.pop(target, None)
            out["after"] = current
            log(f"星際開拓 第{current['floor']}层 ({current['line']},{current['index']})："
                f"已确认战斗{out['fights']}、遗物{out['relics']}")
        else:
            if not out.get("exhausted"):
                out["pending"] = "本次探索预算已用完，下次从新状态继续"
        if ps["claim_order"]:
            session.claim_order()
        session.check()
        out.update(ok=True, after=current, msg=(
            f"星際開拓获胜{out['fights']}场、战败{out['losses']}场、遗物{out['relics']}、通关宝箱{out['chests']}；"
            + ("本轮全部完成" if out.get("allFinished") else "全员阵亡，本轮结束"
               if out.get("exhausted") else out.get("pending", "已到本次层数上限"))))
    except Exception as error:
        cancelled = bool(stop and stop())
        changed = (getattr(reader, "cli", None) is not original_client
                   or getattr(original_client, "sock", no_socket) is not original_socket
                   or (original_bot is not None and getattr(original_bot, "cli", None) is not original_client))
        transport = (original_socket is None or getattr(original_client, "_transport_err", None)
                     or isinstance(error, OSError))
        out.update(ok=False, cancelled=cancelled,
                   halted="cancelled" if cancelled else "connection_changed" if changed else
                   "transport_error" if transport else "unconfirmed",
                   msg=str(error) if isinstance(error, (RuntimeError, ValueError)) else
                   type(error).__name__ + "：星際開拓未确认，未重发")
        log(out["msg"])
    return out
