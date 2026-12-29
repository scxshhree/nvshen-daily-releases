"""Persistent occupation-only caretaker policies layered over the shared gem engine."""

from contextlib import contextmanager
from copy import deepcopy
import hashlib
import json
from pathlib import Path

import care_settings as CS
from paths import APP_DIR
from query_runtime import QueryReader, validate_fields
from task_registry import TaskResult
from unattended_runtime import atomic_json

RECEIPT_DIR = Path(APP_DIR) / "gem_care_receipts"
ACCOUNT_PATH = Path(APP_DIR) / "accounts_saved.json"
ROLES_PATH = Path(APP_DIR) / "all_roles.json"
WHITE_PATH = Path(APP_DIR) / "whitelist.json"


def read_protection():
    """Snapshot existing friends and all saved own roles without rewriting them."""
    if not ACCOUNT_PATH.is_file():
        raise ValueError("宝石托管缺少已存账号保护名单")
    names, ids, keywords, hashes = set(), set(), [], {}
    for path in (ACCOUNT_PATH, ROLES_PATH, WHITE_PATH):
        hashes[path] = None
        if not path.exists():
            continue
        raw = path.read_bytes()
        if len(raw) > 8_000_000:
            raise ValueError("宝石保护名单文件过大")
        hashes[path] = hashlib.sha256(raw).hexdigest()
        value = json.loads(raw.decode("utf-8-sig"))
        if path == ACCOUNT_PATH:
            if not isinstance(value, list) or any(not isinstance(row, dict) for row in value):
                raise ValueError("已存账号保护名单格式无效")
            roles = []
            for row in value:
                roles.extend(row.get("roles") or [])
                if row.get("primary_role"):
                    roles.append(row["primary_role"])
        elif path == ROLES_PATH:
            if not isinstance(value, dict) or any(not isinstance(row, dict) for row in value.values()):
                raise ValueError("已存角色保护名单格式无效")
            roles = [role for row in value.values() for role in (row.get("roles") or [])]
        else:
            if not isinstance(value, dict) or type(value.get("enabled", True)) is not bool:
                raise ValueError("全局白名单格式无效")
            roles = []
            if value.get("enabled", True):
                for key in ("names", "name_keywords", "rids"):
                    if not isinstance(value.get(key, []), list):
                        raise ValueError("全局白名单条目格式无效")
                if any(not isinstance(name, str) for name in value.get("names", []) + value.get("name_keywords", [])):
                    raise ValueError("全局白名单名字无效")
                names.update(value.get("names", []))
                keywords = list(value.get("name_keywords", []))
                for entry in value.get("rids", []):
                    rid = entry.get("rid") if isinstance(entry, dict) else (
                        entry[0] if isinstance(entry, list) and entry else entry)
                    if type(rid) is not int or rid <= 0:
                        raise ValueError("全局白名单ID无效")
                    ids.add(rid)
        for role in roles:
            if not isinstance(role, dict):
                raise ValueError("已存角色保护条目无效")
            if role.get("name"):
                if not isinstance(role["name"], str):
                    raise ValueError("已存角色名字无效")
                names.add(role["name"])
            if role.get("rid"):
                if type(role["rid"]) is not int or role["rid"] <= 0:
                    raise ValueError("已存角色ID无效")
                ids.add(role["rid"])
    return names, ids, keywords, hashes


def rejected_pits(value):
    rows = value.get("rejectedPits", [])
    if (not isinstance(rows, list) or len(rows) > 80 or any(
            not isinstance(row, dict) or set(row) != {"page", "hole", "until"}
            or any(type(n) is not int for n in row.values())
            or not 1 <= row["page"] <= 5 or not 1 <= row["hole"] <= 16 or row["until"] <= 0
            for row in rows)):
        raise ValueError("拒绝矿位记录格式无效")
    return rows


