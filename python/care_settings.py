"""Validated caretaker preferences, separate from transaction and account records."""

from copy import deepcopy
import hashlib
import json
from pathlib import Path

from paths import APP_DIR
import spending

SETTINGS_PATH = Path(APP_DIR) / "unattended_settings.json"


def defaults():
    return {
        "schema": 1, "concurrency": 12,
        "roles": {},
        "monitor": {"adaptive": True, "max_interval_min": 30},
        "spending": spending.defaults(),
        "daily": {"enabled": True, "time": "00:10", "catch_up": True,
                  "retry_min": 15, "max_retries": 3},
        "dispatch": {"enabled": True, "interval_min": 15, "unlimited": True, "cycle_gold": 120,
                     "day_gold": 600, "max_orders": 100, "max_refresh": 1000,
                     "idle_headroom": 2000, "diamond_refresh": True, "idle_enabled": False},
        "goldtouch": {"enabled": False, "interval_min": 15},
        "exploration": {"enabled": True, "time": "01:00", "interval_min": 60,
                        "interstellar": True, "labyrinth": True, "max_rooms": 3000},
        "gem": {"enabled": True, "interval_min": 5, "tiers": [3, 2, 1],
                "allow_players": True, "empty_first": True, "policy": "prefer_blacklist",
                "sort_by": "power", "players_first": False, "optimize_team": True,
                "power_percent": 100, "max_power": 0,
                "min_left_min": 0, "max_left_min": 420,
                "white_names": [], "white_rids": [], "black_names": [], "black_rids": [],
                "assassinate": False, "target_name": "", "target_rid": 0,
                "cutoff_hours": 7.0},
    }


def validate(value):
    if not isinstance(value, dict):
        raise ValueError("托管设置必须为对象")
    value = deepcopy(value)
    expected = defaults()
    value.setdefault("roles", {})
    value.setdefault("monitor", expected["monitor"])
    value.setdefault("spending", expected["spending"])
    if isinstance(value["spending"], dict) and isinstance(value["spending"].get("categories"), dict):
        value["spending"]["categories"].setdefault("stargod", expected["spending"]["categories"]["stargod"])
        value["spending"]["categories"].setdefault("quickbattle", expected["spending"]["categories"]["quickbattle"])
    spending.validate(value["spending"])
    if "exploration" not in value:
        value["exploration"] = expected["exploration"]
    value.setdefault("goldtouch", expected["goldtouch"])
    if isinstance(value.get("dispatch"), dict):
        value["dispatch"].setdefault("idle_enabled", value["dispatch"].get("enabled", False))
        value["dispatch"].setdefault("unlimited", True)
    if isinstance(value.get("daily"), dict):
        for key in ("retry_min", "max_retries"):
            value["daily"].setdefault(key, expected["daily"][key])
    if isinstance(value.get("gem"), dict):
        for key in ("sort_by", "players_first", "optimize_team"):
            value["gem"].setdefault(key, expected["gem"][key])
    if set(value) != set(expected) or type(value["schema"]) is not int or value["schema"] != 1:
        raise ValueError("托管设置版本或字段无效")
    def integer(item, low, high, title):
        if type(item) is not int or not low <= item <= high:
            raise ValueError(title + "超出范围")
    integer(value["concurrency"], 1, 12, "并发数")
    if (not isinstance(value["monitor"], dict) or set(value["monitor"]) != {"adaptive", "max_interval_min"}
            or type(value["monitor"]["adaptive"]) is not bool):
        raise ValueError("状态轮巡设置无效")
    integer(value["monitor"]["max_interval_min"], 1, 1440, "最长检查间隔")
    if not isinstance(value["roles"], dict) or len(value["roles"]) > 1000:
        raise ValueError("单号托管方案无效")
    for key, profile in value["roles"].items():
        if (not isinstance(key, str) or len(key) != 64
                or any(char not in "0123456789abcdef" for char in key)
                or not isinstance(profile, dict) or "roles" in profile):
            raise ValueError("单号方案身份或字段无效")
        checked = validate(dict(profile, roles={}))
        value["roles"][key] = {field: item for field, item in checked.items() if field != "roles"}
    for section in ("daily", "dispatch", "gem", "exploration", "goldtouch"):
        row = value[section]
        if not isinstance(row, dict) or set(row) != set(expected[section]):
            raise ValueError("托管分项设置字段无效")
        if type(row["enabled"]) is not bool:
            raise ValueError("托管启用开关无效")
    daily, dispatch, gem = (value[key] for key in ("daily", "dispatch", "gem"))
    clock = daily["time"]
    if (not isinstance(clock, str) or len(clock) != 5 or clock[2] != ":"
            or not clock[:2].isascii() or not clock[3:].isascii()
            or not clock[:2].isdigit() or not clock[3:].isdigit()
            or int(clock[:2]) > 23 or int(clock[3:]) > 59
            or type(daily["catch_up"]) is not bool):
        raise ValueError("日常时间须为有效的HH:MM")
    for row in (dispatch, gem, value["goldtouch"]):
        integer(row["interval_min"], 1, 1440, "轮巡间隔")
    integer(daily["retry_min"], 1, 1440, "补做间隔")
    integer(daily["max_retries"], 0, 10, "补做次数")
    exploration = value["exploration"]
    clock = exploration["time"]
    if (not isinstance(clock, str) or len(clock) != 5 or clock[2] != ":"
            or not clock[:2].isascii() or not clock[3:].isascii()
            or not clock[:2].isdigit() or not clock[3:].isdigit()
            or int(clock[:2]) > 23 or int(clock[3:]) > 59):
        raise ValueError("探索时间须为有效的HH:MM")
    for key in ("interstellar", "labyrinth"):
        if type(exploration[key]) is not bool:
            raise ValueError("探索托管开关无效")
    integer(exploration["interval_min"], 1, 1440, "探索检查间隔")
    integer(exploration["max_rooms"], 1, 5000, "迷宫房间上限")
    if any(type(dispatch[key]) is not bool for key in ("diamond_refresh", "idle_enabled", "unlimited")):
        raise ValueError("派遣钻刷开关无效")
    for key in ("cycle_gold", "day_gold"):
        integer(dispatch[key], 0, 100000, "派遣钻刷预算")
    integer(dispatch["max_orders"], 0, 100, "派遣单数")
    integer(dispatch["max_refresh"], 0, 1000, "派遣刷新次数")
    integer(dispatch["idle_headroom"], 0, 100000, "挂机情报预留空间")
    if (not isinstance(gem["tiers"], list) or not gem["tiers"]
            or any(type(tier) is not int or tier not in (1, 2, 3) for tier in gem["tiers"])
            or len(set(gem["tiers"])) != len(gem["tiers"])):
        raise ValueError("至少选择一个补位等级，且等级不能重复")
    for key in ("allow_players", "empty_first", "assassinate", "players_first", "optimize_team"):
        if type(gem[key]) is not bool:
            raise ValueError("宝石托管开关无效")
    if gem["policy"] not in ("normal", "prefer_blacklist", "only_blacklist"):
        raise ValueError("掠夺规范无效")
    if gem["sort_by"] not in ("power", "income"):
        raise ValueError("宝石目标排序无效")
    if gem["players_first"] and (not gem["allow_players"] or gem["empty_first"]):
        raise ValueError("玩家优先须允许抢占并关闭空位优先")
    for key in ("white_names", "black_names"):
        names = gem[key]
        if (not isinstance(names, list) or len(names) > 1000
                or any(not isinstance(name, str) or not name.strip() or len(name) > 128
                       or "\n" in name or "\r" in name for name in names)
                or len(set(names)) != len(names)):
            raise ValueError("玩家名单须为不重复的完整角色名")
    for key in ("white_rids", "black_rids"):
        ids = gem[key]
        if (not isinstance(ids, list) or len(ids) > 1000
                or any(type(rid) is not int or not 0 < rid <= 0xffffffff for rid in ids)
                or len(set(ids)) != len(ids)):
            raise ValueError("玩家ID名单无效或重复")
    integer(gem["power_percent"], 0, 1000, "相对战力上限")
    integer(gem["max_power"], 0, 0xffffffff, "目标战力上限")
    for key in ("min_left_min", "max_left_min"):
        integer(gem[key], 0, 480, "目标剩余占领时间")
    if gem["min_left_min"] > gem["max_left_min"]:
        raise ValueError("掠夺剩余时间下限不能大于上限")
    integer(gem["target_rid"], 0, 0xffffffff, "专杀目标ID")
    if (not isinstance(gem["target_name"], str) or len(gem["target_name"]) > 128
            or "\n" in gem["target_name"] or "\r" in gem["target_name"]):
        raise ValueError("专杀目标名字无效")
    import math
    cutoff = gem["cutoff_hours"]
    if type(cutoff) not in (int, float) or not math.isfinite(cutoff) or not 0 < cutoff <= 24:
        raise ValueError("专杀截止小时数须大于0且不超过24")
    if gem["assassinate"] and not (gem["target_name"].strip() or gem["target_rid"]):
        raise ValueError("启用专杀时须填写目标名字或ID")
    return deepcopy(value)


