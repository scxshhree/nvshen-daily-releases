"""Bounded 寶石秘境 actions with independent confirmation and no mutation replay."""

from copy import deepcopy
import math
import re
import time

from task_registry import TaskResult


def target_name_matches(actual, requested, exact=True):
    """Compare names using Windows' simplified-Chinese mapping when available."""
    import os
    import unicodedata

    def normalize(value):
        value = unicodedata.normalize("NFKC", value).strip()
        if os.name == "nt" and value:
            import ctypes
            convert = ctypes.windll.kernel32.LCMapStringEx
            convert.argtypes = [ctypes.c_wchar_p, ctypes.c_uint32, ctypes.c_wchar_p,
                                ctypes.c_int, ctypes.c_wchar_p, ctypes.c_int,
                                ctypes.c_void_p, ctypes.c_void_p, ctypes.c_ssize_t]
            convert.restype = ctypes.c_int
            length = convert("zh-CN", 0x02000000, value, len(value), None, 0, None, None, 0)
            if length:
                output = ctypes.create_unicode_buffer(length + 1)
                if convert("zh-CN", 0x02000000, value, len(value), output, length,
                           None, None, 0):
                    value = output.value
        return value

    actual, requested = normalize(actual), normalize(requested)
    return actual == requested if exact else requested in actual


CMD_ROB, CMD_INFO, CMD_BUY, CMD_PAGE, CMD_FREE = 30703, 30704, 30701, 30700, 30707
# Native form_go_fight_panel sends2 when the occupation checkbox is selected.
ROB_TYPE_OCCUPY, ROB_TYPE_ROB = 2, 1
STATE_FIELDS = ("rob_cnt", "rob_free_cnt", "rob_buy_cnt", "occupy_page_id",
                "occupy_hole_id", "occupy_time", "end_time", "multi_val", "privilege")
TIER_ALIASES = {
    "高": 3, "高级": 3, "高級": 3, "high": 3, "中": 2, "中级": 2, "中級": 2,
    "mid": 2, "低": 1, "初级": 1, "初級": 1, "普通": 1, "普": 1, "low": 1}


class PurchaseNotSent(RuntimeError):
    """The purchase transport was never called."""


def rejection_cooldown(reply):
    """Known pre-combat refusals; other code-0 replies still need investigation."""
    if (not isinstance(reply, dict) or set(reply) != {"code", "msg"}
            or type(reply["code"]) is not int or reply["code"] != 0
            or not isinstance(reply["msg"], str)):
        return None
    message = reply["msg"]
    if message in ("當前位置正在被挑戰中", "寶石秘境重置中，請稍後再試"):
        return 45 * 60
    match = re.fullmatch(r"當前位置現在還不能進攻哦，([1-9][0-9]{0,3})分鐘後再來吧！", message)
    return int(match[1]) * 60 if match else None


def _mapping(value):
    if not isinstance(value, dict) or value.get("_dec_err") or value.get("_trailing"):
        raise ValueError("回包缺失或不完整，未重发")
    return value


def _uint(value, maximum=0xffffffff):
    if type(value) is not int or not 0 <= value <= maximum:
        raise ValueError("状态或预算数值无效")
    return value


def _location(page, hole, empty=False):
    _uint(page, 5)
    _uint(hole, 16)
    if (page == hole == 0 and empty) or (page > 0 and hole > 0):
        return page, hole
    raise ValueError("坑位身份无效")


def state(reply):
    reply = _mapping(reply)
    result = {key: _uint(reply.get(key)) for key in STATE_FIELDS}
    _location(result["occupy_page_id"], result["occupy_hole_id"], empty=True)
    return result


def _page(reply, page):
    reply = _mapping(reply)
    if type(reply.get("page_id")) is not int or reply["page_id"] != page:
        raise ValueError("房间回包身份不匹配")
    rows = reply.get("hole_List")
    if not isinstance(rows, list):
        raise ValueError("房间坑位列表无效")
    seen, result = set(), []
    for row in rows:
        row = _mapping(row)
        location = _location(page, row.get("hole_id"))
        if location in seen or not isinstance(row.get("name"), str):
            raise ValueError("坑位重复或名字无效")
        seen.add(location)
        result.append(dict(row, page_id=page))
        for key in ("left_time", "power", "lookid"):
            _uint(row.get(key))
    return result


