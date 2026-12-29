"""Free point-gold and online rewards, confirmed by fresh authoritative state."""

from nvshen_bot import ONLINE_TIERS
from task_registry import TaskResult


def _mapping(value):
    if not isinstance(value, dict) or value.get("_dec_err") or value.get("_trailing"):
        raise ValueError("奖励回包缺失或不完整，未重发")
    return value


def _uint(value, upper=0xffffffff):
    if type(value) is not int or not 0 <= value <= upper:
        raise ValueError("奖励状态数值无效")
    return value


def online_state(reply):
    value = _mapping(reply)
    seconds = _uint(value.get("time"))
    if not isinstance(value.get("list"), list):
        raise ValueError("線上獎勵已领列表无效")
    known = {need for _, need in ONLINE_TIERS}
    claimed = set()
    for row in value["list"]:
        need = _uint(_mapping(row).get("time"))
        if need not in known or need in claimed or need > seconds:
            raise ValueError("線上獎勵已领档位未知、重复或时间不符")
        claimed.add(need)
    return seconds, claimed


def online_plan(reply):
    seconds, claimed = online_state(reply)
    # Requests use the index; the claimed list and acknowledgement use seconds.
    return [(10927, {"time": index}, f"線上獎勵第 {index} 档")
            for index, need in ONLINE_TIERS if seconds >= need and need not in claimed]


def point_state(reply):
    value = _mapping(reply)
    _uint(value.get("ref_time"))
    if _uint(value.get("camp_type"), 255) not in (0, 1):
        raise ValueError("點金面板类型未知")
    if not isinstance(value.get("list"), list):
        raise ValueError("點金列表无效")
    rows = {}
    for row in value["list"]:
        row = _mapping(row)
        identity = _uint(row.get("id"), 255)
        if identity not in (1, 2, 3) or identity in rows:
            raise ValueError("點金档位未知或重复")
        for field, bound in (("price", 65535), ("gain", 0xffffffff),
                             ("num", 255), ("max", 255)):
            _uint(row.get(field), bound)
        if row["num"] > row["max"]:
            raise ValueError("點金已用次数超出上限")
        rows[identity] = row
    # ConvertData.data_exchange: id1 is free, at most three uses per refresh.
    if (set(rows) != {1, 2, 3} or rows[1]["price"] != 0 or rows[1]["max"] > 3
            or rows[1]["gain"] <= 0):
        raise ValueError("免费點金价格、次数或收益未确认，未操作")
    return value, rows


class _RewardSession:
    def __init__(self, r, stop):
        self.r = r
        self.stop = stop or (lambda: False)
        self.client = getattr(r, "cli", None)

    def check(self):
        if self.stop() or getattr(self.r, "cli", None) is not self.client:
            raise RuntimeError("奖励任务已停止或连接变化，未继续操作")

    def query(self, command, values=None):
        self.check()
        value = self.r.send(command, values or {}, secs=6)
        self.check()
        return _mapping(value)


def _options(params, fields):
    ps = {} if params is None else params
    if not isinstance(ps, dict) or any(
            field in ps and type(ps[field]) is not bool for field in fields):
        raise ValueError("奖励任务开关必须为明确的布尔值")
    return ps


def _error(error):
    return str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__


def daily_gift_state(reply):
    value = _mapping(reply)
    if (any(not isinstance(key, str) or key.startswith("_") for key in value)
            or type(value.get("status")) is not int or value["status"] not in (0, 1)):
        raise ValueError("每日禮包状态无效，未领取")
    # WelfareModel / DailyGiftPanel show the free reward red point for status 0.
    return value["status"]


def _clean_reward(reply):
    value = _mapping(reply)
    if any(not isinstance(key, str) or key.startswith("_") for key in value):
        raise ValueError("奖励回包含无效字段，未继续")
    return value


class _PinnedClaimSession:
    def __init__(self, r, stop, name):
        from query_runtime import QueryReader
        self.reader = QueryReader(r, stop)
        self.bot = self.reader.bot
        self.identity = tuple((getattr(self.bot, "role", {}) or {}).get(key)
                              for key in ("rid", "srv_id", "name"))
        self.name, self.records = name, []

    def check(self):
        self.reader.check()
        if (getattr(self.reader.client, "_transport_err", None)
                or self.identity != tuple((getattr(self.bot, "role", {}) or {}).get(key)
                                          for key in ("rid", "srv_id", "name"))):
            raise RuntimeError(f"{self.name}连接异常或角色变化，未继续操作")

    def query(self, command, values=None):
        self.check()
        record = {"cmd": command, "vals": dict(values or {}), "reply": None, "confirmed": False}
        self.records.append(record)
        reply = self.reader.send(command, values or {}, secs=6)
        record["reply"] = reply
        self.check()
        return _clean_reward(reply)


HELPER_KEYS = (
    "fp_switch", "dj_1", "dj_2", "dj_3", "tower_sweep", "guild_dun_sweep",
    "guild_donate", "egg_switch", "dungeon_sweep_1", "dungeon_sweep_2",
    "dungeon_sweep_3", "dungeon_sweep_4", "dungeon_sweep_5",
)
HELPER_GROUPS = (
    ("自動贈領友情點", ("fp_switch",)),
    ("金幣點金", ("dj_1", "dj_2", "dj_3")),
    ("通天塔掃蕩", ("tower_sweep",)),
    ("公會副本", ("guild_dun_sweep",)),
    ("公會捐獻", ("guild_donate",)),
    ("自動收取並鑒定科研箱", ("egg_switch",)),
    ("金幣副本", ("dungeon_sweep_1",)),
    ("經驗副本", ("dungeon_sweep_2",)),
    ("夥伴副本", ("dungeon_sweep_3",)),
    ("星艦副本", ("dungeon_sweep_4",)),
    ("芯片副本", ("dungeon_sweep_5",)),
)


def helper_options(params=None):
    from task_config import defaults
    ps = _options(params, ("dry_run",))
    # Explicit partial maps historically mean all omitted actions are off.
    values = defaults("helper") if not ps else ps
    result = {}
    for key in HELPER_KEYS:
        value = values.get(key, 0)
        if key in ("tower_sweep", "guild_dun_sweep") or key.startswith("dungeon_sweep_"):
            valid = type(value) is int and 0 <= value <= 10
        else:
            valid = type(value) is bool or type(value) is int and value in (0, 1)
        if not valid:
            raise ValueError("小助手开关或扫荡次数无效，未发送")
        result[key] = int(value)
    return result, ps.get("dry_run", False)


def helper_result(codec, reply, options):
    from copy import deepcopy
    value = deepcopy(_typed_reward_reply(codec, 10980, reply))
    if len(value["results"]) != len(HELPER_GROUPS):
        raise ValueError("小助手必须返回原生11类结果，不是13个开关逐项回包")
    rows = []
    for index, ((name, keys), item) in enumerate(zip(HELPER_GROUPS, value["results"])):
        code, awards = item["code"], item["item_list"]
        if code not in ((0, 1, 2) if index in (3, 5) else (0, 1)):
            raise ValueError("小助手结果码未知，未重发")
        if any(award["item_bid"] == 0 or award["item_num"] == 0 for award in awards):
            raise ValueError("小助手产出道具或数量无效，未重发")
        enabled = any(options[key] for key in keys)
        # The native source-box row treats code2 as no available box/slot.
        successful = code == 1 or index == 5 and code == 2
        if awards and (not enabled or not successful):
            raise ValueError("小助手未勾选项或失败项出现产出，结果未确认")
        rows.append(dict(item, name=name, enabled=enabled,
                         successful=successful, productive=bool(awards)))
    return rows


def run_helper(r, params=None, log=None, stop=None):
    import time
    session = _PinnedClaimSession(r, stop, "小助手")
    summary = {"kind": "native-helper", "serverResultValidated": False, "categories": []}
    records = [summary]
    log = log or (lambda _: None)
    try:
        options, preview = helper_options(params)
        summary["options"] = options
        if preview:
            return TaskResult(True, 0, "小助手仅预览，未发送执行请求", records, skipped=True)
        if not any(options.values()):
            return TaskResult(True, 0, "小助手未勾选任何执行项，未发送请求", records, idle=True)
        started = time.monotonic()
        reply = session.query(10980, {"args": [{"key": key, "val": options[key]}
                                             for key in HELPER_KEYS]})
        summary["requestSeconds"] = round(time.monotonic() - started, 3)
        rows = helper_result(session.reader.client.codec, reply, options)
        summary.update(serverResultValidated=True, categories=rows)
        productive = [row for row in rows if row["productive"]]
        failed = [row for row in rows if row["enabled"] and not row["successful"]]
        for row in rows:
            if row["enabled"]:
                state = ("有产出" if row["productive"] else "已就绪") if row["successful"] else (
                    "请先手动挑战记录伤害" if row["code"] == 2 else "所需资源不足，执行失败")
                log(f"  小助手 {row['name']}：{state}")
        detail = f"小助手收到11类结果，{len(productive)}类有产出"
        if failed:
            detail += "；未完成：" + "、".join(row["name"] for row in failed) + "；未重发"
        return TaskResult(not failed, len(productive), detail, [summary] + session.records,
                          idle=not failed and not productive)
    except Exception as error:
        return TaskResult(False, 0, "小助手未确认：" + _error(error),
                          [summary] + session.records)


def _typed_reward_reply(codec, command, reply):
    from query_runtime import validate_fields
    fields = codec.recv.get(str(command))
    if not isinstance(fields, list) or not fields:
        raise ValueError("奖励协议结构缺失")
    validate_fields(fields, reply)
    return reply


def hallows_task_rules():
    import json
    from pathlib import Path
    from paths import res_path
    value = json.loads(Path(res_path("hallows_task_cfg.json")).read_text(encoding="utf-8"))
    if value.get("schema") != 1:
        raise ValueError("聖器任务配置缺失")
    result = {}
    for name in ("tasks", "magic"):
        rows = value.get(name)
        if not isinstance(rows, dict) or not rows:
            raise ValueError("聖器任务配置为空")
        result[name] = {}
        for key, row in rows.items():
            if (not key.isdecimal() or not isinstance(row, dict)
                    or type(row.get("id")) is not int or row["id"] != int(key)
                    or not 0 < row["id"] <= 0xffffffff
                    or type(row.get("hallowsId")) is not int or not 0 < row["hallowsId"] <= 0xffffffff
                    or type(row.get("target")) is not int or not 0 < row["target"] <= 0xffffffff
                    or not isinstance(row.get("title"), str) or not row["title"]
                    or not isinstance(row.get("awards"), list) or not row["awards"]
                    or any(not isinstance(award, list) or len(award) != 2
                           or any(type(item) is not int or not 0 < item <= 0xffffffff
                                  for item in award) for award in row["awards"])):
                raise ValueError("聖器任务身份、目标或奖励配置无效")
            result[name][row["id"]] = dict(row)
    return result