@contextmanager
def receipt(role):
    identity = [role.get("rid"), role.get("srv_id")]
    if (type(identity[0]) is not int or identity[0] <= 0
            or not isinstance(identity[1], str) or not identity[1]):
        raise ValueError("宝石托管角色身份无效")
    path = RECEIPT_DIR / (hashlib.sha256(json.dumps(identity).encode()).hexdigest() + ".json")
    path.parent.mkdir(parents=True, exist_ok=True)
    lock = path.with_suffix(".lock")
    handle = lock.open("x")
    try:
        value = json.loads(path.read_text(encoding="utf-8")) if path.exists() else {
            "schema": 1, "role": identity, "pending": None, "losses": []}
        if (not isinstance(value, dict) or value.get("schema") != 1 or value.get("role") != identity
                or "pending" not in value or not isinstance(value.get("losses"), list)
                or any(not isinstance(item, dict) or set(item) != {"day", "rid", "page", "hole"}
                       or any(type(number) is not int or number < 0 for number in item.values())
                       for item in value["losses"])):
            raise ValueError("宝石托管收据格式无效，未重置")
        if value["pending"] is not None:
            raise RuntimeError("宝石托管存在未确认的操作，未再次占领或退坑")
        rejected_pits(value)

        def save(pending, losses=None, rejected=None):
            updated = dict(value, pending=pending, losses=value["losses"] if losses is None else losses)
            if rejected is not None:
                updated["rejectedPits"] = rejected
            atomic_json(path, updated)
            value.update(updated)
        yield value, save
    finally:
        handle.close()
        lock.unlink()


class TargetPolicy:
    def __init__(self, options, own_power, protection, losses, day):
        root = CS.defaults()
        root["gem"] = deepcopy(options)
        self.options = CS.validate(root)["gem"]
        self.power = own_power
        self.names, self.ids, self.keywords, self.hashes = protection
        self.losses, self.day = losses, day

    def check_files(self):
        for path, sha in self.hashes.items():
            current = hashlib.sha256(path.read_bytes()).hexdigest() if path.exists() else None
            if current != sha:
                raise RuntimeError("宝石保护名单已变化，本轮未继续")

    def black(self, row):
        return row["name"] in self.options["black_names"] or row["rid"] in self.options["black_rids"]

    def allowed(self, row):
        self.check_files()
        ps = self.options
        if ps["assassinate"]:
            from gemrealm_run import target_name_matches
            if (not row["rid"] or not row["name"] or row["left_time"] <= 0
                    or row["occupy_begin_time"] <= 0
                    or ps["target_name"] and not target_name_matches(row["name"], ps["target_name"])
                    or ps["target_rid"] and row["rid"] != ps["target_rid"]
                    or any(target_name_matches(row["name"], name) for name in self.names)
                    or row["rid"] in self.ids
                    or any(target_name_matches(row["name"], name) for name in ps["white_names"])
                    or row["rid"] in ps["white_rids"]
                    or any(key and target_name_matches(row["name"], key, False) for key in self.keywords)):
                return False
            return not any(item["day"] == self.day and item["rid"] == row["rid"]
                           for item in self.losses)
        tier = 3 if row["hole_id"] == 1 else 2 if row["hole_id"] <= 4 else 1
        if tier not in ps["tiers"]:
            return False
        power = row["power"]
        if ps["max_power"] and power > ps["max_power"]:
            return False
        if ps["power_percent"] and power * 100 > self.power * ps["power_percent"]:
            return False
        if any(item["day"] == self.day and (
                item["rid"] == row["rid"] if item["rid"] else
                (item["page"], item["hole"]) == (row["page_id"], row["hole_id"]))
               for item in self.losses):
            return False
        if not row["rid"]:
            return row["left_time"] == 0
        if (not ps["allow_players"] or row["name"] in self.names or row["rid"] in self.ids
                or row["name"] in ps["white_names"] or row["rid"] in ps["white_rids"]
                or any(key and key in row["name"] for key in self.keywords)):
            return False
        if not row["name"] or row["left_time"] <= 0 or row["occupy_begin_time"] <= 0:
            return False
        if not ps["min_left_min"] * 60 <= row["left_time"] <= ps["max_left_min"] * 60:
            return False
        return ps["policy"] != "only_blacklist" or self.black(row)

    def select(self, rows):
        ps = self.options
        rows = [row for row in rows if self.allowed(row)]
        if ps["assassinate"]:
            return sorted(rows, key=lambda row: (row["page_id"], row["hole_id"]))[:1]
        def income(row):
            if not row["rid"]:
                return 0
            rewards = row.get("income")
            if (not isinstance(rewards, list)
                    or any(not isinstance(item, dict) or type(item.get("item_id")) is not int
                           or item["item_id"] <= 0 or type(item.get("num")) is not int
                           or item["num"] < 0 for item in rewards)
                    or len({item["item_id"] for item in rewards}) != len(rewards)):
                raise ValueError("宝石坑位实际收益未确认，未按战力代替收益")
            # Native UI uses item42 for accumulated secret-realm currency.
            return sum(item["num"] for item in rewards if item["item_id"] == 42)
        return sorted(rows, key=lambda row: (
            0 if ps["policy"] == "prefer_blacklist" and self.black(row) else 1,
            ps["tiers"].index(3 if row["hole_id"] == 1 else 2 if row["hole_id"] <= 4 else 1),
            int(bool(row["rid"])) if ps["empty_first"] else 0,
            -int(bool(row["rid"])) if ps["players_first"] else 0,
            -income(row) if ps["sort_by"] == "income" else -row["power"],
            row["page_id"], row["hole_id"]))[:1]

    def empty_scan(self, rows):
        ps = self.options
        def tier(row):
            return 3 if row["hole_id"] == 1 else 2 if row["hole_id"] <= 4 else 1
        # Empty seats in the same native tier have identical base output.
        return sorted((row for row in rows if row["left_time"] == 0
                       and tier(row) in ps["tiers"]),
                      key=lambda row: (ps["tiers"].index(tier(row)),
                                       row["page_id"], row["hole_id"]))