def _detail(reply, page, hole):
    reply = _mapping(reply)
    if _location(reply.get("page_id"), reply.get("hole_id")) != (page, hole):
        raise ValueError("坑位详情身份不匹配")
    if not isinstance(reply.get("name"), str):
        raise ValueError("坑位名字无效")
    for key in ("rid", "left_time", "power", "occupy_begin_time"):
        _uint(reply.get(key))
    return reply


def _logs(reply):
    rows = _mapping(reply).get("log_list")
    if not isinstance(rows, list):
        raise ValueError("战报列表缺失，未确认掠夺")
    result = set()
    for row in rows:
        row = _mapping(row)
        if not isinstance(row.get("name"), str):
            raise ValueError("战报名无效")
        item = tuple(_uint(row.get(key)) for key in ("type", "ret", "replay_id", "time"))
        identity = (row["name"],) + item
        if identity in result:
            raise ValueError("战报身份重复")
        result.add(identity)
    return result


def finish_battle(client, cursor, check, *, timeout=20, trace=None):
    """Finish only the new type30 battle; never replay its initiating request."""
    if type(cursor) is not int or not 0 <= cursor <= len(client.frames):
        raise ValueError("寶石秘境战斗窗口无效，未使用旧战报")
    if type(timeout) not in (int, float) or not 0 <= timeout <= 20:
        raise ValueError("寶石秘境战斗等待不得超过20秒")
    trace = [] if trace is None else trace
    index, initialized, skipped = cursor, False, False
    pending = set()
    deadline = time.monotonic() + timeout
    while True:
        check()
        frames = client.frames[index:]
        index += len(frames)
        for command, raw in frames:
            check()
            if command not in (20013, 20027, 20020, 20002, 20006, 20001, 20028, 20062):
                continue
            value = raw if isinstance(raw, dict) else client.codec.decode(command, raw)
            value = _mapping(value)
            if command in (20001, 20028, 20062):
                if command not in pending:
                    continue
                trace.append({"command": command, "data": deepcopy(value)})
                if type(value.get("code")) is not int or value["code"] != 1:
                    raise RuntimeError("寶石秘境准备或跳过被拒绝，未重发")
                pending.remove(command)
                continue
            if type(value.get("combat_type")) is not int:
                raise ValueError("寶石秘境战斗归属无效")
            if value["combat_type"] != 30:
                continue
            trace.append({"command": command, "data": deepcopy(value)})
            if command in (20013, 20027, 20020):
                if initialized:
                    raise RuntimeError("寶石秘境战斗重复初始化，未重发准备")
                initialized = True
                ready = 20028 if command == 20013 else 20001
                pending.add(ready)
                client.send(ready, {})
                check()
            elif command == 20002 and not skipped:
                if not initialized:
                    raise RuntimeError("寶石秘境缺少本次战斗初始化，未跳过")
                skipped = True
                pending.add(20062)
                client.send(20062, {})
                check()
            elif command == 20006:
                if not initialized or pending:
                    raise RuntimeError("寶石秘境准备或跳过尚未确认，未记完成")
                if type(value.get("result")) is not int or value["result"] not in (0, 1, 2):
                    raise ValueError("寶石秘境结算结果无效")
                return value
        if len(client.frames) > index:
            continue
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise RuntimeError("寶石秘境20秒内结算未确认，未再次挑战")
        client.pump(seconds=min(0.3, remaining), until=lambda code: code == 20006)
        check()