def hallows_task_state(codec, command, reply, rules=None):
    from copy import deepcopy
    if command not in (24120, 24128):
        raise ValueError("未知聖器任务查询")
    value = deepcopy(_typed_reward_reply(codec, command, reply))
    rules = hallows_task_rules() if rules is None else rules
    known = rules["tasks" if command == 24120 else "magic"]
    seen = set()
    for row in value["list"]:
        ident = row["id"]
        if ident not in known or ident in seen or row["finish"] not in (0, 1, 2):
            raise ValueError("聖器任务身份未知、重复或状态无效")
        seen.add(ident)
        if row["finish"] == 1 and (
                row["target_val"] != known[ident]["target"] or row["value"] < row["target_val"]):
            raise ValueError("聖器可领任务的目标或已完成进度未确认")
    value["list"].sort(key=lambda row: row["id"])
    return value


def hallows_task_ready(state):
    return [(command, row["id"]) for key, command in (("tasks", 24122), ("magic", 24130))
            for row in state[key]["list"] if row["finish"] == 1]


def hallows_task_expected(before, command, ident):
    from copy import deepcopy
    if (command, ident) not in hallows_task_ready(before):
        raise ValueError("聖器任务不是当前可领条目，未提交")
    result = deepcopy(before)
    key = "tasks" if command == 24122 else "magic"
    next(row for row in result[key]["list"] if row["id"] == ident)["finish"] = 2
    return result


def run_hallows_tasks(r, params=None, log=None, stop=None):
    from datetime import datetime, timedelta, timezone
    session = _PinnedClaimSession(r, stop, "聖器")
    summary = {"kind": "hallows-task-rewards", "confirmedClaims": 0,
               "taskClaims": 0, "magicClaims": 0, "remaining": 0}
    done, log = 0, log or (lambda _: None)
    day = datetime.now(timezone(timedelta(hours=8))).date()

    def check():
        session.check()
        if datetime.now(timezone(timedelta(hours=8))).date() != day:
            raise RuntimeError("聖器任务已经跨日，未继续提交")

    def snapshot():
        check()
        value = {key: hallows_task_state(codec, command, session.query(command), rules)
                 for key, command in (("tasks", 24120), ("magic", 24128))}
        check()
        return value

    try:
        ps = _options(params, ("submit", "dry_run"))
        maximum = ps.get("max_claim", 24)
        if type(maximum) is not int or not 0 <= maximum <= 50:
            raise ValueError("聖器本轮提交上限必须为0至50")
        codec, rules = session.reader.client.codec, hallows_task_rules()
        before = snapshot()
        summary["lastState"] = before
        preview = ps.get("dry_run", False) or not ps.get("submit", True) or maximum == 0
        ready, submitted = hallows_task_ready(before), set()
        while ready and not preview and done < maximum:
            command, ident = ready[0]
            check()
            if (command, ident) in submitted:
                raise ValueError("聖器已确认任务重新出现，未重复提交")
            reply = session.query(command, {"id": ident})
            record = session.records[-1]
            record["before"] = before
            _typed_reward_reply(codec, command, reply)
            if reply["code"] != 1:
                raise ValueError("聖器任务提交被拒绝，未重发或继续")
            after = snapshot()
            record["after"] = after
            if after != hallows_task_expected(before, command, ident):
                raise ValueError("聖器提交后状态未确认目标1变2，未重发或继续")
            record["confirmed"] = True
            submitted.add((command, ident))
            done += 1
            summary["confirmedClaims"] = done
            summary["taskClaims" if command == 24122 else "magicClaims"] += 1
            before = after
            summary["lastState"] = before
            title = rules["tasks" if command == 24122 else "magic"][ident]["title"]
            log(f"  聖器{'幻化' if command == 24130 else ''}任务「{title}」已独立确认")
            ready = hallows_task_ready(before)
        summary["remaining"] = len(ready)
        detail = (f"聖器确认提交{summary['taskClaims']}项任务、{summary['magicClaims']}项幻化任务；"
                  "不激活、升级或消耗材料")
        if ready:
            detail += f"；仍有{len(ready)}项可领" + ("（仅查看）" if preview else "（本轮已达上限）")
        return TaskResult(True, done, detail, [summary] + session.records,
                          skipped=preview, idle=not preview and done == 0 and not ready)
    except Exception as error:
        return TaskResult(False, done, "聖器任务未完成：" + _error(error),
                          [summary] + session.records)


def lucky_reward_rules():
    import json
    from pathlib import Path
    from paths import res_path
    value = json.loads(Path(res_path("lucky_reward_cfg.json")).read_text(encoding="utf-8"))
    if value.get("schema") != 1 or set(value.get("pages", {})) != {"1", "2"}:
        raise ValueError("幸運轉盤奖励配置缺失")
    result = {}
    for page, rows in value["pages"].items():
        if not isinstance(rows, dict) or not rows:
            raise ValueError("幸運轉盤奖励档位为空")
        result[int(page)] = {}
        for ident, row in rows.items():
            if (not ident.isdecimal() or not isinstance(row, dict)
                    or type(row.get("id")) is not int or row["id"] != int(ident)
                    or not 0 < row["id"] <= 0xffffffff
                    or type(row.get("threshold")) is not int
                    or not 0 < row["threshold"] <= 0xffffffff
                    or not isinstance(row.get("awards"), list) or not row["awards"]
                    or any(not isinstance(award, list) or len(award) != 2
                           or any(type(item) is not int or not 0 < item <= 0xffffffff
                                  for item in award) for award in row["awards"])):
                raise ValueError("幸運轉盤奖励身份、门槛或内容无效")
            result[int(page)][row["id"]] = dict(row)
        thresholds = [row["threshold"] for row in result[int(page)].values()]
        if len(thresholds) != len(set(thresholds)):
            raise ValueError("幸運轉盤奖励门槛重复")
    return result


def lucky_reward_state(codec, reply, rules=None):
    from copy import deepcopy
    value = deepcopy(_typed_reward_reply(codec, 16637, reply))
    rules = lucky_reward_rules() if rules is None else rules
    seen = set()
    for page in value["dial_data"]:
        kind = page["type"]
        if kind not in rules or kind in seen:
            raise ValueError("幸運轉盤页面未知或重复")
        seen.add(kind)
        claimed = [row["lucky"] for row in page["lucky_award"]]
        if len(set(claimed)) != len(claimed) or any(ident not in rules[kind] for ident in claimed):
            raise ValueError("幸運轉盤已领档位未知或重复")
        positions = [row["pos"] for row in page["rand_lists"]]
        if len(set(positions)) != len(positions):
            raise ValueError("幸運轉盤奖池位置重复")
        page["lucky_award"].sort(key=lambda row: row["lucky"])
        page["rand_lists"].sort(key=lambda row: row["pos"])
    value["dial_data"].sort(key=lambda row: row["type"])
    return value


def lucky_reward_ready(state, rules=None):
    rules = lucky_reward_rules() if rules is None else rules
    return [(page["type"], ident) for page in state["dial_data"]
            for ident, rule in sorted(rules[page["type"]].items())
            if page["lucky"] >= rule["threshold"]
            and ident not in {row["lucky"] for row in page["lucky_award"]}]


def lucky_reward_identity(state):
    from copy import deepcopy
    result = deepcopy(state)
    # Native 16641 updates public draw logs independently of personal rewards.
    for page in result["dial_data"]:
        page.pop("log_list")
    return result


def lucky_reward_expected(before, page, ident):
    from copy import deepcopy
    if (page, ident) not in lucky_reward_ready(before):
        raise ValueError("幸運轉盤不是当前已达标未领档位")
    result = deepcopy(before)
    target = next(row for row in result["dial_data"] if row["type"] == page)
    rules = lucky_reward_rules()[page]
    final = max(rules, key=lambda key: rules[key]["threshold"])
    if ident == final:
        if {row["lucky"] for row in target["lucky_award"]} != set(rules) - {final}:
            raise ValueError("幸運轉盤本轮其他进度奖励尚未领齐，未领取末档")
        target["lucky"] -= rules[final]["threshold"]
        target["lucky_award"] = []
    else:
        target["lucky_award"].append({"lucky": ident})
    target["lucky_award"].sort(key=lambda row: row["lucky"])
    return result


