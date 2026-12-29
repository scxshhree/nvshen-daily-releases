"""Cycle categories: native two-day exploration and read-only other categories."""

from copy import deepcopy
import json
from pathlib import Path
import time

from daily_rewards_runtime import _PinnedClaimSession, _error
from query_runtime import validate_fields
from task_registry import TaskResult

KINDS = {
    "daily": "reset_daily", "two_day": "reset_2day", "three_day": "reset_3day",
    "weekly": "reset_weekly", "biweekly": "reset_biweekly", "season": "reset_season",
}
READS = frozenset({11320, 20200, 20600, 21300, 23900, 24204, 24300, 24312,
                   24900, 24952, 25000, 25200, 25600, 28602, 29620})
FRONTEND_NAMES = {
    "planesafk": "星際開拓", "fruit_treasure": "模因戰令", "adventure": "隕落迷宮",
    "crossarena": "跨服競技", "guildwar": "公會戰", "elitematch": "精英賽",
    "arena": "競技場", "endless_trail": "無盡試煉", "element": "陣營秘境",
    "heaven": "遺跡探索", "guildboss": "公會副本",
}


def catalog_rows(kind, codec):
    import reset_catalog as RC
    value = json.loads(Path(RC.RESET_FILE).read_text(encoding="utf-8"))
    if kind not in KINDS or not isinstance(value, dict) or not isinstance(value.get(kind), list):
        raise ValueError("重置周期目录缺失、损坏或分类未知")
    rows, names = [], set()
    for raw in value[kind]:
        if kind == "two_day" and isinstance(raw, dict) and raw.get("module") == "planes":
            continue
        if (not isinstance(raw, dict) or not isinstance(raw.get("system"), str)
                or not raw["system"].strip() or raw["system"] in names
                or not isinstance(raw.get("module"), str)
                or not isinstance(raw.get("cmds"), list)
                or any(type(cmd) is not int or cmd <= 0 for cmd in raw["cmds"])
                or len(set(raw["cmds"])) != len(raw["cmds"])):
            raise ValueError("重置目录系统或查询身份无效")
        names.add(raw["system"])
        row = deepcopy(raw)
        row["catalogSystem"] = row["system"]
        if row["module"] == "planes":
            row["system"] = "位面副本旧目录"
        if row["module"] in FRONTEND_NAMES:
            suffix = row["system"].partition("·")[2]
            row["system"] = FRONTEND_NAMES[row["module"]] + ("·" + suffix if suffix else "")
        if row["cmds"] == [24952]:
            row["system"] = "王者之證"
        commands = row["cmds"]
        if row["module"] == "planesafk" and commands == [28600]:
            commands = [28602]
            row["correctedLegacyAction"] = 28600
        if row["module"] == "planes" and commands == [23100]:
            commands = []
            row["referenceReason"] = "旧版位面目录；当前玩法入口使用星際開拓，未发送旧查询"
        if any(cmd not in READS or codec.send.get(str(cmd)) != []
               or not codec.recv.get(str(cmd)) for cmd in commands):
            raise ValueError("重置目录含未确认的只读协议，未发送任何请求")
        row["queries"] = commands
        row["status"] = "pending" if commands else "catalog-reference"
        if not commands:
            row.setdefault("referenceReason", "仅有周期目录依据，没有已确认的当前状态查询")
        rows.append(row)
    return rows


def validate_reply(codec, command, reply):
    if command not in READS:
        raise ValueError("不是重置状态只读协议")
    validate_fields(codec.recv[str(command)], reply)
    if command == 11320 and reply["result"] != 1:
        raise ValueError("通天塔状态查询被拒绝")
    if command == 24312 and reply["code"] not in (0, 1):
        raise ValueError("天梯开放状态未知")
    return reply


