"""Current-camp festival task details and independently confirmed free claims."""

import json
from pathlib import Path

from paths import res_path
from task_registry import TaskResult

BID = 93018
EXERCISE_BID = 93031
QUEST_ROUTES = {BID: (55, 24810, 24812), EXERCISE_BID: (15, 24813, 24814)}


class FestivalClosed(ValueError):
    pass


def _integer(value, low=0, high=0xffffffff):
    if type(value) is not int or not low <= value <= high:
        raise ValueError("盛典活躍挑戰数值缺失或无效")
    return value


def _object(value):
    if (not isinstance(value, dict)
            or any(not isinstance(key, str) or key.startswith("_") for key in value)):
        raise ValueError("盛典活躍挑戰回包缺失或不完整")
    return value


def config_path():
    return Path(res_path("festival_quest_cfg.json"))


def load_config():
    with config_path().open(encoding="utf-8") as stream:
        value = json.load(stream)
    if (not isinstance(value, dict) or value.get("schema") != 1
            or not isinstance(value.get("quests"), dict) or not value["quests"]):
        raise ValueError("盛典活躍挑戰客户端任务配置缺失")
    return value["quests"]


def catalog_event(value, activity_bid=BID):
    cli_type, _, _ = QUEST_ROUTES[activity_bid]
    value = _object(value)
    rows = value.get("holiday_list")
    if not isinstance(rows, list):
        raise ValueError("当前活动列表未确认")
    seen, current = set(), None
    for row in rows:
        row = _object(row)
        bid = _integer(row.get("bid"), 1)
        if bid in seen:
            raise ValueError("当前活动列表重复")
        seen.add(bid)
        if bid == activity_bid:
            if (type(row.get("panel_type")) is not int or row["panel_type"] != 102
                    or type(row.get("cli_type")) is not int or row["cli_type"] != cli_type
                    or not isinstance(row.get("title"), str) or not row["title"].strip()):
                raise ValueError("盛典活躍挑戰页面身份不匹配")
            _integer(row.get("camp_id"), 1)
            _integer(row.get("remain_sec"), 1)
            current = dict(row)
    if current is None:
        raise FestivalClosed("盛典活躍挑戰当前未开放，未改领其它活动")
    return current


def quest_rows(value, camp):
    value = _object(value)
    if _integer(value.get("camp_id"), 1) != camp:
        raise ValueError("盛典活躍挑戰批次已变化，未使用其它批次任务")
    rows = value.get("quest_list")
    if not isinstance(rows, list):
        raise ValueError("盛典活躍挑戰任务列表未确认")
    result = {}
    for row in rows:
        row = _object(row)
        ident = _integer(row.get("id"), 1)
        _integer(row.get("finish"), 0, 3)
        _integer(row.get("end_time"))
        _integer(row.get("finish_time"))
        if ident in result or not isinstance(row.get("progress"), list):
            raise ValueError("盛典活躍挑戰任务重复或进度缺失")
        seen = set()
        for progress in row["progress"]:
            progress = _object(progress)
            key = _integer(progress.get("id"), 0, 65535)
            if key in seen:
                raise ValueError("盛典活躍挑戰进度重复")
            seen.add(key)
            _integer(progress.get("finish"), 0, 3)
            for name in ("target", "target_val", "value"):
                _integer(progress.get(name))
        result[ident] = row
    return result


