"""Typed BOSS-secret state, bounded existing attempts and independently checked rewards."""

from copy import deepcopy
import json
from pathlib import Path

from daily_rewards_runtime import _PinnedClaimSession, _error, _options, _typed_reward_reply
from paths import res_path
from task_registry import TaskResult


def load_rules():
    value = json.loads(Path(res_path("bossrealm_cfg.json")).read_text(encoding="utf-8"))
    if (value.get("schema") != 1 or value.get("joinLevel") != 120 or value.get("freeCount") != 2
            or value.get("battleType") != 111 or set(value.get("realms", {})) != {"1", "2", "3"}):
        raise ValueError("BOSS秘境原生配置无效")
    days = []
    for key, row in value["realms"].items():
        if (row["id"] != int(key) or row["group"] != row["id"]
                or type(row["boss"]) is not int or not row["name"]
                or not isinstance(row["openDays"], list) or not row["openDays"]
                or any(type(day) is not int or not 1 <= day <= 7 for day in row["openDays"])
                or not row["killReward"] or any(
                    not isinstance(item, list) or len(item) != 2 or item[0] not in (1, 3)
                    or type(item[1]) is not int or item[1] <= 0 for item in row["killReward"])):
            raise ValueError("BOSS秘境身份、开放日期或奖励配置无效")
        days.extend(row["openDays"])
    if sorted(days) != list(range(1, 8)):
        raise ValueError("BOSS秘境原生开放日期重叠或缺失")
    return value


def state(codec, reply, rules=None):
    rules = rules or load_rules()
    value = deepcopy(_typed_reward_reply(codec, 31000, reply))
    if (not 1 <= value["day"] <= 7 or value["num"] > rules["freeCount"] or value["buy_num"] > 2
            or len(value["list"]) != 3 or {row["id"] for row in value["list"]} != {1, 2, 3}):
        raise ValueError("BOSS秘境日期、次数或秘境列表未确认")
    for row in value["list"]:
        rule = rules["realms"][str(row["id"])]
        if (row["group"] != rule["group"] or row["boss_id"] != rule["boss"]
                or not row["max_hp"] or row["hp"] > row["max_hp"] or row["status"] not in (1, 2, 3)
                or row["status"] in (2, 3) and row["hp"] != 0):
            raise ValueError("BOSS秘境领主身份、生命或领奖状态无效")
    value["list"].sort(key=lambda row: row["id"])
    return value


def same_state(before, after, elapsed=0):
    """Native endtime is remaining seconds; no renewal or arbitrary countdown jump."""
    expected = deepcopy(before)
    if len(before["list"]) != len(after["list"]):
        return False
    for old, new in zip(expected["list"], after["list"]):
        if old["id"] != new["id"] or not 0 <= old["endtime"] - new["endtime"] <= max(0, elapsed) + 3:
            return False
        old["endtime"] = new["endtime"]
    return expected == after


def ready_claims(value):
    return [row["id"] for row in value["list"]
            if row["status"] == 2 and row["hp"] == 0 and row["endtime"] > 0]


def fight_target(value, rules, wanted=0):
    return next((row for row in value["list"] if (not wanted or row["id"] == wanted)
                 and value["day"] in rules["realms"][str(row["id"])]["openDays"]
                 and row["endtime"] > 0 and row["hp"] > 0 and row["status"] == 1), None)


class Session(_PinnedClaimSession):
    def __init__(self, reader, stop=None):
        super().__init__(reader, stop, "BOSS秘境")
        self.codec = self.reader.client.codec
        self.day = int(self.reader.client.now() + 28800) // 86400
        self.started = self.reader.client.now()

    def check(self):
        super().check()
        if int(self.reader.client.now() + 28800) // 86400 != self.day:
            raise RuntimeError("BOSS秘境已跨日，未继续操作")

    def request(self, command, values=None):
        if command not in (31000, 31001, 31004, 11211, 20030):
            raise ValueError("BOSS秘境不购买次数、不保存阵容、不发送推送协议")
        reply = self.query(command, values)
        _typed_reward_reply(self.codec, command, reply)
        return reply

    def assets(self):
        from nvshen_bot import valid_asset_snapshot
        self.check()
        value = self.reader.assets(refresh=True, secs=6)
        self.check()
        if not valid_asset_snapshot(value) or not {"gold", "red_gold", "coin", "lev"} <= set(value):
            raise ValueError("BOSS秘境资产未确认")
        return value

    def interrupted(self):
        self.check()
        return False