def run_two_day(bot, ctx=None, log=None):
    """Run the current exploration engines, never the retired planes catalog."""
    import daily_plus as DP
    import task_feature as TF
    import task_config as TC
    from query_runtime import QueryReader
    ctx, log = ctx or {}, log or (lambda _: None)
    try:
        params = deepcopy(ctx["params"] if "params" in ctx else TC.load_params())
        if not isinstance(params, dict):
            raise ValueError("任务参数必须是对象")
        options = params.get("reset_2day", {})
        if (not isinstance(options, dict) or type(options.get("dry_run", False)) is not bool):
            raise ValueError("每2天预览开关无效")
        for key in DP.PLUS_KEYS:
            if not isinstance(params.setdefault(key, {}), dict):
                raise ValueError("探索单项设置无效")
        dry = options.get("dry_run", False)
        if dry:
            for key in DP.PLUS_KEYS:
                params[key]["dry_run"] = True
        stopped = ctx.get("stop") or (lambda: False)
        reader = QueryReader(TF.make_r(bot, log), stopped)
        reader.check()
        client = reader.client
        day = (client.now() + 28800) // 86400
        identity = deepcopy(getattr(bot, "role", None))
    except Exception as error:
        return TaskResult(False, 0, "每2天探索未启动：" + _error(error))

    def check():
        reader.check()
        return ((client.now() + 28800) // 86400 != day
                or getattr(bot, "role", None) != identity
                or getattr(bot, "cli", None) is not client
                or bool(getattr(client, "_transport_err", None)))

    result = DP.run_plus(bot, dict(ctx, params=params, stop=check), log=log)
    records = [{"kind": "two-day-exploration", "states": result["states"]}]
    done = 0
    for key, operation in result["results"].items():
        done += operation.done
        records.append({"key": key, "ok": operation.ok, "done": operation.done,
                        "detail": operation.detail, "skipped": operation.skipped,
                        "verification": operation.replies})
    detail = "；".join("%s：%s" % (result["states"].get(key, {}).get("name", key), operation.detail)
                      for key, operation in result["results"].items())
    return TaskResult(result["ok"], done, detail or result["msg"], records,
                      skipped=dry and result["ok"],
                      idle=result["ok"] and done == 0 and not dry)


def run_reset(reader, kind, log=None, stop=None):
    log = log or (lambda _: None)
    summary = {"kind": "reset-query", "category": kind, "confirmedQueries": 0,
               "referenceSystems": [], "systems": [], "queryCommands": [],
               "mutations": 0, "liveResetTransitionVerified": False}
    records = [summary]
    try:
        session = _PinnedClaimSession(reader, stop, "重置状态")
        rows = catalog_rows(kind, session.reader.client.codec)
        summary["systems"] = rows
        summary["referenceSystems"] = [row["system"] for row in rows if not row["queries"]]
        commands = list(dict.fromkeys(cmd for row in rows for cmd in row["queries"]))
        summary["queryCommands"] = commands
        now = getattr(session.reader.client, "now", time.time)
        day = int(now() + 28800) // 86400
        values = {}
        for command in commands:
            session.check()
            if int(now() + 28800) // 86400 != day:
                raise ValueError("重置查询已经跨日，未混用前后状态")
            record = {"cmd": command, "vals": {}, "reply": None, "confirmed": False}
            records.append(record)
            reply = session.reader.send(command, {}, secs=6)
            record["reply"] = deepcopy(reply)
            record["observedAt"] = now()
            session.check()
            if int(now() + 28800) // 86400 != day:
                raise ValueError("重置查询已经跨日，当前回包未确认")
            validate_reply(session.reader.client.codec, command, reply)
            values[command] = reply
            record["confirmed"] = True
            summary["confirmedQueries"] += 1
        for row in rows:
            if row["queries"]:
                row["status"] = "query-confirmed"
                row["observedFields"] = {
                    str(cmd): {key: value for key, value in values[cmd].items()
                               if isinstance(value, (str, int))}
                    for cmd in row["queries"]}
                log("  " + row["system"] + "：当前状态已查询；周期说明仅作参考")
            else:
                log("  " + row["system"] + "：仅目录参考，未查询当前状态")
        detail = (f"确认{summary['confirmedQueries']}个只读查询，"
                  f"{len(summary['referenceSystems'])}个系统仅目录参考；未领奖、移动或战斗")
        return TaskResult(True, 0, detail, records,
                          idle=not commands, skipped=not commands and bool(rows))
    except Exception as error:
        return TaskResult(False, 0, "重置状态查询未完成：" + _error(error), records)