def run_gem_care(r, options, log=None, stop=None, exclude_locations=(),
                 buy_rob=False, target_filter=None):
    import gemrealm_run as G
    root = CS.defaults()
    root["gem"] = deepcopy(options)
    ps = CS.validate(root)["gem"]
    summary = {"kind": "gem-caretaker", "ok": False, "retryable": False,
               "held": False, "occupied": 0, "unknown_write": False}
    records = []
    reader = QueryReader(r, stop)
    role = deepcopy(getattr(reader.bot, "role", None))
    read_only = False
    try:
        if type(buy_rob) is not bool or target_filter is not None and not callable(target_filter):
            raise ValueError("宝石本轮购买许可或目标过滤无效")
        excluded = set(exclude_locations)
        if any(not isinstance(pos, tuple) or len(pos) != 2
               or any(type(n) is not int for n in pos)
               or not 1 <= pos[0] <= 5 or not 1 <= pos[1] <= 16 for pos in excluded):
            raise ValueError("宝石本轮跳过矿位无效")
        if not ps["enabled"]:
            return TaskResult(True, 0, "宝石托管已关闭", [dict(summary, ok=True)], idle=True)
        if not isinstance(role, dict):
            raise ValueError("宝石托管缺少当前角色")
        protection = read_protection()
        now = reader.cli.now()
        if type(now) is not int or now < 0:
            raise ValueError("宝石托管服务器时间无效")
        day = (now + 28800) // 86400
        def check():
            reader.check()
            if (getattr(reader.bot, "role", None) != role
                    or getattr(reader.cli, "_transport_err", None)
                    or (reader.cli.now() + 28800) // 86400 != day):
                raise RuntimeError("宝石托管角色、连接或日期变化")
            return False
        class TypedReader:
            cli, bot = reader.cli, reader.bot
            def send(self, command, values=None, **kwargs):
                check()
                result = reader.send(command, values, **kwargs)
                validate_fields(reader.cli.codec.recv[str(command)], result)
                check()
                return result
        checked = TypedReader()
        with receipt(role) as (saved, save):
            rejected = {(row["page"], row["hole"]): row["until"] for row in rejected_pits(saved)
                        if not ps["assassinate"] and row["until"] > now}
            read_only = True
            current = G.state(checked.send(30704, {}, secs=8))
            summary["state"] = current
            if current["occupy_page_id"] and not ps["assassinate"]:
                return TaskResult(True, 0, "宝石秘境已有占领，保留当前收益",
                                  [dict(summary, ok=True, held=True)], idle=True)
            if not current["rob_cnt"] + current["rob_free_cnt"] and not buy_rob:
                return TaskResult(True, 0, "宝石秘境现有次数不足，未购买或退坑",
                                  [dict(summary, ok=True, held=bool(current["occupy_page_id"]))], idle=True)
            info = None
            for command, body in reversed(reader.cli.frames):
                if command == 10301:
                    info = reader.cli.codec.decode(command, body) if isinstance(body, bytes) else body
                    break
            validate_fields(reader.cli.codec.recv["10301"], info)
            if any(info[key] != role[key] for key in ("rid", "srv_id", "name")) or info["power"] <= 0:
                raise ValueError("宝石托管本号战力或身份未确认")
            policy = TargetPolicy(ps, info["power"], protection, saved["losses"], day)
            def eligible(row):
                location = row["page_id"], row["hole_id"]
                return (location not in excluded and location not in rejected
                        and (target_filter is None or target_filter(deepcopy(row))))
            def stopped():
                check()
                policy.check_files()
                return False
            # A durable whole-operation reservation also fences crashes between battle steps.
            save({"day": day, "state": current, "settings": ps})
            read_only = False
            summary["unknown_write"] = True
            result = G.run_task(
                checked, {"dry_run": False, "do_occupy": True, "do_rob": ps["assassinate"],
                          "confirm_occupy_rejection": not ps["assassinate"],
                          "optimize_team": ps["optimize_team"],
                          "buy_rob": buy_rob, "max_buy": int(buy_rob), "max_act": 1, "max_robs": 1,
                          "scan_max": 80, "battle_wait": 20, "list_players": False,
                          "tiers": ",".join({3: "high", 2: "mid", 1: "low"}[tier] for tier in ps["tiers"]),
                          "assassinate": ps["assassinate"], "target_name": ps["target_name"]
                          if ps["assassinate"] else "", "target_rid": ps["target_rid"]
                          if ps["assassinate"] else 0,
                          "cutoff_hours": 24.0 if ps["assassinate"] else ps["cutoff_hours"]},
                log, stopped, select_candidates=lambda rows: policy.select([row for row in rows if eligible(row)]),
                inspect_candidates=(lambda rows: policy.empty_scan([row for row in rows if eligible(row)]))
                if not ps["allow_players"] and not ps["assassinate"] else None,
                early_select=not ps["allow_players"] and not ps["assassinate"],
                keep_occupied=not ps["assassinate"], occupy_players=ps["allow_players"],
                target_allowed=lambda row: eligible(row) and policy.allowed(row))
            records = result.replies
            mutations = [row for row in records if row.get("attempted") is True]
            unknown = any(not row.get("confirmed") for row in mutations)
            losses = [row for row in saved["losses"] if row["day"] == day]
            for row in mutations:
                if row.get("lossConfirmed"):
                    target = row["target"]
                    losses.append({"day": day, "rid": target["rid"],
                                   "page": target["page_id"], "hole": target["hole_id"]})
            final = records[0].get("state", {})
            if result.ok and records[0].get("occupied", 0):
                occupied = checked.send(30706, {
                    "page_id": final["occupy_page_id"], "hole_id": final["occupy_hole_id"]}, secs=8)
                records.append({"phase": "caretakerOccupancyReadback", "reply": occupied})
                if any(occupied[key] != role[key] for key in ("rid", "name")):
                    raise RuntimeError("宝石抢占后坑位归属未确认，未记为占领")
                summary["occupancy_verified"] = True
            summary.update(ok=result.ok, occupied=records[0].get("occupied", 0),
                           held=bool(final.get("occupy_page_id")), state=final,
                           unknown_write=unknown, retryable=not result.ok and not unknown)
            if not unknown:
                for row in mutations:
                    if row.get("rejectionConfirmed"):
                        request = row["request"]
                        rejected[request["page_id"], request["hole_id"]] = reader.cli.now() + row["cooldown"]
                if ps["assassinate"]:
                    save(None, losses)
                else:
                    save(None, losses, [{"page": p, "hole": h, "until": until}
                                        for (p, h), until in sorted(rejected.items())])
            return TaskResult(result.ok, result.done, result.detail, [summary] + records,
                              idle=result.idle, skipped=result.skipped)
    except Exception as error:
        detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
        summary["retryable"] = read_only
        return TaskResult(False, 0, "宝石托管停止：" + detail, [summary] + records)