def run_bossrealm(reader, params=None, log=None, stop=None):
    summary = {"kind": "bossrealm", "fights": 0, "claims": 0, "damage": 0, "attempted": []}
    session, log = None, log or (lambda _: None)

    def result(ok, detail, preview=False):
        count = summary["fights"] + summary["claims"]
        return TaskResult(ok, count, detail, [summary] + (session.records if session else []),
                          skipped=preview, idle=ok and count == 0 and not preview)

    try:
        ps = _options(params, ("dry_run", "challenge", "claim"))
        maximum, wanted = ps.get("max_fights", 2), ps.get("realm", 0)
        if (type(maximum) is not int or not 0 <= maximum <= 2
                or type(wanted) is not int or wanted not in (0, 1, 2, 3)):
            raise ValueError("BOSS秘境挑战次数或秘境选择无效")
        rules, session = load_rules(), Session(reader, stop)

        def info():
            return state(session.codec, session.request(31000), rules)

        current = info()
        summary.update(before=deepcopy(current), after=deepcopy(current), readyClaims=ready_claims(current))
        target = fight_target(current, rules, wanted)
        summary["target"] = target["id"] if target else None
        if ps.get("dry_run", False):
            return result(True, f"BOSS秘境仅预览；剩余{current['num']}次、可领{len(ready_claims(current))}档，未挑战或领奖", True)

        def claim(value):
            if not ps.get("claim", True):
                return value
            for ident in ready_claims(value):
                money, start = session.assets(), session.reader.client.now()
                fresh = info()
                if not same_state(value, fresh, session.reader.client.now() - session.started) or ident not in ready_claims(fresh):
                    raise ValueError("BOSS秘境领奖资格已变化，未领取")
                summary["attempted"].append({"cmd": 31004, "id": ident})
                ack = session.request(31004, {"id": ident})
                record = session.records[-1]
                if ack["code"] != 1:
                    raise ValueError("BOSS秘境领取被拒绝，未重发")
                after, received = info(), session.assets()
                expected = deepcopy(fresh)
                next(row for row in expected["list"] if row["id"] == ident)["status"] = 3
                rewards = dict(rules["realms"][str(ident)]["killReward"])
                if (not same_state(expected, after, session.reader.client.now() - session.started)
                        or received["gold"] < money["gold"] + rewards.get(3, 0)
                        or received["coin"] < money["coin"] + rewards.get(1, 0)
                        or received["red_gold"] < money["red_gold"]):
                    raise ValueError("BOSS秘境已领状态或到账未独立确认，未重发")
                record.update(confirmed=True, before=fresh, after=after, assetsBefore=money, assetsAfter=received)
                summary["claims"] += 1
                value = after
                summary["after"] = deepcopy(value)
            return value

        current = claim(current)
        for _ in range(maximum if ps.get("challenge", True) else 0):
            target = fight_target(current, rules, wanted)
            if not current["num"] or target is None:
                break
            money = session.assets()
            if money["lev"] < rules["joinLevel"]:
                return result(True, "BOSS秘境未达到120级，未挑战")
            if session.request(20030)["is_in_combat"] != 0:
                raise ValueError("当前仍在战斗，未进入BOSS秘境")
            # The native form panel uses Drama (type0). Reuse it without a save.
            from formation_runtime import _team
            from panel_partner import fetch_partners
            saved = session.request(11211, {"type": 0})
            team = _team(saved)
            if saved["type"] != 0 or not team["pos_info"]:
                raise ValueError("BOSS秘境缺少现有剧情阵容，请先手动布阵")
            heroes = session.reader.call(fetch_partners, session.reader, log)
            owned, bids = {hero["partner_id"]: hero for hero in heroes}, set()
            for row in team["pos_info"]:
                hero = owned.get(row["id"])
                if hero is None or hero["bid"] in bids or hero["power"] <= 0:
                    raise ValueError("BOSS秘境现有阵容伙伴无效、未拥有或重复，未自动换阵")
                bids.add(hero["bid"])
            start = session.reader.client.now()
            fresh = info()
            if (not same_state(current, fresh, session.reader.client.now() - session.started)
                    or session.request(11211, {"type": 0}) != saved):
                raise ValueError("BOSS秘境出战前次数、领主或现有阵容已变化")
            cursor = len(session.reader.client.frames)
            summary["attempted"].append({"cmd": 31001, "id": target["group"]})
            ack = session.request(31001, {"id": target["group"]})
            record = session.records[-1]
            if ack["code"] != 1:
                raise ValueError("BOSS秘境挑战被拒绝，未重发")
            settled = session.reader.call(
                session.bot.fight, {31005}, after=cursor, combat_type=111, deadline=180,
                idle_timeout=20, stop=session.interrupted, tag="BOSS秘境")
            session.check()
            _typed_reward_reply(session.codec, 31005, settled)
            fresh_results = [raw if isinstance(raw, dict) else session.codec.decode(code, raw)
                             for code, raw in session.reader.client.frames[cursor:] if code == 31005]
            if settled not in fresh_results or settled["combat_type"] != 111 or settled["result"] not in (0, 1, 2):
                raise ValueError("BOSS秘境本次专用结算未确认，未重发")
            after, received = info(), session.assets()
            expected = deepcopy(fresh)
            expected["num"] -= 1
            changed = next(row for row in expected["list"] if row["id"] == target["id"])
            changed["hp"] = max(0, changed["hp"] - settled["all_dps"])
            changed["status"] = 2 if changed["hp"] == 0 else 1
            if (not same_state(expected, after, session.reader.client.now() - session.started)
                    or received["gold"] < money["gold"] or received["red_gold"] < money["red_gold"]
                    or session.request(20030)["is_in_combat"] != 0):
                raise ValueError("BOSS秘境挑战次数、伤害、生命或战斗结束未独立确认，未重发")
            record.update(confirmed=True, before=fresh, after=after, settlement=settled)
            summary["fights"] += 1
            summary["damage"] += settled["all_dps"]
            summary["after"] = deepcopy(after)
            current = claim(after)
        summary["remainingClaims"] = len(ready_claims(current))
        return result(True, f"BOSS秘境确认结算{summary['fights']}次、伤害{summary['damage']}、"
                           f"领奖{summary['claims']}档；剩余{current['num']}次，未买次数")
    except Exception as error:
        return result(False, "BOSS秘境未完成：" + _error(error))