def run_lucky_rewards(r, params=None, log=None, stop=None):
    from datetime import datetime, timedelta, timezone
    session = _PinnedClaimSession(r, stop, "幸運轉盤")
    summary = {"kind": "lucky-progress-rewards", "confirmedClaims": 0, "remaining": 0}
    done, log = 0, log or (lambda _: None)
    day = datetime.now(timezone(timedelta(hours=8))).date()

    def check():
        session.check()
        if datetime.now(timezone(timedelta(hours=8))).date() != day:
            raise RuntimeError("幸運轉盤已跨日，未继续领取")

    def snapshot():
        check()
        value = lucky_reward_state(codec, session.query(16637), rules)
        check()
        return value

    try:
        ps = _options(params, ("claim", "dry_run"))
        maximum = ps.get("max_claim", 10)
        if type(maximum) is not int or not 0 <= maximum <= 50:
            raise ValueError("幸運轉盤本轮领取上限必须为0至50")
        codec, rules = session.reader.client.codec, lucky_reward_rules()
        before = snapshot()
        summary["lastState"] = before
        preview = ps.get("dry_run", False) or not ps.get("claim", True) or maximum == 0
        ready, submitted = lucky_reward_ready(before, rules), set()
        while ready and not preview and done < maximum:
            page, ident = ready[0]
            cycle = next(row["lucky"] for row in before["dial_data"] if row["type"] == page)
            token = (page, ident, cycle)
            check()
            if token in submitted:
                raise ValueError("幸運轉盤已领档位重新出现，未重复领取")
            expected = lucky_reward_expected(before, page, ident)
            reply = session.query(16640, {"type": page, "id": ident})
            record = session.records[-1]
            record["before"] = before
            _typed_reward_reply(codec, 16640, reply)
            if reply["code"] != 1 or reply["type"] != page:
                raise ValueError("幸運轉盤领取被拒绝或页面不符，未重发")
            after = snapshot()
            record["after"] = after
            if lucky_reward_identity(after) != lucky_reward_identity(expected):
                raise ValueError("幸運轉盤新状态未确认仅目标档位变为已领，未重发")
            record["confirmed"] = True
            submitted.add(token)
            done += 1
            summary["confirmedClaims"] = done
            before = after
            summary["lastState"] = before
            log(f"  {'幸運轉盤' if page == 1 else '高級轉盤'}"
                f"{rules[page][ident]['threshold']}点进度奖励已独立确认")
            ready = lucky_reward_ready(before, rules)
        summary["remaining"] = len(ready)
        detail = f"幸運轉盤确认领取{done}档进度奖励；不抽奖、不刷新"
        if ready:
            detail += f"；仍有{len(ready)}档可领" + ("（仅查看）" if preview else "（本轮已达上限）")
        return TaskResult(True, done, detail, [summary] + session.records,
                          skipped=preview, idle=not preview and done == 0 and not ready)
    except Exception as error:
        return TaskResult(False, done, "幸運轉盤奖励未完成：" + _error(error),
                          [summary] + session.records)


def privilege_market_state(codec, reply):
    value = _typed_reward_reply(codec, 24502, reply)
    rows = {}
    for row in value["list"]:
        if row["id"] <= 0 or row["id"] in rows or row["status"] not in (0, 1):
            raise ValueError("特權商城商品身份或购买状态无效")
        rows[row["id"]] = dict(row)
    return rows


def fund_catalog_state(codec, reply):
    value = _typed_reward_reply(codec, 24700, reply)
    rows = {}
    for row in value["ids"]:
        if (row["id"] <= 0 or row["id"] in rows or row["status"] not in (0, 1, 2, 3)
                or row["show"] not in (0, 1)):
            raise ValueError("成長基金目录身份或状态无效")
        rows[row["id"]] = dict(row)
    return rows


def fund_detail_state(codec, reply, ident=None):
    value = _typed_reward_reply(codec, 24701, reply)
    if (value["id"] <= 0 or ident is not None and value["id"] != ident
            or value["status"] not in (0, 1, 2, 3)):
        raise ValueError("成長基金条目身份或领取状态不匹配")
    if value["status"] in (1, 2) and (
            value["group_id"] <= 0 or value["current_day"] <= 0 or value["endtime"] <= 0):
        raise ValueError("成長基金当前奖励期数或累计天数未确认")
    return dict(value)


def run_privilege_market(r, params=None, log=None, stop=None):
    session = _PinnedClaimSession(r, stop, "特權商城")
    try:
        ps = _options(params, ("dry_run",))
        rows = privilege_market_state(session.reader.client.codec, session.query(24502))
        return TaskResult(True, 0, f"特權商城确认 {len(rows)} 项；仅查询，不购买或领取",
                          session.records, skipped=ps.get("dry_run", False),
                          idle=not ps.get("dry_run", False))
    except Exception as error:
        return TaskResult(False, 0, _error(error), session.records)


def run_funds(r, params=None, log=None, stop=None):
    session = _PinnedClaimSession(r, stop, "成長基金")
    log = log or (lambda _: None)
    done, checked, remaining = 0, 0, []
    try:
        ps = _options(params, ("dry_run",))
        maximum = ps.get("max_claim", 5)
        if type(maximum) is not int or not 0 <= maximum <= 50:
            raise ValueError("成長基金每轮领取上限无效")
        codec = session.reader.client.codec
        catalog = fund_catalog_state(codec, session.query(24700))
        if len(catalog) > 50:
            raise ValueError("成長基金目录超出本轮核查上限，未领取")
        preview = ps.get("dry_run", False) or maximum == 0
        for ident in sorted(catalog):
            before = fund_detail_state(codec, session.query(24701, {"id": ident}), ident)
            checked += 1
            if before["status"] != 1:
                continue
            if before["endtime"] <= session.reader.client.now():
                raise ValueError("成長基金奖励期已结束但仍显示可领，未提交")
            if preview or done >= maximum:
                remaining.append(ident)
                continue
            reply = session.query(24702, {"id": ident})
            record = session.records[-1]
            record["before"] = before
            _typed_reward_reply(codec, 24702, reply)
            if reply["code"] != 1:
                raise ValueError("成長基金领取被拒绝，未重发或领取后续项")
            after = fund_detail_state(codec, session.query(24701, {"id": ident}), ident)
            record["after"] = after
            if after != dict(before, status=2):
                raise ValueError("成長基金领取后状态、累计天数或期数未确认，未继续")
            record["confirmed"] = True
            done += 1
            log(f"  成長基金 {ident} 当前奖励已独立确认")
        if done:
            fresh_catalog = fund_catalog_state(codec, session.query(24700))
            if set(fresh_catalog) != set(catalog):
                raise ValueError("成長基金领取后目录已变化，已确认部分保留")
        detail = f"成長基金确认领取 {done} 项，检查 {checked} 项；不购买基金"
        if remaining:
            detail += f"；仍有 {len(remaining)} 项可领" + ("（仅预览）" if preview else "（本轮已达上限）")
        return TaskResult(True, done, detail, session.records, skipped=preview,
                          idle=not preview and done == 0 and not remaining)
    except Exception as error:
        return TaskResult(False, done, _error(error), session.records)


def elite_rank_rules():
    import json
    from pathlib import Path
    from paths import res_path
    value = json.loads(Path(res_path("battlepass_cfg.json")).read_text(encoding="utf-8"))
    if value.get("schema") != 1 or not isinstance(value.get("rankLevels"), dict):
        raise ValueError("精英賽段位奖励配置缺失")
    result = {}
    for key, row in value["rankLevels"].items():
        if (not key.isdecimal() or not isinstance(row, dict)
                or type(row.get("id")) is not int or not 0 < row["id"] <= 65535
                or row["id"] != int(key) or not isinstance(row.get("name"), str)
                or not row["name"] or not isinstance(row.get("award"), list)):
            raise ValueError("精英賽段位配置身份无效")
        for award in row["award"]:
            if (not isinstance(award, list) or len(award) != 2
                    or any(type(item) is not int or not 0 < item <= 0xffffffff for item in award)):
                raise ValueError("精英賽段位奖励配置无效")
        result[row["id"]] = dict(row)
    if not result:
        raise ValueError("精英賽段位配置为空")
    return result


def _elite_rank_rows(rows, rules):
    result = {}
    for row in rows:
        ident = row["lev"]
        if ident not in rules or ident in result or row["flag"] not in (0, 1, 2):
            raise ValueError("精英賽段位奖励身份或状态无效")
        if row["flag"] == 1 and not rules[ident]["award"]:
            raise ValueError("精英賽可领段位没有本地奖励配置，未提交")
        result[ident] = row["flag"]
    return result


def elite_rank_state(codec, reply, rules=None):
    from copy import deepcopy
    value = deepcopy(_typed_reward_reply(codec, 24900, reply))
    rules = elite_rank_rules() if rules is None else rules
    if value["lev"] not in rules and value["lev"] != 0:
        raise ValueError("精英賽当前段位配置未知")
    if value["is_king"] not in (0, 1) or value["rmb_status"] not in (0, 1):
        raise ValueError("精英賽身份或特权状态无效")
    rows = _elite_rank_rows(value["lev_reward"], rules)
    if value["period"] == 0 and any(flag == 1 for flag in rows.values()):
        raise ValueError("精英賽可领奖期数未确认")
    value["lev_reward"].sort(key=lambda row: row["lev"])
    return value


def elite_rank_confirmed(codec, before, reply, after, ident, rules=None):
    rules = elite_rank_rules() if rules is None else rules
    before, after = (elite_rank_state(codec, item, rules) for item in (before, after))
    _typed_reward_reply(codec, 24915, reply)
    expected = _elite_rank_rows(before["lev_reward"], rules)
    if expected.get(ident) != 1 or reply["code"] != 1:
        return False
    expected[ident] = 2
    pinned = ("period", "start_time", "end_time", "lev", "score", "is_king", "zone_id",
              "day_combat_count", "day_buy_count", "rmb_status")
    return (all(before[key] == after[key] for key in pinned)
            and _elite_rank_rows(reply["lev_reward"], rules) == expected
            and _elite_rank_rows(after["lev_reward"], rules) == expected)


def elite_countdown_snapshot_matches(codec, command, before, after, elapsed):
    import math
    if (type(elapsed) not in (int, float) or not math.isfinite(elapsed) or elapsed < 0
            or command not in (24900, 24905)):
        return False
    if command == 24900:
        before, after = (elite_rank_state(codec, item) for item in (before, after))
        field = "state_time"
    else:
        before, after = (_typed_reward_reply(codec, command, item) for item in (before, after))
        field = "end_time"
    difference = before[field] - after[field]
    return 0 <= difference <= elapsed + 2 and dict(before, **{field: after[field]}) == after


