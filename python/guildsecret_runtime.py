"""Guild-secret participation and stage rewards on one authoritative cycle."""

from copy import deepcopy
import json
from pathlib import Path

from daily_rewards_runtime import _PinnedClaimSession, _error, _options, _typed_reward_reply
from paths import res_path
from task_registry import TaskResult


def load_rules():
    rules = json.loads(Path(res_path("guildsecret_cfg.json")).read_text(encoding="utf-8"))
    if (rules.get("schema") != 1 or rules.get("resetInterval") != 172800
            or rules.get("playerResetInterval") != 172800 or rules.get("freeCount") != 2
            or rules.get("buyCount") != 2 or not isinstance(rules.get("bosses"), dict)
            or len(rules["bosses"]) != 250):
        raise ValueError("公會秘境原生配置缺失或版本改变")
    for key, row in rules["bosses"].items():
        if (not isinstance(row, dict) or type(row.get("id")) is not int or key != str(row["id"])
                or type(row.get("pass")) is not int or not 1 <= row["pass"] <= 5
                or not isinstance(row.get("name"), str) or not row["name"]
                or not isinstance(row.get("difficulty"), str) or not row["difficulty"]
                or row.get("duration") != 86400 or row.get("activeCost") != 1500
                or not isinstance(row.get("rewards"), list) or len(row["rewards"]) != 3):
            raise ValueError("公會秘境领主身份或讨伐消耗配置无效")
        if {award.get("number") for award in row["rewards"]} != {1, 2, 3}:
            raise ValueError("公會秘境阶段档位无效")
        for award in row["rewards"]:
            if (award.get("id") != row["id"] or type(award.get("progress")) is not int
                    or award["progress"] not in (0, 300, 600)
                    or not isinstance(award.get("reward"), list) or not award["reward"]):
                raise ValueError("公會秘境阶段门槛或奖励无效")
            for item in award["reward"]:
                if (not isinstance(item, list) or len(item) != 2
                        or type(item[0]) is not int or item[0] not in (36, 10)
                        or type(item[1]) is not int or item[1] <= 0):
                    raise ValueError("公會秘境阶段奖励内容无效")
    return rules


def state(codec, reply, rules):
    value = deepcopy(_typed_reward_reply(codec, 26800, reply))
    if (value["count"] > rules["freeCount"] + rules["buyCount"] or value["last_buy_time"] > rules["buyCount"]
            or value["button"] not in (0, 1) or value["is_reward"] not in (0, 1)
            or value["hp"] > value["max_hp"]):
        raise ValueError("公會秘境次数、生命或状态标记无效")
    for rows, key in ((value["boss_list"], "boss_id"), (value["progress_reward"], "order")):
        ids = [row[key] for row in rows]
        if len(set(ids)) != len(ids):
            raise ValueError("公會秘境领主或已领阶段重复")
    if (any(str(row["boss_id"]) not in rules["bosses"] for row in value["boss_list"])
            or any(row["order"] not in (1, 2, 3) for row in value["progress_reward"])):
        raise ValueError("公會秘境领主或已领阶段未知")
    if value["bid"]:
        if (str(value["bid"]) not in rules["bosses"] or not value["max_hp"] or not value["end_time"]):
            raise ValueError("公會秘境当前讨伐身份、生命或时间未确认")
    elif value["hp"] or value["max_hp"] or value["dps"] or value["is_reward"] or value["progress_reward"]:
        raise ValueError("公會秘境未开启却有讨伐或领奖状态")
    value["boss_list"].sort(key=lambda row: row["boss_id"])
    value["progress_reward"].sort(key=lambda row: row["order"])
    return value


def phase(value, rules, now):
    if not value["bid"]:
        return "ready"
    if now < value["end_time"]:
        return "active"
    boss = rules["bosses"][str(value["bid"])]
    return "cooldown" if now < value["end_time"] + rules["resetInterval"] - boss["duration"] else "ready"


def same_cycle(before, after):
    if any(before[key] != after[key] for key in ("bid", "end_time", "count_time", "max_hp")):
        raise ValueError("公會秘境讨伐轮次已变化，未继续操作")


def available_awards(value, rules):
    if not value["bid"] or value["is_reward"] != 1:
        return []
    claimed = {row["order"] for row in value["progress_reward"]}
    return [award for award in rules["bosses"][str(value["bid"])]["rewards"]
            if award["number"] not in claimed and value["hp"] * 1000 <= value["max_hp"] * award["progress"]]


class Session(_PinnedClaimSession):
    def __init__(self, reader, stop=None):
        super().__init__(reader, stop, "公會秘境")
        self.codec = self.reader.client.codec
        self.day = int(self.reader.client.now() + 28800) // 86400

    def check(self):
        super().check()
        if int(self.reader.client.now() + 28800) // 86400 != self.day:
            raise RuntimeError("公會秘境已跨日，未继续操作")

    def request(self, command, values=None):
        if command not in (26800, 26801, 26802, 26804, 26805, 26810, 11211, 13518, 13519, 20030):
            raise ValueError("不是公會秘境正常流程，未购买次数或修改保存阵容")
        reply = self.query(command, values)
        _typed_reward_reply(self.codec, command, reply)
        return reply

    def assets(self):
        from nvshen_bot import valid_asset_snapshot
        self.check()
        value = self.reader.assets(refresh=True, secs=6)
        self.check()
        if not valid_asset_snapshot(value) or not {"gold", "red_gold", "guild", "brave_symbol"} <= set(value):
            raise ValueError("公會秘境资源未确认")
        return value

    def interrupted(self):
        self.check()
        return False