def snapshot(reader, allow_unknown=False, *, activity_bid=BID):
    _, query, _ = QUEST_ROUTES[activity_bid]
    event = catalog_event(reader.send(16601, secs=6), activity_bid)
    rows = quest_rows(reader.send(query, secs=6), event["camp_id"])
    config, aims = load_config(), []
    now = _integer(reader.cli.now(), 1)
    for ident, row in sorted(rows.items()):
        cfg = config.get(f"{event['camp_id']}_{ident}")
        if cfg is None and allow_unknown:
            progress = "、".join(f"{part['value']}/{part['target_val']}" for part in row["progress"])
            status = 3 if row["finish"] != 2 and row["end_time"] and row["end_time"] <= now else row["finish"]
            aims.append({"aim": ident, "status": status,
                         "aim_str": f"任务 {ident}" + (f" ({progress})" if progress else ""),
                         "item_list": [], "end_time": row["end_time"]})
            continue
        if (not isinstance(cfg, dict) or cfg.get("camp_id") != event["camp_id"]
                or cfg.get("id") != ident or type(cfg.get("id")) is not int
                or not isinstance(cfg.get("desc"), str) or not cfg["desc"].strip()
                or not isinstance(cfg.get("title"), str)
                or not isinstance(cfg.get("award"), list) or not cfg["award"]):
            raise ValueError(f"盛典活躍挑戰任务 {ident} 缺少匹配的客户端名称或奖励配置")
        rewards = []
        for item in cfg["award"]:
            if not isinstance(item, list) or len(item) != 2:
                raise ValueError("盛典活躍挑戰奖励配置无效")
            rewards.append({"bid": _integer(item[0], 1), "num": _integer(item[1], 1)})
        progress = "、".join(f"{part['value']}/{part['target_val']}" for part in row["progress"])
        condition = cfg["desc"] + (f" ({progress})" if progress else "")
        status = 3 if row["finish"] != 2 and row["end_time"] and row["end_time"] <= now else row["finish"]
        aims.append({"aim": ident, "status": status, "aim_str": condition,
                     "item_list": rewards, "end_time": row["end_time"]})
    reader.check()
    return {"bid": activity_bid, "route": "festival", "camp_id": event["camp_id"],
            "title": event["title"], "cli_type": event["cli_type"],
            "remain_sec": event["remain_sec"], "finish": 1, "aim_list": aims}


def run_festival(reader, params=None, log=None, *, activity_bid=BID):
    params, log = {} if params is None else params, log or (lambda _: None)
    done, records = 0, []
    try:
        if not isinstance(params, dict):
            raise ValueError("盛典活躍挑戰参数无效")
        dry = params.get("dry_run", False)
        if type(dry) is not bool or type(params.get("allow_closed", False)) is not bool:
            raise ValueError("盛典活躍挑戰预览开关无效")
        maximum = _integer(params.get("max_claim", 60), 0, 200)
        expected_camp = params.get("expected_camp")
        if expected_camp is not None:
            _integer(expected_camp, 1)
        _, query, claim = QUEST_ROUTES[activity_bid]
        current = snapshot(reader, allow_unknown=True, activity_bid=activity_bid)
        camp = current["camp_id"]
        if expected_camp is not None and camp != expected_camp:
            raise ValueError("所选盛典活躍挑戰批次已变化，未领取新批次奖励")
        now = _integer(reader.cli.now(), 1)
        ready = [row["aim"] for row in current["aim_list"] if row["status"] == 1
                 and (row["end_time"] == 0 or row["end_time"] > now)][:maximum]
        records.append({"cmd": query, "camp_id": camp, "ready": ready,
                        "quests": len(current["aim_list"])})
        if dry:
            return TaskResult(True, 0, f"{current['title']}：可领 {len(ready)} 项，未执行",
                              records, skipped=True)
        for ident in ready:
            reader.check()
            row = next(row for row in current["aim_list"] if row["aim"] == ident)
            now = _integer(reader.cli.now(), 1)
            if row["status"] != 1 or (row["end_time"] and row["end_time"] <= now):
                raise ValueError("待领奖励状态已变化或过期，未继续领取")
            record = {"cmd": claim, "camp_id": camp, "id": ident,
                      "end_time": row["end_time"], "confirmed": False}
            records.append(record)
            reply = _object(reader.send(claim, {"id": ident}, secs=6))
            if (_integer(reply.get("code"), 0, 255) != 1
                    or _integer(reply.get("id"), 1) != ident):
                raise ValueError("盛典活躍挑戰领取被拒绝或身份不符，未重发")
            fresh = snapshot(reader, allow_unknown=True, activity_bid=activity_bid)
            if (fresh["camp_id"] != camp
                    or not any(row["aim"] == ident and row["status"] == 2
                               and row["end_time"] == record["end_time"]
                               for row in fresh["aim_list"])):
                raise ValueError("盛典活躍挑戰同批次已领状态未独立确认，未重发")
            record["confirmed"] = True
            done += 1
            current = fresh
        detail = f"{current['title']}：独立确认领取 {done} 项"
        log("  " + detail)
        return TaskResult(True, done, detail, records, idle=done == 0)
    except Exception as error:
        if isinstance(error, FestivalClosed) and params.get("allow_closed", False):
            return TaskResult(True, 0, "盛典活躍挑戰当前未开放，未执行领取",
                              [{"cmd": 16601, "closed": True}], idle=True)
        detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
        return TaskResult(False, done, "盛典活躍挑戰未完成：" + detail + "；未重发", records)