def run_elite_ranks(r, params=None, log=None, stop=None):
    import time
    session = _PinnedClaimSession(r, stop, "精英賽領獎")
    summary = {"kind": "elite-rank-rewards", "confirmedClaims": 0, "remaining": 0}
    session.records.append(summary)
    done, log = 0, log or (lambda _: None)
    try:
        ps = _options(params, ("claim", "dry_run"))
        maximum = ps.get("max_claim", 50)
        if type(maximum) is not int or not 0 <= maximum <= 50:
            raise ValueError("精英賽本轮领取上限必须为0至50")
        codec, rules = session.reader.client.codec, elite_rank_rules()

        def query(command, values=None):
            reply = session.query(command, values)
            session.records[-1]["observedAt"] = time.monotonic()
            return reply

        before = elite_rank_state(codec, query(24900), rules)
        preview = ps.get("dry_run", False) or not ps.get("claim", True) or maximum == 0
        for row in before["lev_reward"]:
            ident = row["lev"]
            if row["flag"] != 1 or preview or done >= maximum:
                continue
            reply = query(24915, {"lev": ident})
            record = session.records[-1]
            record["before"] = before
            _typed_reward_reply(codec, 24915, reply)
            if reply["code"] != 1:
                raise ValueError("精英賽段位奖励领取被拒绝，未重发或继续")
            after = elite_rank_state(codec, query(24900), rules)
            record["after"] = after
            if not elite_rank_confirmed(codec, before, reply, after, ident, rules):
                raise ValueError("精英賽段位奖励应答或新状态未确认，未重发或继续")
            record["confirmed"] = True
            done += 1
            summary["confirmedClaims"] = done
            log(f"  精英賽 {rules[ident]['name']} 奖励已独立确认")
            before = after
        summary["remaining"] = sum(row["flag"] == 1 for row in before["lev_reward"])
        _typed_reward_reply(codec, 24905, query(24905))
        _typed_reward_reply(codec, 24940, query(24940, {"period": 0}))
        detail = f"精英賽确认领取 {done} 项；已查开战状态和个人记录，不出战或购买"
        if summary["remaining"]:
            detail += f"；剩余 {summary['remaining']} 项可领" + (
                "（仅查看）" if preview else "（本轮已达上限）")
        return TaskResult(True, done, detail, session.records, skipped=preview,
                          idle=not preview and done == 0 and not summary["remaining"])
    except Exception as error:
        return TaskResult(False, done, _error(error), session.records)


def quick_battle_state(codec, reply):
    from copy import deepcopy
    value = deepcopy(_typed_reward_reply(codec, 13006, reply))
    if (value["is_holiday"] not in (0, 1) or value["is_auto_combat"] not in (0, 1)
            or value["fast_combat_num"] > value["fast_combat_max"]
            or value["auto_num"] > value["auto_num_max"]):
        raise ValueError("快速作戰状态或已用次数无效")
    return value


def quick_battle_items(codec, reply):
    from query_runtime import bag_snapshot_rows
    value = _typed_reward_reply(codec, 10500, reply)
    return sum(row["quantity"] for row in bag_snapshot_rows(value) if row["base_id"] == 10004)


def quick_battle_route(state, items):
    if type(items) is not int or items < 0:
        raise ValueError("快速作戰道具数量无效")
    # Native p_num/w_num are paid privilege/holiday USE counters, not stock.
    return "free" if state["fast_combat_free_num"] > 0 else "item" if items else None


def quick_battle_paid_available(state, items):
    # The native ordinary cost table is 50/100/200; only its first row is authorized.
    return (quick_battle_route(state, items) is None
            and state["fast_combat_num"] == 0 and state["fast_combat_max"] > 0)


def quick_battle_confirmed(before, after, mode, items_before, items_after):
    from copy import deepcopy
    if mode == "paid":
        if not quick_battle_paid_available(before, items_before):
            return False
        expected = deepcopy(before)
        expected["fast_combat_num"] += 1
        return expected == after and items_before == items_after
    if mode != quick_battle_route(before, items_before):
        return False
    expected = deepcopy(before)
    if mode == "free":
        expected["fast_combat_free_num"] -= 1
        return expected == after and items_before == items_after
    if mode == "item":
        return before == after and items_after == items_before - 1
    return False


def run_quick_battle(r, params=None, log=None, stop=None):
    from contextlib import contextmanager, ExitStack
    from datetime import date, datetime, timedelta, timezone
    from copy import deepcopy
    import hashlib
    import json
    import msvcrt
    from pathlib import Path
    import threading
    from nvshen_bot import valid_asset_snapshot
    from paths import APP_DIR
    from unattended_runtime import atomic_json
    session = _PinnedClaimSession(r, stop, "快速作戰")
    summary = {"kind": "quick-battle", "confirmed": 0, "free": 0, "items": 0, "paid": 0}
    done, log = 0, log or (lambda _: None)
    day = datetime.now(timezone(timedelta(hours=8))).date()

    def check_day():
        session.check()
        if datetime.now(timezone(timedelta(hours=8))).date() != day:
            raise RuntimeError("快速作戰已经跨日，未继续执行")

    def snapshot():
        check_day()
        state = quick_battle_state(codec, session.query(13006))
        items = quick_battle_items(codec, session.query(10500))
        check_day()
        return state, items

    def assets():
        check_day()
        value = session.reader.assets(refresh=True)
        check_day()
        if not valid_asset_snapshot(value) or "gold" not in value:
            raise ValueError("快速作戰鑽石资源快照未确认")
        return value

    @contextmanager
    def paid_receipt():
        role = getattr(session.bot, "role", None)
        if (not isinstance(role, dict) or type(role.get("rid")) is not int or role["rid"] <= 0
                or not isinstance(role.get("srv_id"), str) or not role["srv_id"]):
            raise ValueError("快速作戰角色身份未确认")
        identity = [role["rid"], role["srv_id"]]
        folder = Path(APP_DIR) / "quick_battle_receipts"
        folder.mkdir(parents=True, exist_ok=True)
        path = folder / (hashlib.sha256(json.dumps(identity).encode()).hexdigest() + ".json")
        with path.with_suffix(".lock").open("a+b") as handle:
            if not handle.seek(0, 2):
                handle.write(b"\0")
                handle.flush()
            handle.seek(0)
            try:
                msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
            except OSError as error:
                raise ValueError("此角色已有快速作戰操作") from error
            try:
                receipt = json.loads(path.read_text(encoding="utf-8")) if path.exists() else {
                    "schema": 1, "identity": identity, "pending": None, "confirmed": []}
                if (not isinstance(receipt, dict) or receipt.get("schema") != 1
                        or receipt.get("identity") != identity or "pending" not in receipt
                        or not isinstance(receipt.get("confirmed"), list)):
                    raise ValueError("快速作戰扣款记录无效")
                if receipt["pending"] is not None:
                    raise ValueError("快速作戰有未确认扣款，未重发")
                def write(pending, confirmed=None):
                    receipt["pending"] = pending
                    if confirmed is not None:
                        receipt["confirmed"].append(deepcopy(confirmed))
                    atomic_json(path, receipt)
                yield write
            finally:
                handle.seek(0)
                msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)

    @contextmanager
    def permit(mode):
        client = session.reader.client
        if getattr(client, "_quick_battle_permit", None) is not None:
            raise ValueError("快速作戰已有操作正在执行")
        client._quick_battle_permit = {"mode": mode, "thread": threading.get_ident(),
                                       "socket": client.sock, "used": False}
        try:
            yield
        finally:
            client._quick_battle_permit = None

    try:
        ps = _options(params, ("dry_run", "stop_on_empty", "buy_50"))
        maximum = ps.get("times", 5)
        if type(maximum) is not int or not 0 <= maximum <= 11:
            raise ValueError("快速作戰本轮次数必须为0至11")
        if maximum == 0:
            summary["available"] = 0
            return TaskResult(True, 0, "快速作戰次数为零，未查询或操作", [summary], skipped=True)
        codec = session.reader.client.codec
        before, items_before = snapshot()
        summary.update(lastState=before, lastItems=items_before)
        preview = ps.get("dry_run", False) or maximum == 0
        if preview:
            summary["available"] = min(maximum, before["fast_combat_free_num"] + items_before)
            return TaskResult(True, 0, "快速作戰仅预览；不购买或使用资源",
                              [summary] + session.records, skipped=True)
        while True:
            mode = quick_battle_route(before, items_before)
            if mode is None and ps.get("buy_50", True) and quick_battle_paid_available(before, items_before):
                mode = "paid"
            if done >= maximum and mode != "paid":
                break
            if mode is None:
                if not ps.get("stop_on_empty", True):
                    raise ValueError("快速作戰可用次数不足，未购买更高价格档")
                break
            money_before = assets()
            gold_before = money_before["gold"]
            if mode == "paid" and (money_before.get("red_gold") != 0 or gold_before < 50):
                raise ValueError("快速作戰鑽石不足或紅鑽支付顺序未确认，未购买")
            fresh, fresh_items = snapshot()
            if fresh != before or fresh_items != items_before:
                raise ValueError("快速作戰执行前次数或道具已变化，未发送")
            check_day()
            with ExitStack() as stack:
                debit = write = None
                if mode == "paid":
                    from spending import spending
                    gate = getattr(session.reader.client, "_budget_gate", None)
                    if gate is None:
                        raise ValueError("快速作戰钻石预算未就绪，未购买")
                    if gate.day() != day.toordinal() - date(1970, 1, 1).toordinal():
                        raise ValueError("快速作戰服务器日期不一致，未购买")
                    write = stack.enter_context(paid_receipt())
                    debit = stack.enter_context(spending(session.reader.client, "quickbattle", 50, gold_before))
                    check_day()
                    write({"day": str(day), "before": before, "items": items_before,
                           "gold": gold_before, "cost": 50})
                    debit.sent()
                stack.enter_context(permit(mode))
                reply = session.query(13004)
                record = session.records[-1]
                record.update(beforeState=before, beforeItems=items_before,
                              mode=mode, diamondsBefore=gold_before)
                _typed_reward_reply(codec, 13004, reply)
                if reply["code"] != 1:
                    raise ValueError("快速作戰被拒绝或结果未知，未切换档位或重发")
                after, items_after = snapshot()
                record.update(afterState=after, afterItems=items_after)
                money_after = assets()
                gold_after = money_after["gold"]
                record["diamondsAfter"] = gold_after
                if (not quick_battle_confirmed(before, after, mode, items_before, items_after)
                        or mode != "paid" and gold_after < gold_before
                        or mode == "paid" and (gold_before - gold_after != 50
                                               or money_after.get("red_gold") != 0)):
                    raise ValueError("快速作戰资源消耗或次数未独立确认，已停止且未重发")
                if mode == "paid":
                    check_day()
                    debit.confirm(50)
                    write(None, {"day": str(day), "before": before, "after": after, "cost": 50})
            record["confirmed"] = True
            done += 1
            summary["confirmed"] = done
            summary[{"free": "free", "item": "items", "paid": "paid"}[mode]] += 1
            before, items_before = after, items_after
            summary.update(lastState=before, lastItems=items_before)
            log("  快速作戰已确认1次" + {"free": "免费", "item": "道具", "paid": "50钻"}[mode])
        detail = f"快速作戰确认{done}次（免费{summary['free']}、道具{summary['items']}、50钻{summary['paid']}）"
        if not quick_battle_route(before, items_before):
            detail += "；免费次数和道具已用完"
        return TaskResult(True, done, detail, [summary] + session.records, idle=done == 0)
    except Exception as error:
        return TaskResult(False, done, "快速作戰未完成：" + _error(error), [summary] + session.records)