def run_guildsecret(reader, params=None, log=None, stop=None):
    summary = {"kind": "guildsecret", "started": False, "fights": 0, "sweeps": 0,
               "claims": 0, "attempted": [], "pending": []}
    session, log = None, log or (lambda _: None)

    def result(ok, message, preview=False):
        count = int(summary["started"]) + summary["fights"] + summary["sweeps"] + summary["claims"]
        return TaskResult(ok, count, message, [summary] + (session.records if session else []),
                          skipped=preview, idle=ok and count == 0 and not preview)

    try:
        ps = _options(params, ("start", "challenge", "claim", "sweep", "pursue", "dry_run", "allow_guild_spend"))
        maximum, target = ps.get("max_actions", 2), ps.get("boss_id", 0)
        if (type(maximum) is not int or not 0 <= maximum <= 4
                or type(target) is not int or not 0 <= target <= 0xffffffff):
            raise ValueError("公會秘境次数或领主选择无效")
        rules = load_rules()
        if target and str(target) not in rules["bosses"]:
            raise ValueError("公會秘境选择的领主不在原生配置中")
        session = Session(reader, stop)

        def info():
            return state(session.codec, session.request(26800), rules)

        current = info()
        summary.update(before=deepcopy(current), after=deepcopy(current),
                       phase=phase(current, rules, session.reader.client.now()),
                       eligibleAwards=[row["number"] for row in available_awards(current, rules)])
        if ps.get("dry_run", False):
            return result(True, f"公會秘境仅预览；剩余{current['count']}次，可领{len(summary['eligibleAwards'])}档，未操作", True)

        def claim_awards(value):
            if not ps.get("claim", True):
                return value
            for award in available_awards(value, rules):
                money = session.assets()
                fresh = info()
                same_cycle(value, fresh)
                if (award["number"] not in {row["number"] for row in available_awards(fresh, rules)}
                        or fresh["progress_reward"] != value["progress_reward"]):
                    raise ValueError("公會秘境阶段资格已变化，未领取")
                summary["attempted"].append({"cmd": 26804, "boss": fresh["bid"], "number": award["number"]})
                ack = session.request(26804, {"boss_id": fresh["bid"], "number": award["number"]})
                record = session.records[-1]
                if ack["flag"] != 1 or ack["number"] != award["number"]:
                    raise ValueError("公會秘境阶段领取未确认，未重发")
                after, received = info(), session.assets()
                same_cycle(fresh, after)
                wanted = sorted(fresh["progress_reward"] + [{"order": award["number"]}], key=lambda row: row["order"])
                income = dict(award["reward"])
                if (after["progress_reward"] != wanted or after["count"] != fresh["count"]
                        or received["brave_symbol"] < money["brave_symbol"] + income.get(36, 0)
                        or received["guild"] < money["guild"] + income.get(10, 0)
                        or received["gold"] < money["gold"] or received["red_gold"] < money["red_gold"]):
                    raise ValueError("公會秘境阶段已领状态或到账未独立确认，未重发")
                record.update(confirmed=True, before=fresh, after=after, beforeAssets=money, afterAssets=received)
                summary["claims"] += 1
                value = after
                summary["after"] = deepcopy(value)
                log(f"  公會秘境阶段奖励确认{summary['claims']}档")
            return value

        current = claim_awards(current)
        status = phase(current, rules, session.reader.client.now())
        if status == "ready" and ps.get("start", False):
            if not target or not ps.get("allow_guild_spend", False):
                summary["pending"].append("请明确选择领主并确认消耗公会共享活跃")
                return result(False, "公會秘境可开启；需要明确领主及共享活跃确认，未自动选取或消耗")
            if target not in {row["boss_id"] for row in current["boss_list"]}:
                raise ValueError("公會秘境所选领主不在服务端本轮可选列表中")
            guild, members = session.request(13518), session.request(13519)
            owned = [row for row in members["members"]
                     if (row["rid"], row["srv_id"]) == session.identity[:2]]
            if not guild["gid"] or len(owned) != 1 or owned[0]["post"] not in (1, 2):
                raise ValueError("公會秘境开启需要当前会长或副会长权限")
            cost = rules["bosses"][str(target)]["activeCost"]
            vitality = session.request(26810)["vitality"]
            if vitality < cost:
                raise ValueError(f"公會秘境开启需要{cost}公会活跃，当前{vitality}，未开启")
            fresh = info()
            if fresh != current or phase(fresh, rules, session.reader.client.now()) != "ready":
                raise ValueError("公會秘境开启前状态已变化，未设置领主")
            if session.request(26810)["vitality"] != vitality:
                raise ValueError("公會秘境共享活跃已变化，未消耗")
            summary["attempted"].append({"cmd": 26801, "boss": target})
            ack = session.request(26801, {"boss_id": target})
            record = session.records[-1]
            if ack["flag"] != 1:
                raise ValueError("公會秘境设置领主未确认，未重发")
            after = info()
            if (after["bid"] != target or phase(after, rules, session.reader.client.now()) != "active"
                    or session.request(26810)["vitality"] != vitality - cost):
                raise ValueError("公會秘境新讨伐或共享活跃扣减未确认，未重发")
            record.update(confirmed=True, before=fresh, after=after, activeCost=cost)
            summary["started"], summary["after"], current = True, deepcopy(after), after
            status = "active"
        if status != "active":
            reason = "尚在讨伐冷却中" if status == "cooldown" else "当前未开启讨伐"
            return result(True, f"公會秘境{reason}；阶段奖励确认{summary['claims']}档，未挑战或购买")
        if not ps.get("challenge", False) or not maximum:
            return result(True, f"公會秘境已查询；阶段奖励确认{summary['claims']}档，未挑战")
        if target and current["bid"] != target:
            raise ValueError("公會秘境当前领主与明确选择不一致，未挑战其它目标")

        for _ in range(min(maximum, current["count"])):
            if current["hp"] == 0 and not ps.get("pursue", False):
                log("  公會秘境领主已击败，未消耗次数追击")
                break
            busy = session.request(20030)
            if busy["is_in_combat"] != 0:
                raise ValueError("公會秘境已有战斗或战斗锁未确认，未发新挑战")
            swept = ps.get("sweep", True) and current["dps"] > 0
            team = None
            if not swept:
                from formation_runtime import _team
                from panel_partner import fetch_partners
                saved = session.request(11211, {"type": 27})
                team = _team(saved)
                if saved["type"] != 27 or not team["pos_info"]:
                    raise ValueError("公會秘境尚无有效保存阵容，请先手动布阵")
                heroes = session.reader.call(fetch_partners, session.reader, log)
                session.check()
                owned, bids = {row["partner_id"]: row for row in heroes}, set()
                for row in team["pos_info"]:
                    hero = owned.get(row["id"])
                    if hero is None or hero["bid"] in bids or hero["power"] <= 0:
                        raise ValueError("公會秘境保存阵容含无效、非拥有或重复伙伴，未替换阵容")
                    bids.add(hero["bid"])
                team = {key: deepcopy(team[key]) for key in ("formation_type", "pos_info", "hallows_id")}
            money, fresh = session.assets(), info()
            same_cycle(current, fresh)
            if (fresh["count"] != current["count"] or fresh["dps"] != current["dps"]
                    or phase(fresh, rules, session.reader.client.now()) != "active"
                    or fresh["hp"] == 0 and not ps.get("pursue", False)):
                raise ValueError("公會秘境出战前次数、伤害记录或开放状态已变化")
            command = 26805 if swept else 26802
            cursor = len(session.reader.client.frames)
            summary["attempted"].append({"cmd": command, "boss": fresh["bid"]})
            ack = session.request(command, dict(team or {}, boss_id=fresh["bid"]))
            record = session.records[-1]
            if ack["flag"] != 1 or not swept and ack["combat_type"] != 34:
                raise ValueError("公會秘境出战被拒绝或类型不符，未重发")
            if not swept:
                settled = session.reader.call(
                    session.bot.fight, {26809}, after=cursor, combat_type=34,
                    deadline=90, idle_timeout=20, stop=session.interrupted, tag="公會秘境")
                session.check()
                _typed_reward_reply(session.codec, 26809, settled)
                fresh_results = [raw if isinstance(raw, dict) else session.codec.decode(code, raw)
                                 for code, raw in session.reader.client.frames[cursor:] if code == 26809]
                if settled["result"] not in (0, 1, 2) or settled not in fresh_results:
                    raise ValueError("公會秘境本次结算无有效结果，未重发")
                record["settlement"] = settled
            after, paid = info(), session.assets()
            same_cycle(fresh, after)
            if (after["count"] != fresh["count"] - 1 or after["last_buy_time"] != fresh["last_buy_time"]
                    or after["hp"] > fresh["hp"] or after["dps"] <= 0
                    or swept and after["dps"] != fresh["dps"]
                    or paid["gold"] < money["gold"] or paid["red_gold"] < money["red_gold"]
                    or session.request(20030)["is_in_combat"] != 0):
                raise ValueError("公會秘境次数扣减、伤害或战斗结束未独立确认，未重发")
            record.update(confirmed=True, before=fresh, after=after)
            summary["sweeps" if swept else "fights"] += 1
            current = claim_awards(after)
            summary["after"] = deepcopy(current)
            log(f"  公會秘境确认挑战{summary['fights']}次、扫荡{summary['sweeps']}次")
        return result(True, f"公會秘境确认挑战{summary['fights']}次、扫荡{summary['sweeps']}次、领奖{summary['claims']}档")
    except Exception as error:
        return result(False, "公會秘境未完成：" + _error(error))