def run_task(r, params=None, log=None, stop=None, *, select_candidates=None,
             inspect_candidates=None, keep_occupied=False, occupy_players=False,
             early_select=True, target_allowed=None):
    log, stop = log or (lambda _: None), stop or (lambda: False)
    acts = []
    summary = {"occupied": 0, "robs": 0, "bought": 0, "abandoned": 0,
               "attempted": 0, "state": {}, "dry": False}
    client = getattr(r, "cli", None)
    no_socket = object()
    socket = getattr(client, "sock", no_socket)
    bot = getattr(r, "bot", None)
    role = deepcopy(getattr(bot, "role", None))

    def outcome(ok, detail, *, idle=False, skipped=False):
        count = summary["occupied"] + summary["robs"]
        return TaskResult(ok, count, detail, [deepcopy(summary)] + acts,
                          idle=idle, skipped=skipped)

    def replan(page, hole, detail):
        if not assassinate:
            summary["replanLocation"] = [page, hole]
        raise ValueError(detail)

    def check():
        if stop():
            raise RuntimeError("已停止；已发操作如未复查则保留未确认，不重发")
        if getattr(r, "cli", None) is not client:
            raise RuntimeError("连接已变化，未继续操作或重发")
        if (getattr(client, "sock", no_socket) is not socket or socket is None
                or getattr(client, "_transport_err", None)
                or (bot is not None and (getattr(bot, "cli", None) is not client
                                         or getattr(bot, "role", None) != role))):
            raise RuntimeError("寶石秘境连接、角色或传输已变化，未继续操作")

    def query(command, body=None, mutation=False):
        check()
        record = {"cmd": command}
        if body:
            record["request"] = deepcopy(body)
        if mutation:
            record["attempted"], record["confirmed"] = True, False
        acts.append(record)
        try:
            value = r.send(command, body or {}, secs=8)
        except PurchaseNotSent:
            if command == CMD_BUY and mutation:
                record.update(attempted=False, notSent=True)
            raise
        record["reply"] = value
        check()
        return _mapping(value), record

    def fresh():
        value, _ = query(CMD_INFO)
        result = state(value)
        summary["state"] = result
        return result

    def available(value):
        return value["rob_cnt"] + value["rob_free_cnt"]

    def own(value):
        return value["occupy_page_id"], value["occupy_hole_id"]

    def accepted(reply):
        if type(reply.get("code")) is not int or reply["code"] != 1:
            raise ValueError("操作被拒绝或结果未知，未重试或切换旧流程")

    def wait(seconds):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            check()
            time.sleep(min(0.1, max(0, deadline - time.monotonic())))

    def combat_idle():
        value, _ = query(20030)
        if type(value.get("is_in_combat")) is not int or value["is_in_combat"] not in (0, 1):
            raise ValueError("战斗状态未确认")
        return value["is_in_combat"] == 0

    def team():
        value, _ = query(11211, {"type": 30})
        import formation_data as FD
        ft, rows = value.get("formation_type"), value.get("pos_info")
        if type(value.get("type")) is not int or value["type"] != 30:
            raise ValueError("寶石秘境保存阵容归属不匹配")
        if not isinstance(rows, list):
            raise ValueError("保存阵容列表缺失，未自动覆盖")
        if ps.get("optimize_team", False):
            config = FD.by_type(ft) if type(ft) is int else None
            ft = ft if config and config["slots"] == 6 else 11
            config = FD.by_type(ft)
            if not config or config["slots"] != 6:
                raise ValueError("宝石六人阵法未确认，未保存")
            data, _ = query(11025)
            partners = data.get("partners")
            if not isinstance(partners, list):
                raise ValueError("宝石伙伴列表缺失，未优化阵容")
            seen, bids, selected = set(), set(), []
            for hero in partners:
                _mapping(hero)
                for key in ("partner_id", "bid", "power", "star", "lev"):
                    _uint(hero.get(key))
                if not hero["partner_id"] or not hero["bid"] or hero["partner_id"] in seen:
                    raise ValueError("宝石伙伴身份无效或重复，未优化阵容")
                seen.add(hero["partner_id"])
            for hero in sorted(partners, key=lambda row: (
                    -row["power"], -row["star"], -row["lev"], row["partner_id"])):
                if hero["power"] > 0 and hero["bid"] not in bids and not hero.get("end_time", 0):
                    bids.add(hero["bid"])
                    selected.append(hero["partner_id"])
                    if len(selected) == 6:
                        break
            if not selected:
                raise ValueError("没有可确认的出战伙伴，未优化阵容")
            orders = [row["order"] for row in config["pos_list"]]
            kept, used, placed = [], set(), set()
            for row in rows:
                _mapping(row)
                if (row.get("id") in selected and row.get("pos") in orders
                        and row["id"] not in used and row["pos"] not in placed):
                    kept.append({"pos": row["pos"], "id": row["id"]})
                    used.add(row["id"])
                    placed.add(row["pos"])
            free = iter(pos for pos in orders if pos not in placed)
            kept.extend({"pos": next(free), "id": pid} for pid in selected if pid not in used)
            planned = {"type": 30, "formation_type": ft,
                       "pos_info": sorted(kept, key=lambda row: row["pos"]),
                       "hallows_id": _uint(value.get("hallows_id"))}
            if any(value.get(key) != planned[key] for key in ("formation_type", "pos_info", "hallows_id")):
                same, _ = query(11211, {"type": 30})
                if same != value:
                    raise ValueError("宝石保存阵容已变化，未覆盖")
                reply, record = query(11212, planned, True)
                accepted(reply)
                if reply.get("type") != 30:
                    raise ValueError("宝石布阵应答身份未确认")
                after, _ = query(11211, {"type": 30})
                if after != planned:
                    raise ValueError("宝石最强阵容保存未独立确认，未重发")
                record["confirmed"] = True
                log(f"宝石托管已确认最强阵容{len(selected)}人，保留已有主力位置")
                value, rows = after, after["pos_info"]
        if not rows:
            if type(ft) is not int:
                raise ValueError("保存阵法类型无效")
            ft = ft or 1
            config = FD.by_type(ft)
            capacity = config.get("slots") if config else None
            if capacity not in (5, 6):
                raise ValueError("空阵容的阵法未确认")
            data, _ = query(11025)
            partners = data.get("partners")
            if not isinstance(partners, list):
                raise ValueError("伙伴列表缺失，未自动布阵")
            seen, bids, selected = set(), set(), []
            for row in partners:
                row = _mapping(row)
                pid, bid = _uint(row.get("partner_id")), _uint(row.get("bid"))
                for key in ("power", "star", "lev"):
                    _uint(row.get(key))
                if not pid or not bid or pid in seen:
                    raise ValueError("伙伴身份无效或重复")
                seen.add(pid)
            for row in sorted(partners, key=FD.sort_key):
                if row["bid"] not in bids:
                    bids.add(row["bid"])
                    selected.append({"pos": len(selected) + 1, "id": row["partner_id"]})
                    if len(selected) == capacity:
                        break
            if not selected:
                raise ValueError("没有可确认伙伴，未自动布阵")
            same, _ = query(11211, {"type": 30})
            if any(same.get(key) != value.get(key) for key in
                   ("type", "formation_type", "pos_info", "hallows_id")):
                raise ValueError("布阵规划期间保存阵容已变化，未覆盖")
            planned = {"type": 30, "formation_type": ft, "pos_info": selected,
                       "hallows_id": _uint(value.get("hallows_id"))}
            reply, record = query(11212, planned, True)
            accepted(reply)
            if type(reply.get("type")) is not int or reply["type"] != 30:
                raise ValueError("保存阵容应答归属不匹配，未继续")
            after, _ = query(11211, {"type": 30})
            if (any(after.get(key) != planned[key] for key in
                    ("type", "formation_type", "hallows_id"))
                    or not isinstance(after.get("pos_info"), list)
                    or sorted(after["pos_info"], key=lambda row: row["pos"])
                    != sorted(planned["pos_info"], key=lambda row: row["pos"])):
                raise ValueError("自动布阵已受理但保存状态未确认，未重发")
            record["confirmed"] = True
            value, rows = after, after["pos_info"]
        config = FD.by_type(ft) if type(ft) is int else None
        capacity = config.get("slots") if config else None
        if capacity not in (5, 6) or not isinstance(rows, list) or not rows or len(rows) > capacity:
            raise ValueError("保存阵容容量无效，未自动覆盖")
        ids, positions = set(), set()
        for row in rows:
            row = _mapping(row)
            pid, pos = _uint(row.get("id")), _uint(row.get("pos"), capacity)
            if not pid or not pos or pid in ids or pos in positions:
                raise ValueError("保存阵容位置或伙伴身份无效，未截断阵容")
            ids.add(pid)
            positions.add(pos)
        _uint(value.get("hallows_id"))

    try:
        ps = {} if params is None else params
        if not isinstance(ps, dict):
            raise ValueError("寶石秘境参数无效")
        for key in ("dry_run", "do_occupy", "do_rob", "buy_rob", "assassinate",
                    "list_players", "show_detail", "optimize_team", "confirm_occupy_rejection"):
            if key in ps and type(ps[key]) is not bool:
                raise ValueError("寶石秘境开关必须为明确布尔值")
        dry = ps.get("dry_run", True)
        summary["dry"] = dry
        max_act = _uint(ps.get("max_act", 1), 20)
        max_robs = _uint(ps.get("max_robs", 3), 20)
        max_buy = _uint(ps.get("max_buy", 0), 4)
        scan_max = _uint(ps.get("scan_max", 80), 200)
        battle_wait = _uint(ps.get("battle_wait", 40), 120)
        occupy, rob, buy = ps.get("do_occupy", False), ps.get("do_rob", False), ps.get("buy_rob", False)
        target_name = ps.get("target_name") or ps.get("nemesis_name") or ""
        target_rid = ps.get("target_rid", ps.get("nemesis_id", 0))
        if target_rid is None:
            target_rid = 0
        _uint(target_rid)
        if not isinstance(target_name, str):
            raise ValueError("目标名字无效")
        target_name = target_name.strip()
        exact_name = bool(ps.get("target_name"))
        targeted = bool(target_name or target_rid)
        assassinate = ps.get("assassinate", False)
        cutoff = ps.get("cutoff_hours", 7.0)
        if type(cutoff) not in (int, float) or not math.isfinite(cutoff) or not 0 < cutoff <= 24:
            raise ValueError("截止小时数无效")
        tiers = ps.get("tiers", "")
        if not isinstance(tiers, str):
            raise ValueError("坑位等级筛选无效")
        levels = set()
        for token in tiers.replace("，", ",").split(","):
            if token.strip():
                if token.strip().lower() not in TIER_ALIASES:
                    raise ValueError("坑位等级筛选未知，未放宽到全部")
                levels.add(TIER_ALIASES[token.strip().lower()])
        if assassinate and not targeted:
            raise ValueError("專殺模式缺少目标，未转为普通攻击")
        current = fresh()
        if keep_occupied and own(current) != (0, 0):
            return outcome(True, "已有占领，保留当前收益；未重复挑战", idle=True)
        first_free_only = (
            not dry and occupy and not rob and not targeted
            and not ps.get("list_players", True) and not ps.get("show_detail", False)
            and select_candidates is None and inspect_candidates is None)
        scan = dry or ps.get("list_players", True) or ps.get("show_detail", False) or (
            max_act > 0 and (occupy or rob))
        candidates, inspected, incomplete = [], 0, False
        def choose(rows):
            selected = select_candidates(deepcopy(rows))
            if (not isinstance(selected, list) or any(row not in rows for row in selected)
                    or len({(row["page_id"], row["hole_id"]) for row in selected}) != len(selected)):
                raise ValueError("自动占领的目标选择无效")
            return selected

        selected_early = False
        if scan:
            rooms = []
            for page in range(1, 6):
                value, _ = query(CMD_PAGE, {"page_id": page})
                rooms.extend(_page(value, page))
            if inspect_candidates is not None:
                ordered = inspect_candidates(deepcopy(rooms))
                if (not isinstance(ordered, list) or any(row not in rooms for row in ordered)
                        or len({(row["page_id"], row["hole_id"]) for row in ordered}) != len(ordered)):
                    raise ValueError("自动占领的详情规划无效")
                rooms = ordered
            for row in rooms:
                page, hole = row["page_id"], row["hole_id"]
                # GemstoneSecretRealmData.data_get_seat_pool: 1 high, 2..4 mid.
                level = 3 if hole == 1 else 2 if hole <= 4 else 1
                if own(current) == (page, hole) or (not assassinate and levels and level not in levels):
                    continue
                name_matches = not target_name or target_name_matches(row["name"], target_name, exact_name)
                action_candidate = (max_act > 0 and name_matches and
                                    (targeted or (occupy and own(current) == (0, 0))
                                     or (rob and row["left_time"] > 0)))
                display_candidate = row["left_time"] > 0 and ps.get("list_players", True)
                if not (action_candidate or display_candidate or ps.get("show_detail", False)):
                    continue
                if inspected >= scan_max:
                    incomplete = True
                    continue
                detail, _ = query(30706, {"page_id": page, "hole_id": hole})
                inspected += 1
                detail = _detail(detail, page, hole)
                if detail["name"] != row["name"]:
                    replan(page, hole, "扫描期间坑位归属变化，未使用过期目标")
                if detail["rid"] and ps.get("list_players", True):
                    log(f"  {page}-{hole} {detail['name']} id={detail['rid']}")
                if target_rid and detail["rid"] != target_rid:
                    continue
                if target_name and not target_name_matches(detail["name"], target_name, exact_name):
                    continue
                candidates.append(detail)
                if early_select and inspect_candidates is not None and select_candidates is not None:
                    selected = choose(candidates)
                    if selected:
                        candidates, selected_early = selected, True
                        break
                elif first_free_only and detail["rid"] == 0 and detail["left_time"] == 0:
                    candidates = [detail]
                    break
        if select_candidates is not None and not selected_early:
            candidates = choose(candidates)
        summary["candidates"], summary["scanIncomplete"] = len(candidates), incomplete
        if dry:
            return outcome(True, "仅预览寶石秘境状态与目标；未布阵、购买、退坑或挑战", skipped=True)
        if max_act == 0 or (not occupy and not rob):
            return outcome(True, "操作上限为0或未启用占领/掠夺，未消耗", idle=True)
        if targeted and not candidates:
            if incomplete:
                raise ValueError("扫描预算已用完，目标未确认；未购买、退坑或攻击")
            return outcome(True, "未找到指定目标，未购买、退坑或攻击其他人", idle=True)

        def ensure_count(before):
            if available(before) > 0:
                return before
            if not buy or summary["bought"] >= max_buy or before["rob_buy_cnt"] >= 4:
                return None
            reply, record = query(CMD_BUY, mutation=True)
            accepted(reply)
            after = fresh()
            if (available(after) != available(before) + 1
                    or after["rob_buy_cnt"] != before["rob_buy_cnt"] + 1
                    or _uint(reply.get("rob_cnt")) != after["rob_cnt"]
                    or _uint(reply.get("buy_rob_cnt")) != after["rob_buy_cnt"]
                    or own(after) != own(before)):
                raise ValueError("购买已受理但次数增量未确认，未重发")
            record["confirmed"] = True
            summary["bought"] += 1
            return after

        for target in candidates:
            if summary["attempted"] >= max_act:
                break
            current = fresh()
            rt = ROB_TYPE_OCCUPY if own(current) == (0, 0) and occupy else ROB_TYPE_ROB
            if rt == ROB_TYPE_ROB and (not rob or summary["robs"] >= max_robs):
                continue
            if rt == ROB_TYPE_OCCUPY and target["rid"] and not targeted and not occupy_players:
                continue
            if rt == ROB_TYPE_ROB and not target["rid"]:
                continue
            page, hole = target["page_id"], target["hole_id"]
            value, _ = query(30706, {"page_id": page, "hole_id": hole})
            target_now = _detail(value, page, hole)
            if any(target_now[key] != target[key] for key in ("rid", "name", "occupy_begin_time")):
                replan(page, hole, "目标归属已变化，未继续攻击或退坑")
            if target_allowed is not None and not target_allowed(deepcopy(target_now)):
                replan(page, hole, "目标已不符合名单、战力或时间规范，未攻击或退坑")
            if assassinate and own(current) != (0, 0) and target_now["left_time"] >= cutoff * 3600:
                return outcome(True, "目标未到截止时间，保持原占领；未退坑或攻击", idle=True)
            if not combat_idle():
                raise RuntimeError("已有战斗未结算，未再次挑战")
            if available(current) == 0 and (
                    not buy or summary["bought"] >= max_buy or current["rob_buy_cnt"] >= 4):
                return outcome(True, "可用次数不足，未获购买授权或预算已用完", idle=True)
            team()
            current = ensure_count(current)
            if current is None:
                return outcome(True, "可用次数不足，未获购买授权或预算已用完", idle=True)
            if target_allowed is not None:
                value, _ = query(30706, {"page_id": page, "hole_id": hole})
                final_target = _detail(value, page, hole)
                if (any(final_target[key] != target_now[key] for key in ("rid", "name", "occupy_begin_time"))
                        or not target_allowed(deepcopy(final_target))):
                    replan(page, hole, "开战前目标已变化或不符合规范，未攻击或退坑")
                target_now = final_target
                before_send = fresh()
                if (own(before_send) != own(current) or available(before_send) != available(current)
                        or before_send["rob_buy_cnt"] != current["rob_buy_cnt"]):
                    raise ValueError("开战前本号坑位或次数已变化，未攻击或退坑")
                current = before_send
            if assassinate and own(current) != (0, 0):
                if not 0 < target_now["left_time"] < cutoff * 3600:
                    raise ValueError("目标截止状态未确认，保留自己的坑")
                reply, record = query(30702, {"page_id": own(current)[0], "hole_id": own(current)[1]}, True)
                accepted(reply)
                after = fresh()
                if own(after) != (0, 0) or available(after) != available(current):
                    raise ValueError("退坑已受理但状态未确认，未继续攻击")
                record["confirmed"] = True
                summary["abandoned"] += 1
                current = after
                rt = ROB_TYPE_OCCUPY if occupy else ROB_TYPE_ROB
            before_logs = set()
            if rt == ROB_TYPE_ROB:
                value, _ = query(30705)
                before_logs = _logs(value)
            summary["attempted"] += 1
            cursor = len(client.frames)
            reply, record = query(CMD_ROB, {"page_id": page, "hole_id": hole, "rob_type": rt}, True)
            cooldown = rejection_cooldown(reply)
            if (ps.get("confirm_occupy_rejection") and not assassinate
                    and rt == ROB_TYPE_OCCUPY and cooldown is not None):
                observations = []
                for _ in range(2):
                    after = fresh()
                    observations.append({"state": after, "idle": combat_idle()})
                record.update(before=current, rejectionReadback=observations)
                if all(row == {"state": current, "idle": True} for row in observations):
                    record.update(confirmed=True, rejectionConfirmed=True, cooldown=cooldown)
                    replan(page, hole, "礦位挑战被拒，次数和占领未变，下轮换坑")
            accepted(reply)
            record["battleTrace"] = []
            settled_at = time.monotonic()
            record["settlement"] = finish_battle(
                client, cursor, check, timeout=min(20, battle_wait), trace=record["battleTrace"])
            if record["settlement"]["result"] != 1:
                after = fresh()
                if (available(after) == available(current) - 1 and own(after) == own(current)
                        and combat_idle()):
                    record.update(confirmed=True, lossConfirmed=True, target=deepcopy(target_now))
                raise ValueError("寶石秘境本次战斗未胜利，未再次挑战")
            deadline = settled_at + min(20, battle_wait)
            while True:
                after = fresh()
                if available(after) != available(current) - 1:
                    raise ValueError("挑战已受理但次数变化未确认，未再次挑战")
                idle = combat_idle()
                confirmed = idle and rt == ROB_TYPE_OCCUPY and own(after) == (page, hole)
                if rt == ROB_TYPE_ROB:
                    value, _ = query(30705)
                    new = _logs(value) - before_logs
                    own_actions = [row for row in new if row[1] in (1, 2)]
                    if (idle and len(own_actions) == 1 and own_actions[0][0] == target_now["name"]
                            and own_actions[0][1] == 1 and own_actions[0][2] != 1):
                        raise ValueError("独立战报未确认胜利，未再次挑战")
                    confirmed = (idle and own(after) == own(current) and len(own_actions) == 1
                                 and own_actions[0][0] == target_now["name"]
                                 and own_actions[0][1] == 1 and own_actions[0][2] == 1
                                 and own_actions[0][3] > 0)
                if confirmed:
                    record["confirmed"] = True
                    summary["occupied" if rt == ROB_TYPE_OCCUPY else "robs"] += 1
                    break
                if time.monotonic() >= deadline:
                    raise ValueError("挑战已受理但独立结算未确认，保留待办，不重发")
                wait(min(1.0, deadline - time.monotonic()))
            if rt == ROB_TYPE_OCCUPY:
                break
        count = summary["occupied"] + summary["robs"]
        return outcome(True, f"独立确认占领 {summary['occupied']} 次、掠夺 {summary['robs']} 次；"
                       f"购买 {summary['bought']} 次", idle=count == 0)
    except Exception as error:
        detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else (
            type(error).__name__ + "：结果未确认，未重发或切换旧流程")
        log("  寶石秘境停止：" + detail)
        return outcome(False, detail)


def gemrealm(r, log=None, dry=False, max_robs=3, do_occupy=True,
             battle_wait=40, target_name=None, target_rid=None,
             assassinate=False, cutoff_hours=7.0, *, do_rob=True,
             buy_rob=False, max_buy=0, max_act=3, stop=None):
    """Compatibility API; paid actions now require both an opt-in and a budget."""
    result = run_task(r, {
        "dry_run": dry, "max_robs": max_robs, "do_occupy": do_occupy,
        "battle_wait": battle_wait, "target_name": target_name, "target_rid": target_rid,
        "assassinate": assassinate, "cutoff_hours": cutoff_hours, "do_rob": do_rob,
        "buy_rob": buy_rob, "max_buy": max_buy, "max_act": max_act}, log, stop)
    return dict(result.replies[0], ok=result.ok, msg=result.detail, skipped=result.skipped,
                replies=result.replies)