def new_order_rules():
    import json
    from pathlib import Path
    from paths import res_path
    value = json.loads(Path(res_path("battlepass_cfg.json")).read_text(encoding="utf-8"))
    groups = value.get("newOrder")
    if value.get("schema") != 1 or not isinstance(groups, dict) or not groups:
        raise ValueError("英靈戰令等级奖励配置缺失")
    result = {}
    for period, group in groups.items():
        if (not period.isdecimal() or not 0 < int(period) <= 255 or not isinstance(group, dict)
                or type(group.get("cardId")) is not int or not 0 < group["cardId"] <= 0xffffffff
                or not isinstance(group.get("levels"), list) or not group["levels"]):
            raise ValueError("英靈戰令周期或进阶卡配置无效")
        seen = {}
        for row in group["levels"]:
            if (not isinstance(row, dict)
                    or any(type(row.get(key)) is not int for key in ("lev", "exp", "min_lev", "max_lev"))
                    or not 0 < row["lev"] <= 65535
                    or not 0 <= row["exp"] <= 0xffffffff
                    or not 0 < row["min_lev"] <= row["max_lev"] <= 0xffffffff):
                raise ValueError("英靈戰令等级或角色等级区间无效")
            ranges = seen.setdefault(row["lev"], [])
            if any(max(low, row["min_lev"]) <= min(high, row["max_lev"]) for low, high in ranges):
                raise ValueError("英靈戰令同档奖励等级区间重叠")
            ranges.append((row["min_lev"], row["max_lev"]))
            for key in ("reward", "rmb_reward"):
                if not isinstance(row.get(key), list) or any(
                        not isinstance(award, list) or len(award) != 2
                        or any(type(item) is not int or not 0 < item <= 0xffffffff for item in award)
                        for award in row[key]):
                    raise ValueError("英靈戰令奖励配置无效")
        tasks = group.get("tasks")
        if not isinstance(tasks, dict) or not tasks:
            raise ValueError("英靈戰令任务配置缺失")
        for ident, task in tasks.items():
            if (not ident.isdecimal() or not isinstance(task, dict)
                    or any(type(task.get(key)) is not int for key in (
                        "id", "type", "minDay", "maxDay", "minLevel", "maxLevel", "target"))
                    or task["id"] != int(ident) or not 0 < task["id"] <= 0xffffffff
                    or task["type"] not in (7, 8) or not 1 <= task["minDay"] <= task["maxDay"] <= 30
                    or not 1 <= task["minLevel"] <= task["maxLevel"] <= 0xffffffff
                    or not 0 < task["target"] <= 0xffffffff
                    or not isinstance(task.get("title"), str) or not task["title"]
                    or not isinstance(task.get("award"), list) or len(task["award"]) != 1
                    or not isinstance(task["award"][0], list) or len(task["award"][0]) != 2
                    or type(task["award"][0][0]) is not int or task["award"][0][0] != 80265
                    or type(task["award"][0][1]) is not int or not 0 < task["award"][0][1] <= 0xffffffff):
                raise ValueError("英靈戰令任务身份、周期或功勋奖励配置无效")
        result[int(period)] = group
    return result


def new_order_base(codec, reply):
    from copy import deepcopy
    value = deepcopy(_typed_reward_reply(codec, 28700, reply))
    if value["rmb_status"] not in (0, 1):
        raise ValueError("英靈戰令进阶状态未知")
    seen = set()
    for row in value["list"]:
        if not row["id"] or row["id"] in seen or row["finish"] not in (0, 1, 2):
            raise ValueError("英靈戰令任务身份重复或状态无效")
        seen.add(row["id"])
    value["list"].sort(key=lambda row: row["id"])
    return value


def new_order_state(codec, replies, rules=None):
    from copy import deepcopy
    rules = new_order_rules() if rules is None else rules
    base = new_order_base(codec, replies["base"])
    levels = deepcopy(_typed_reward_reply(codec, 28703, replies["rewards"]))
    cards = deepcopy(_typed_reward_reply(codec, 28706, replies["cards"]))
    if levels["lev"] != base["lev"] or cards["rmb_status"] != base["rmb_status"]:
        raise ValueError("英靈戰令不同查询的等级或进阶身份不一致")
    if (base["period"] == 0 and not base["list"]
            and all(value == 0 for key, value in base.items() if key != "list")
            and not levels["reward_list"] and not cards["list"]):
        return {"base": base, "rewards": levels, "cards": cards}
    config = rules.get(base["period"])
    if config is None:
        raise ValueError("英靈戰令当前周期配置未知，未当作无可领")
    tiers = {row["lev"]: row for row in config["levels"]
             if row["min_lev"] <= base["period_lev"] <= row["max_lev"]}
    if not tiers:
        raise ValueError("英靈戰令周期开始等级没有对应奖励配置")
    rows = {}
    for row in levels["reward_list"]:
        if (row["id"] not in tiers or row["id"] in rows
                or row["status"] not in (0, 1) or row["rmb_status"] not in (0, 1)):
            raise ValueError("英靈戰令奖励档位未知、重复或状态无效")
        rows[row["id"]] = row
    levels["reward_list"] = [rows.get(ident, {"id": ident, "status": 0, "rmb_status": 0})
                             for ident in sorted(tiers)]
    known_cards, seen = {group["cardId"] for group in rules.values()}, set()
    for row in cards["list"]:
        if row["id"] not in known_cards or row["id"] in seen or row["status"] not in (0, 1):
            raise ValueError("英靈戰令进阶卡身份未知、重复或状态无效")
        seen.add(row["id"])
    cards["list"].sort(key=lambda row: row["id"])
    return {"base": base, "rewards": levels, "cards": cards}


def new_order_ready(state, rules=None, now=None):
    import time
    rules = new_order_rules() if rules is None else rules
    base = state["base"]
    now = time.time() if now is None else now
    if base["period"] == 0 or base["end_time"] <= now:
        return []
    group = rules[base["period"]]
    tiers = {row["lev"]: row for row in group["levels"]
             if row["min_lev"] <= base["period_lev"] <= row["max_lev"]}
    advanced = any(row["id"] == group["cardId"] and row["status"] == 1
                   for row in state["cards"]["list"])
    return [row["id"] for row in state["rewards"]["reward_list"]
            if row["id"] <= base["lev"] and (
                row["status"] == 0 and tiers[row["id"]]["reward"]
                or advanced and row["rmb_status"] == 0 and tiers[row["id"]]["rmb_reward"])]


def new_order_expected(before, ident, rules=None):
    from copy import deepcopy
    rules = new_order_rules() if rules is None else rules
    if ident not in new_order_ready(before, rules, now=0):
        raise ValueError("英靈戰令目标档位未达标或已经领取")
    result = deepcopy(before)
    group = rules[before["base"]["period"]]
    config = next(row for row in group["levels"] if row["lev"] == ident
                  and row["min_lev"] <= before["base"]["period_lev"] <= row["max_lev"])
    target = next(row for row in result["rewards"]["reward_list"] if row["id"] == ident)
    if config["reward"]:
        target["status"] = 1
    if config["rmb_reward"] and any(row["id"] == group["cardId"] and row["status"] == 1
                                    for row in before["cards"]["list"]):
        target["rmb_status"] = 1
    return result


def new_order_task_ready(state, rules=None, now=None):
    import time
    rules = new_order_rules() if rules is None else rules
    base = state["base"]
    now = time.time() if now is None else now
    if base["period"] == 0 or base["end_time"] <= now:
        return []
    tasks = rules[base["period"]]["tasks"]
    ready = []
    for row in base["list"]:
        if row["finish"] != 1 or row["end_time"] <= now:
            continue
        task = tasks.get(str(row["id"]))
        level = base["day_lev"] if row["type"] == 7 else base["week_lev"]
        if (task is None or task["type"] != row["type"]
                or not task["minDay"] <= base["cur_day"] <= task["maxDay"]
                or not task["minLevel"] <= level <= task["maxLevel"]
                or row["target_val"] != task["target"] or row["value"] < row["target_val"]):
            raise ValueError("英靈戰令已完成任务与原生日期、等级或目标不一致，未提交")
        ready.append(row["id"])
    return sorted(ready)


def new_order_task_expected(before, ident, rules=None):
    from copy import deepcopy
    rules = new_order_rules() if rules is None else rules
    if ident not in new_order_task_ready(before, rules, now=0):
        raise ValueError("英靈戰令任务未达标或已经提交")
    base = before["base"]
    group = rules[base["period"]]
    levels = sorted((row for row in group["levels"]
                     if row["min_lev"] <= base["period_lev"] <= row["max_lev"]),
                    key=lambda row: row["lev"])
    if (not levels or levels[0]["exp"] != 0
            or any(b["exp"] <= a["exp"] or b["lev"] != a["lev"] + 1
                   for a, b in zip(levels, levels[1:]))):
        raise ValueError("英靈戰令功勋等级阈值配置无效")
    level_at = lambda exp: max(row["lev"] for row in levels if exp >= row["exp"])
    if base["lev"] != level_at(base["exp"]):
        raise ValueError("英靈戰令当前等级与累计功勋不一致，未提交")
    expected = deepcopy(before)
    exp = _uint(base["exp"] + group["tasks"][str(ident)]["award"][0][1])
    level = level_at(exp)
    expected["base"].update(exp=exp, lev=level)
    expected["rewards"]["lev"] = level
    next(row for row in expected["base"]["list"] if row["id"] == ident)["finish"] = 2
    return expected