def fingerprint():
    return hashlib.sha256(SETTINGS_PATH.read_bytes()).hexdigest() if SETTINGS_PATH.exists() else None


def for_account(value, account):
    from unattended_runtime import account_key
    value = validate(value)
    profile = value["roles"].get(account_key(account))
    if profile is not None:
        return validate(dict(profile, roles={}))
    value["roles"] = {}
    return value


def load_settings(task_params=None):
    if SETTINGS_PATH.exists():
        raw = SETTINGS_PATH.read_bytes()
        if len(raw) > 256000:
            raise ValueError("托管设置文件过大")
        return validate(json.loads(raw.decode("utf-8-sig")))
    value = defaults()
    legacy = (task_params or {}).get("gemrealm", {})
    dispatch = (task_params or {}).get("dispatch", {})
    if isinstance(dispatch, dict) and "stop_on_coin" in dispatch:
        value["dispatch"]["diamond_refresh"] = dispatch["stop_on_coin"] is False
    if isinstance(legacy, dict):
        for field in ("assassinate", "cutoff_hours"):
            if field in legacy:
                value["gem"][field] = legacy[field]
        value["gem"]["target_name"] = legacy.get("target_name") or legacy.get("nemesis_name") or ""
        value["gem"]["target_rid"] = legacy.get("target_rid") or legacy.get("nemesis_id") or 0
    return validate(value)


def save_settings(value, expected_hash=Ellipsis):
    from unattended_runtime import atomic_json
    value = validate(value)
    if expected_hash is not Ellipsis and fingerprint() != expected_hash:
        raise RuntimeError("托管设置已被其他操作修改，未覆盖")
    atomic_json(SETTINGS_PATH, value)
    return value