def run_new_order(r, params=None, log=None, stop=None):
    from datetime import datetime, timedelta, timezone
    session = _PinnedClaimSession(r, stop, "英靈戰令")
    summary = {"kind": "new-order-rewards", "confirmedClaims": 0, "remaining": 0,
               "submittedTasks": 0, "levelClaims": 0}
    done, log = 0, log or (lambda _: None)
    day = datetime.now(timezone(timedelta(hours=8))).date()

    def snapshot():
        if datetime.now(timezone(timedelta(hours=8))).date() != day:
            raise RuntimeError("英靈戰令已经跨日，未继续领取")
        replies = {key: session.query(command) for key, command in (
            ("base", 28700), ("rewards", 28703), ("cards", 28706))}
        if datetime.now(timezone(timedelta(hours=8))).date() != day:
            raise RuntimeError("英靈戰令已经跨日，新状态未确认")
        return new_order_state(session.reader.client.codec, replies, rules)

    try:
        ps = _options(params, ("claim", "dry_run", "submit_tasks"))
        maximum = ps.get("max_claim", 50)
        if type(maximum) is not int or not 0 <= maximum <= 50:
            raise ValueError("英靈戰令本轮领取上限必须为0至50")
        rules = new_order_rules()
        before = snapshot()
        summary["lastState"] = before
        preview = ps.get("dry_run", False) or not ps.get("claim", True) or maximum == 0
        claimed = set()
        ready = new_order_ready(before, rules)
        tasks = new_order_task_ready(before, rules) if ps.get("submit_tasks", True) else []
        while (tasks or ready) and not preview and done < maximum:
            command, ident = (28702, tasks[0]) if tasks else (28704, ready[0])
            session.check()
            if datetime.now(timezone(timedelta(hours=8))).date() != day:
                raise RuntimeError("英靈戰令已经跨日，未提交旧状态的领取")
            if (command, ident) in claimed:
                raise ValueError("英靈戰令已确认奖励重新出现，未重发")
            fresh_ready = (new_order_task_ready if command == 28702 else new_order_ready)(before, rules)
            if ident not in fresh_ready:
                raise ValueError("英靈戰令奖励已过期，未继续领取")
            expected = (new_order_task_expected if command == 28702 else new_order_expected)(
                before, ident, rules)
            reply = session.query(command, {"id": ident})
            record = session.records[-1]
            record["before"] = before
            _typed_reward_reply(session.reader.client.codec, command, reply)
            if reply["code" if command == 28702 else "flag"] != 1:
                raise ValueError("英靈戰令奖励被拒绝，未换编号或重发")
            after = snapshot()
            record["after"] = after
            if after != expected:
                raise ValueError("英靈戰令新状态未确认目标档位精确变更，未重发或继续")
            record["confirmed"] = True
            claimed.add((command, ident))
            done += 1
            summary["confirmedClaims"] = done
            summary["submittedTasks" if command == 28702 else "levelClaims"] += 1
            before = after
            summary["lastState"] = before
            log(f"  英靈戰令{'任务' if command == 28702 else '等级奖励'}{ident}已重新查询确认")
            ready = new_order_ready(before, rules)
            tasks = new_order_task_ready(before, rules) if ps.get("submit_tasks", True) else []
        summary.update(remaining=len(ready) + len(tasks), remainingTasks=len(tasks),
                       remainingLevels=len(ready))
        detail = (f"英靈戰令确认提交{summary['submittedTasks']}项任务、"
                  f"领取{summary['levelClaims']}档等级奖励；不充值或激活")
        if summary["remaining"]:
            detail += f"；仍有{summary['remaining']}项可领" + ("（仅查看）" if preview else "（本轮已达上限）")
        return TaskResult(True, done, detail, [summary] + session.records,
                          skipped=preview, idle=not preview and done == 0 and not ready and not tasks)
    except Exception as error:
        return TaskResult(False, done, "英靈戰令未完成：" + _error(error),
                          [summary] + session.records)


def homepet_rules():
    import json
    from pathlib import Path
    from paths import res_path
    value = json.loads(Path(res_path("homepet_cfg.json")).read_text(encoding="utf-8"))
    if value.get("schema") != 1 or not isinstance(value.get("events"), dict) or not value["events"]:
        raise ValueError("萌寵事件配置缺失")
    rows = {}
    for key, row in value["events"].items():
        if (not key.isdecimal() or not isinstance(row, dict) or type(row.get("s_id")) is not int
                or row["s_id"] != int(key) or row["s_id"] <= 0
                or type(row.get("type")) is not int or not 0 <= row["type"] <= 12
                or any(type(row.get(flag)) is not int or row[flag] not in (0, 1)
                       for flag in ("is_notice", "is_award"))):
            raise ValueError("萌寵事件配置身份或类型无效")
        rows[row["s_id"]] = dict(row)
    return rows


def homepet_state(codec, reply):
    value = _typed_reward_reply(codec, 26100, reply)
    if value["state"] not in (0, 1, 2):
        raise ValueError("萌寵出行状态未知")
    keys = [row["key"] for row in value["set_item"]]
    if len(set(keys)) != len(keys) or any(key not in (1, 2, 3, 4) for key in keys):
        raise ValueError("萌寵行囊位置未知或重复")
    return value


def homepet_awards(rows):
    result = {}
    for row in rows:
        if row["id"] <= 0 or row["num"] <= 0:
            raise ValueError("萌寵事件奖励身份或数量无效")
        result[row["id"]] = result.get(row["id"], 0) + row["num"]
    return result


def homepet_events(codec, reply, rules=None):
    from copy import deepcopy
    value = _typed_reward_reply(codec, 26105, reply)
    rules = homepet_rules() if rules is None else rules
    result = {}
    for row in value["evt_list"]:
        ident = row["evt_id"]
        if ident <= 0 or ident in result or row["evt_sid"] not in rules:
            raise ValueError("萌寵事件身份未知或重复")
        homepet_awards(row["award"])
        result[ident] = deepcopy(row)
    return result


def homepet_ready(rows, rules=None):
    rules = homepet_rules() if rules is None else rules
    return [ident for ident, row in sorted(rows.items()) if rules[row["evt_sid"]]["is_notice"] == 1]


def homepet_removed(before, after, ident):
    # New server-pushed events may arrive; only the exact acknowledged old event may disappear.
    return (ident in before and ident not in after and all(
        key in after and after[key] == row for key, row in before.items() if key != ident))


def run_homepet(r, params=None, log=None, stop=None):
    session = _PinnedClaimSession(r, stop, "萌寵")
    summary = {"kind": "homepet", "processed": 0, "rewardEvents": 0, "remaining": 0}
    session.records.append(summary)
    log, done = log or (lambda _: None), 0
    try:
        ps = _options(params, ("claim", "dry_run"))
        maximum = ps.get("max_events", 6)
        if type(maximum) is not int or not 0 <= maximum <= 50:
            raise ValueError("萌寵本轮事件上限必须为0至50")
        rules, codec = homepet_rules(), session.reader.client.codec
        pet = homepet_state(codec, session.query(26100))
        before = homepet_events(codec, session.query(26105), rules)
        initial = homepet_ready(before, rules)
        closed = set()
        preview = ps.get("dry_run", False) or not ps.get("claim", True) or maximum == 0
        for ident in ([] if preview else initial[:maximum]):
            reply = session.query(26106, {"evt_id": ident})
            record = session.records[-1]
            record["beforeEvents"] = list(before.values())
            record["event"] = before[ident]
            _typed_reward_reply(codec, 26106, reply)
            if reply["code"] != 1 or reply["evt_id"] != ident:
                raise ValueError("萌寵事件处理被拒绝或编号不匹配，未重发")
            acknowledged = homepet_awards(reply["award"])
            after = homepet_events(codec, session.query(26105), rules)
            record["afterEvents"] = list(after.values())
            if not homepet_removed(before, after, ident) or closed.intersection(after):
                raise ValueError("萌寵事件处理后新列表未确认或其它旧事件变化，未继续")
            if acknowledged != homepet_awards(before[ident]["award"]):
                raise ValueError("萌寵事件已消失但奖励明细未匹配，未重发或继续")
            record["confirmed"] = True
            closed.add(ident)
            done += 1
            summary["processed"] = done
            summary["rewardEvents"] += bool(acknowledged)
            log(f"  萌寵事件 {ident} 已独立确认处理" + ("并领取奖励" if acknowledged else "（无奖励通知）"))
            before = after
        summary["remaining"] = len(homepet_ready(before, rules))
        if done:
            fresh = homepet_state(codec, session.query(26100))
            if fresh["pet_id"] != pet["pet_id"]:
                raise ValueError("萌寵身份已变化，已确认部分保留")
        detail = f"萌寵确认处理 {done} 个事件，其中含奖励 {summary['rewardEvents']} 个；不喂食或购买"
        if summary["remaining"]:
            detail += f"；剩余 {summary['remaining']} 个通知" + (
                "（仅查看）" if preview else "（留待下轮）")
        return TaskResult(True, done, detail, session.records, skipped=preview,
                          idle=not preview and done == 0 and not summary["remaining"])
    except Exception as error:
        return TaskResult(False, done, _error(error), session.records)


def login_reward_state(reply):
    value = _clean_reward(reply)
    if (type(value.get("type")) is not int or value["type"] not in (0, 1)
            or not isinstance(value.get("status_list"), list)):
        raise ValueError("七天登陸列表或活动类型未确认")
    maximum = 8 if value["type"] == 1 else 7
    rows = {}
    for row in value["status_list"]:
        row = _clean_reward(row)
        if (type(row.get("day")) is not int or not 1 <= row["day"] <= maximum
                or row["day"] in rows or type(row.get("status")) is not int
                or row["status"] not in (1, 2, 3)):
            raise ValueError("七天登陸天数或领取状态无效")
        rows[row["day"]] = row["status"]
    return value["type"], rows


def month_card_state(reply):
    value = _clean_reward(reply)
    result = {}
    for card in (1, 2):
        fields = {}
        for field, maximum in (("is_reward", 2), ("end_time", 0xffffffff),
                               ("days", 65535), ("acc", 65535)):
            fields[field] = _uint(value.get(f"card{card}_{field}"), maximum)
        result[card] = fields
    return result


def _claim_ack(reply, identity, expected):
    if (type(reply.get("code")) is not int or reply["code"] != 1
            or not isinstance(reply.get("msg"), str)
            or type(reply.get(identity)) is not int or reply[identity] != expected):
        raise ValueError("奖励领取应答被拒绝或条目不匹配，未重发")


def seven_goal_config():
    import json
    from pathlib import Path
    from paths import res_path
    data = json.loads(Path(res_path("seven_goal_cfg.json")).read_text(encoding="utf-8"))
    if data.get("schema") != 1 or not isinstance(data.get("periods"), dict):
        raise ValueError("征戰日誌/魔盒秘密配置无效")
    return data["periods"]


def seven_goal_state(reply):
    value = _clean_reward(reply)
    period = _uint(value.get("period"), 255)
    for key in ("cur_day", "end_time", "lev", "exp"):
        _uint(value.get(key))
    if not isinstance(value.get("list"), list):
        raise ValueError("征戰日誌/魔盒秘密任务列表未确认")
    rows = {}
    for row in value["list"]:
        row = _clean_reward(row)
        ident = _uint(row.get("id"))
        if (not ident or ident in rows or type(row.get("finish")) is not int
                or row["finish"] not in (0, 1, 2)):
            raise ValueError("征戰日誌/魔盒秘密任务身份或状态无效")
        _uint(row.get("target_val"))
        _uint(row.get("value"))
        rows[ident] = row
    return value, rows


def seven_goal_level_state(reply):
    value = _clean_reward(reply)
    level = _uint(value.get("lev"))
    if not isinstance(value.get("reward_list"), list):
        raise ValueError("等級獎勵已领列表未确认")
    claimed = set()
    # SevenGoalModel:setSevenGoalLevData records these IDs as already claimed.
    for row in value["reward_list"]:
        ident = _uint(_clean_reward(row).get("id"), 65535)
        if not ident or ident in claimed or ident > level:
            raise ValueError("等級獎勵已领档位重复或超出等级")
        claimed.add(ident)
    return level, claimed


def seven_goal_ready(base, levels, config=None):
    current, _ = seven_goal_state(base)
    level, claimed = seven_goal_level_state(levels)
    config = seven_goal_config() if config is None else config
    period = config.get(str(current["period"]))
    if period is None or level != current["lev"]:
        raise ValueError("征戰日誌/魔盒秘密周期或等级未确认，未领取")
    known = {int(ident) for ident in period["levels"]}
    if not claimed <= known:
        raise ValueError("等級獎勵包含未知已领档位，未领取")
    return sorted(ident for ident in known if ident <= level and ident not in claimed)


def seven_goal_activity(reply):
    value = _clean_reward(reply)
    if not isinstance(value.get("act_list"), list):
        raise ValueError("征戰日誌/魔盒秘密入口列表未确认")
    rows = {}
    for row in value["act_list"]:
        row = _clean_reward(row)
        ident = _uint(row.get("id"), 65535)
        status = _uint(row.get("status"), 255)
        if ident in rows or not isinstance(row.get("int_args"), list) or not isinstance(
                row.get("ext_args"), list):
            raise ValueError("活动入口身份重复或参数不完整")
        for item in row["int_args"]:
            _uint(_clean_reward(item).get("val"))
        for item in row["ext_args"]:
            item = _clean_reward(item)
            _uint(item.get("type"), 255)
            _uint(item.get("val"))
            if not isinstance(item.get("str"), str):
                raise ValueError("活动入口文本未确认")
        rows[ident] = status
    # ActionController removes a personal icon for status 0. Missing icons in
    # the full 10924 list are not advertised; neither case permits a write.
    return {ident: rows.get(ident, 0) for ident in (602, 603)}


def run_seven_goals(r, params=None, log=None, stop=None, *, levels=False):
    name = "征戰日誌/魔盒秘密" + ("等級獎勵" if levels else "任務")
    session = _PinnedClaimSession(r, stop, name)
    confirmed, remaining = [], []
    summary = {"kind": "sevenGoalLevels" if levels else "sevenGoalTasks",
               "confirmed": confirmed, "remainingReady": remaining}
    log = log or (lambda _: None)

    def result(ok, detail, **flags):
        return TaskResult(ok, len(confirmed), detail, [summary] + session.records, **flags)

    def same_period(before, after):
        if any(before[key] != after[key] for key in ("period", "cur_day", "end_time")):
            raise ValueError("征戰日誌/魔盒秘密周期变化，未继续领取")

    try:
        ps = _options(params, ("dry_run",))
        maximum = ps.get("max_claim", 5)
        if type(maximum) is not int or not 0 <= maximum <= 50:
            raise ValueError("征戰日誌/魔盒秘密每轮领取上限无效")
        base, rows = seven_goal_state(session.query(13604))
        config = seven_goal_config()
        period = config.get(str(base["period"]))
        summary.update({"period": base["period"], "maxClaim": maximum})
        level_state = session.query(13607) if levels else None
        if levels:
            seven_goal_level_state(level_state)
        if period is None:
            activity = seven_goal_activity(session.query(10924))
            summary["activityIcons"] = activity
            if not any(activity.values()):
                summary["availability"] = "not-advertised"
                return result(True, f"{name}当前无开放入口；未尝试领取（周期 {base['period']}）",
                              skipped=True)
            raise ValueError("征戰日誌/魔盒秘密周期配置缺失，未当作无可领")
        name = period["name"] + ("等級獎勵" if levels else "任務")
        summary["name"] = name

        def ready():
            return (seven_goal_ready(base, level_state, config) if levels else
                    sorted(ident for ident, row in rows.items() if row["finish"] == 1))

        remaining[:] = ready()
        if ps.get("dry_run", False) or maximum == 0:
            return result(True, f"{name}可领 {len(remaining)} 项；仅查看", skipped=True)
        while remaining and len(confirmed) < maximum:
            ident = remaining[0]
            if ident in confirmed:
                raise ValueError("已确认奖励重新变成可领，未重复领取")
            command = 13608 if levels else 13606
            ack = session.query(command, {"id": ident})
            record = session.records[-1]
            field = "flag" if levels else "code"
            if (type(ack.get(field)) is not int or ack[field] != 1
                    or not isinstance(ack.get("msg"), str)):
                raise ValueError("奖励应答被拒绝或未确认，未重发")
            new_base, new_rows = seven_goal_state(session.query(13604))
            same_period(base, new_base)
            if levels:
                new_levels = session.query(13607)
                old_level, old_claimed = seven_goal_level_state(level_state)
                new_level, new_claimed = seven_goal_level_state(new_levels)
                seven_goal_ready(new_base, new_levels, config)
                if new_level != old_level or new_claimed != old_claimed | {ident}:
                    raise ValueError("等級獎勵领取后已领档位未独立确认，未重发")
                level_state = new_levels
            elif (new_rows.get(ident, {}).get("finish") != 2
                  or not set(rows) <= set(new_rows)
                  or any(new_rows.get(old, {}).get("finish") != 2 for old in confirmed)):
                raise ValueError("任务奖励领取后状态未独立确认，未重发")
            record["confirmed"] = True
            confirmed.append(ident)
            base, rows = new_base, new_rows
            remaining[:] = ready()
            log(f"  {name} {ident} 已重新查询确认")
        tail = f"；本轮上限，仍可领 {len(remaining)} 项" if remaining else "；当前无可领"
        return result(True, f"{name}确认领取 {len(confirmed)} 项{tail}", idle=not confirmed)
    except Exception as error:
        return result(False, f"{name}未完成：{_error(error)}")


def task_reward_state(reply, *, achievements=False):
    value = _clean_reward(reply)
    field = "feat_list" if achievements else "quest_list"
    if not isinstance(value.get(field), list):
        raise ValueError("任务奖励列表未确认，未当作无可领")
    rows = {}
    for row in value[field]:
        row = _clean_reward(row)
        ident = _uint(row.get("id"))
        if (ident == 0 or ident in rows or type(row.get("finish")) is not int
                or row["finish"] not in (0, 1, 2, 3)
                or not isinstance(row.get("progress"), list)):
            raise ValueError("任务奖励身份、状态或进度无效")
        for key in (("end_time", "finish_time") if achievements else ("accept_time",)):
            _uint(row.get(key))
        progress_ids = set()
        for progress in row["progress"]:
            progress = _clean_reward(progress)
            progress_id = progress.get("id")
            minimum, maximum = (0, 65535) if achievements else (-32768, 32767)
            if (type(progress_id) is not int or not minimum <= progress_id <= maximum
                    or progress_id in progress_ids
                    or type(progress.get("finish")) is not int or progress["finish"] not in (0, 1)):
                raise ValueError("任务奖励进度身份或状态无效")
            progress_ids.add(progress_id)
            for key in ("target", "target_val", "value"):
                _uint(progress.get(key))
            if not achievements:
                if not isinstance(progress.get("ext_data"), list):
                    raise ValueError("日常任務额外进度未确认")
                for extra in progress["ext_data"]:
                    extra = _clean_reward(extra)
                    _uint(extra.get("key"), 255)
                    _uint(extra.get("value"))
        rows[ident] = row
    return rows


def run_task_rewards(r, params=None, log=None, stop=None, *, achievements=False):
    from task_feature import QUEST_ACT

    name = "成就獎勵" if achievements else "日常任務"
    query, claim_command = (16400, 16402) if achievements else (10400, 10406)
    session = _PinnedClaimSession(r, stop, name)
    confirmed = []
    log = log or (lambda _: None)
    summary = {"kind": "achievements" if achievements else "dailyTasks",
               "confirmed": confirmed, "remainingReady": []}

    def result(ok, detail, **flags):
        return TaskResult(ok, len(confirmed), detail, [summary] + session.records, **flags)

    def ready(rows):
        return sorted(ident for ident, row in rows.items()
                      if row["finish"] == 1 and (achievements or ident in QUEST_ACT))

    try:
        ps = _options(params, ("dry_run",))
        maximum = ps.get("max_claim", 5)
        if type(maximum) is not int or not 0 <= maximum <= 50:
            raise ValueError("任务奖励每轮领取上限无效")
        current = task_reward_state(session.query(query), achievements=achievements)
        summary["remainingReady"] = ready(current)
        summary["maxClaim"] = maximum
        if ps.get("dry_run", False) or maximum == 0:
            return result(True, f"{name}可领 {len(ready(current))} 项；仅查看", skipped=True)
        while ready(current) and len(confirmed) < maximum:
            ident = ready(current)[0]
            if ident in confirmed:
                raise ValueError("已确认的任务再次显示可领，未重复提交")
            reply = session.query(claim_command, {"id": ident})
            record = session.records[-1]
            record["beforeStatus"] = current[ident]["finish"]
            if achievements:
                _claim_ack(reply, "id", ident)
            elif (type(reply.get("flag")) is not int or reply["flag"] != 1
                  or type(reply.get("id")) is not int or reply["id"] != ident
                  or not isinstance(reply.get("msg"), str)):
                raise ValueError("日常任務提交被拒绝或条目不匹配，未重发")
            fresh = task_reward_state(session.query(query), achievements=achievements)
            record["afterStatus"] = fresh.get(ident, {}).get("finish")
            # Achievement snapshots contain active tiers: a claimed tier can be
            # removed while its successor is added. Other active IDs must remain.
            removed = (achievements and ident not in fresh
                       and set(current) - {ident} <= set(fresh))
            prior_valid = all(
                (old not in fresh if achievements else False)
                or fresh.get(old, {}).get("finish") == 2 for old in confirmed)
            if (record["afterStatus"] != 2 and not removed) or not prior_valid:
                raise ValueError("奖励提交已受理，但新已领状态未确认，未重发")
            record["confirmation"] = "removedFromActiveList" if removed else "claimedStatus"
            record["confirmed"] = True
            confirmed.append(ident)
            current = fresh
            summary["remainingReady"] = ready(current)
            log(f"  {name}已独立确认 {len(confirmed)} 项")
        detail = f"{name}独立确认 {len(confirmed)} 项"
        if summary["remainingReady"]:
            detail += f"；达到本轮上限，仍有 {len(summary['remainingReady'])} 项可领"
        return result(True, detail, idle=not confirmed and not ready(current))
    except Exception as error:
        return result(False, _error(error))


def run_login_rewards(r, params=None, log=None, stop=None):
    session = _PinnedClaimSession(r, stop, "七天登陸")
    done = 0
    log = log or (lambda _: None)
    try:
        ps = _options(params, ("dry_run",))
        kind, current = login_reward_state(session.query(21100))
        due = sorted(day for day, status in current.items() if status == 2)
        if ps.get("dry_run", False):
            return TaskResult(True, 0, f"登陸獎勵可领 {len(due)} 天；仅预览",
                              session.records, skipped=True)
        for day in due:
            reply = session.query(21101, {"day": day})
            claim = session.records[-1]
            claim.update(beforeStatus=current[day], activityType=kind)
            _claim_ack(reply, "day", day)
            after_kind, fresh = login_reward_state(session.query(21100))
            claim["afterStatus"] = fresh.get(day)
            expected = dict(current)
            expected[day] = 3
            if after_kind != kind or fresh != expected:
                raise ValueError("登陸獎勵已受理，但活动或新已领列表未确认，未继续")
            claim["confirmed"] = True
            done += 1
            current = fresh
            log(f"  登陸獎勵第 {day} 天已独立确认")
        return TaskResult(True, done, f"登陸獎勵独立确认 {done} 天", session.records, idle=done == 0)
    except Exception as error:
        return TaskResult(False, done, _error(error), session.records)


def run_month_cards(r, params=None, log=None, stop=None):
    session = _PinnedClaimSession(r, stop, "月卡")
    done = 0
    log = log or (lambda _: None)
    try:
        ps = _options(params, ("dry_run",))
        current = month_card_state(session.query(16705))
        due = [card for card, row in current.items() if row["is_reward"] == 1]
        if ps.get("dry_run", False):
            return TaskResult(True, 0, f"月卡可领 {len(due)} 项；仅预览",
                              session.records, skipped=True)
        for card in due:
            reply = session.query(16706, {"card_type": card})
            claim = session.records[-1]
            claim["before"] = dict(current[card])
            _claim_ack(reply, "card_type", card)
            fresh = month_card_state(session.query(16705))
            claim["after"] = dict(fresh[card])
            expected = {key: dict(row) for key, row in current.items()}
            expected[card].update(is_reward=2, days=current[card]["days"] + 1)
            if fresh != expected:
                raise ValueError("月卡已受理，但卡种、已领状态或领取天数未确认，未继续")
            claim["confirmed"] = True
            done += 1
            current = fresh
            name = "王者月卡" if card == 1 else "榮耀月卡"
            log(f"  {name}奖励已独立确认")
        return TaskResult(True, done, f"月卡独立确认 {done} 项；未充值购买",
                          session.records, idle=done == 0)
    except Exception as error:
        return TaskResult(False, done, _error(error), session.records)


def run_daily_gift(r, params=None, log=None, stop=None):
    from query_runtime import QueryReader

    reader = QueryReader(r, stop)
    bot = reader.bot
    identity = tuple((getattr(bot, "role", {}) or {}).get(key)
                     for key in ("rid", "srv_id", "name"))
    records = []
    log = log or (lambda _: None)

    def check():
        reader.check()
        if (getattr(reader.client, "_transport_err", None)
                or identity != tuple((getattr(bot, "role", {}) or {}).get(key)
                                     for key in ("rid", "srv_id", "name"))):
            raise RuntimeError("每日禮包连接异常或角色变化，未继续操作")

    def query(command):
        check()
        record = {"cmd": command, "reply": None, "confirmed": False}
        records.append(record)
        reply = reader.send(command, {}, secs=6)
        record["reply"] = reply
        check()
        return _mapping(reply)

    try:
        ps = _options(params, ("dry_run",))
        before = daily_gift_state(query(21008))
        if before == 1:
            return TaskResult(True, 0, "每日禮包今日已领，未重复领取", records, idle=True)
        if ps.get("dry_run", False):
            return TaskResult(True, 0, "每日禮包可免费领取；仅预览", records, skipped=True)
        reply = query(21009)
        if (any(not isinstance(key, str) or key.startswith("_") for key in reply)
                or type(reply.get("code")) is not int or reply["code"] != 1
                or not isinstance(reply.get("msg"), str)):
            raise ValueError("每日禮包领取被拒绝或未确认，未重发")
        claim = records[-1]
        claim["beforeStatus"] = before
        after = daily_gift_state(query(21008))
        claim["afterStatus"] = after
        if after != 1:
            raise ValueError("每日禮包已受理，但新已领状态未确认，未重发")
        claim["confirmed"] = True
        log("  每日禮包免费奖励已独立确认")
        return TaskResult(True, 1, "每日禮包免费奖励已独立确认", records)
    except Exception as error:
        return TaskResult(False, 0, _error(error), records)


def run_online(r, params=None, log=None, stop=None):
    session = _RewardSession(r, stop)
    log = log or (lambda _: None)
    summary = {"kind": "online", "confirmed": [], "attempted": 0, "dry": False}
    records = []

    def result(ok, detail, **flags):
        return TaskResult(ok, len(summary["confirmed"]), detail, [dict(summary)] + records, **flags)

    try:
        ps = _options(params, ("dry_run",))
        summary["dry"] = ps.get("dry_run", False)
        seconds, claimed = online_state(session.query(10926))
        summary.update(seconds=seconds, alreadyClaimed=sorted(claimed))
        due = [(index, need) for index, need in ONLINE_TIERS
               if seconds >= need and need not in claimed]
        summary["planned"] = [index for index, _ in due]
        if summary["dry"]:
            return result(True, f"線上獎勵可领 {len(due)} 档；仅预览", skipped=True)
        for index, need in due:
            summary["attempted"] += 1
            reply = session.query(10927, {"time": index})
            if _uint(reply.get("code"), 255) != 1 or _uint(reply.get("time")) != need:
                raise ValueError("線上獎勵被拒绝或应答档位未确认，未继续")
            after_seconds, after_claimed = online_state(session.query(10926))
            if after_seconds < seconds or after_claimed != claimed | {need}:
                raise ValueError("線上獎勵已受理，但新已领列表未确认，未继续")
            summary["confirmed"].append(index)
            records.append({"cmd": 10927, "index": index, "seconds": need, "confirmed": True})
            seconds, claimed = after_seconds, after_claimed
            log(f"  線上獎勵第 {index} 档已独立确认")
        return result(True, f"線上獎勵确认 {len(summary['confirmed'])} 档",
                      idle=not summary["confirmed"])
    except Exception as error:
        return result(False, _error(error))


def run_point_gold(r, params=None, log=None, stop=None):
    session = _RewardSession(r, stop)
    log = log or (lambda _: None)
    summary = {"kind": "pointGold", "confirmed": 0, "attempted": 0,
               "expectedCoin": 0, "paidUses": 0, "dry": False}
    records = []

    def result(ok, detail, **flags):
        return TaskResult(ok, summary["confirmed"], detail, [dict(summary)] + records, **flags)

    try:
        ps = _options(params, ("dry_run", "do_base", "do_adv"))
        summary["dry"] = ps.get("dry_run", False)
        if not ps.get("do_base", True):
            return result(True, "免费點金已关闭，未操作", skipped=True)
        state, rows = point_state(session.query(23606))
        free = rows[1]
        summary["planned"] = free["max"] - free["num"]
        if summary["dry"]:
            return result(True, f"免费點金可领 {summary['planned']} 次；仅预览", skipped=True)
        for _ in range(summary["planned"]):
            summary["attempted"] += 1
            reply = session.query(23607, {"id": 1})
            if _uint(reply.get("code"), 255) != 1 or _uint(reply.get("id"), 255) != 1:
                raise ValueError("免费點金被拒绝或应答档位不符，未重发")
            after, fresh = point_state(session.query(23606))
            if (after["ref_time"] != state["ref_time"] or after["camp_type"] != state["camp_type"]
                    or fresh[1]["num"] != free["num"] + 1
                    or fresh[1]["max"] != free["max"]
                    or any(fresh[key] != rows[key] for key in (2, 3))):
                raise ValueError("免费點金次数未独立确认或面板已刷新，未继续")
            summary["confirmed"] += 1
            summary["expectedCoin"] += free["gain"]
            records.append({"cmd": 23607, "id": 1, "beforeUsed": free["num"],
                            "afterUsed": fresh[1]["num"], "confirmed": True,
                            "expectedCoin": free["gain"]})
            state, rows, free = after, fresh, fresh[1]
            log(f"  免费點金已独立确认 {summary['confirmed']} 次")
        return result(True, f"免费點金确认 {summary['confirmed']} 次；未使用付费档",
                      idle=summary["confirmed"] == 0)
    except Exception as error:
        return result(False, _error(error))
