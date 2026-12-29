"""Verified daily submission and chest collection shared by GUI and diagnostics."""

import time
from copy import deepcopy

from task_registry import TaskResult, automatic_task_keys


TIERS = (25, 50, 75, 100)
BATTLE_ACKS = {20027: 20001, 20020: 20001, 20013: 20028,
               20002: 20019, 20004: 20005}
DAILY_FLOW = (
    "hangji", "sign", "dailygift", "7day", "yueka", "online", "mail", "friendenergy", "goldtouch", "recruit",
    "date", "tower", "arena", "fastcombat", "endless2", "guildboss",
    "donate", "dispatch", "stonedun", "equipmake", "feat", "orderact", "battlepass",
    "festivalclaim", "actclaim",
)
DAILY_OBJECTIVES = {
    "recruit": 90003, "tower": 90012, "arena": 90005, "endless2": 90018,
    "guildboss": 90013, "donate": 90014, "dispatch": 90020,
    "stonedun": 90023, "equipmake": 90024, "date": 90025,
}

SIMPLE_DAILY_FLOW = (
    "hangji", "sign", "dailygift", "7day", "yueka", "online", "mail", "friendenergy", "goldtouch", "date",
    "valentine", "recruit", "tower", "stonedun", "arena", "donate", "equipmake",
    "guildboss", "dispatch", "fastcombat", "element", "heaven", "bossrealm", "endless2",
    "feat", "orderact", "battlepass", "festival", "actclaim",
)
PASS_REWARD_KEYS = ("orderact", "battlepass")
REWARD_TAIL_KEYS = PASS_REWARD_KEYS + ("festival", "actclaim")


def pending_daily_rewards(records):
    return [{"key": row["key"], "name": row["name"], "remaining": row["remainingRewards"],
             "progress": []} for row in records if isinstance(row, dict)
            and row.get("phase") == "daily_rewards"
            and type(row.get("remainingRewards")) is int and row["remainingRewards"] > 0]


def _preexisting_pass_refusal(result, before, after):
    """Only a zero-I/O historical fence may leave independent reward tails open."""
    if (before is None or before != after or before.get("pending") is None
            or result.ok or result.done != 0 or result.skipped or result.manual
            or result.idle or len(result.replies) != 1):
        return False
    summary = result.replies[0]
    return (isinstance(summary, dict) and summary.get("preexistingFence") is True
            and all(type(summary.get(key)) is int for key in (
                "confirmedClaims", "remainingClaims", "confirmedUnlocks")) and summary == {
        "kind": "battlepass", "confirmedClaims": 0, "remainingClaims": 0,
        "confirmedUnlocks": 0, "pendingReceipt": before["pending"], "preexistingFence": True})


def daily_outcome(result, stopped=False):
    """A finished workflow can still have pending objectives or missing rewards."""
    if stopped:
        return "stopped"
    replies = getattr(result, "replies", [])
    final = next((row["finalization"] for row in reversed(replies)
                  if isinstance(row, dict) and "finalization" in row), None)
    if (not getattr(result, "ok", False) or not isinstance(final, dict) or not final
            or final.get("errors")
            or any(isinstance(row, dict) and row.get("key") and not row.get("ok")
                   for row in replies)):
        return "error"
    if (final.get("pending") or pending_daily_rewards(replies)
            or any(isinstance(row, dict) and row.get("deferred") for row in replies)
            or final.get("chests") != list(TIERS)):
        return "pending"
    return "complete"


def _daily_settings(saved):
    if saved is not None and not isinstance(saved, dict):
        raise ValueError("日常设置必须为对象，未启用默认任务")
    params = deepcopy({} if saved is None else saved)
    for key in set(DAILY_FLOW + SIMPLE_DAILY_FLOW + ("actchain",)):
        if key in params and not isinstance(params[key], dict):
            from task_config import TASK_PARAMS
            title = TASK_PARAMS.get(key, {}).get("title", "日常任务")
            raise ValueError(title + "设置必须为对象")
    options = params.get("actchain", {})
    if any(name in options and type(options[name]) is not bool
           for name in ("dry_run", "do_gameplay", "claim_festival", "claim_passes")):
        raise ValueError("一键日常开关必须为明确的布尔值")
    return params


def simple_daily_profile(saved=None, dispatch_refresh_diamonds=None):
    """The normal daily button covers participation and rewards, not long modes."""
    params = _daily_settings(saved)
    if dispatch_refresh_diamonds is not None and type(dispatch_refresh_diamonds) is not bool:
        raise ValueError("派遣钻刷开关必须为明确的布尔值")

    def budget(key, field, maximum, title):
        value = params.get(key, {}).get(field, maximum)
        if type(value) is not int or value < 0:
            raise ValueError(title + "次数上限必须为非负整数")
        return min(maximum, value)

    params.setdefault("actchain", {}).setdefault("claim_festival", True)
    params["actchain"].setdefault("claim_passes", True)
    holiday_boss = params.setdefault("valentine", {})
    buy_boss_attempts = holiday_boss.get("daily_buy", True)
    if type(buy_boss_attempts) is not bool:
        raise ValueError("世界 BOSS 日常购买开关必须为明确的布尔值")
    holiday_boss.update(max_fights=4, allow_buy=buy_boss_attempts,
                        max_buy=2 if buy_boss_attempts else 0,
                        max_diamonds=400 if buy_boss_attempts else 0)
    holiday_boss.setdefault("skip_after_first", True)
    order_limit = budget("dispatch", "max_orders", 100, "派遣任務")
    refresh_limit = budget("dispatch", "refresh_max", 1000, "派遣刷新")
    from care_settings import defaults as care_defaults
    maintenance = care_defaults()["dispatch"]
    maintenance.update(max_orders=0 if order_limit == 0 else 100,
                       max_refresh=0 if refresh_limit == 0 else 1000,
                       idle_enabled=True)
    overrides = {
        "actchain": {"do_gameplay": True, "dry_run": False},
        "recruit": {"high_times": 1, "normal_times": 2, "friend_times": 0, "allow_gold": False},
        "tower": {"max_buy": budget("tower", "max_buy", 1, "通天塔购买")},
        "stonedun": {"max_sweep": budget("stonedun", "max_sweep", 2, "資源副本掃蕩"),
                     "do_challenge": False},
        "arena": {"target_wins": 5, "max_fights": 10, "max_buy": 0,
                  "daily_only": False, "daily_five": True},
        "equipmake": {"dry_run": False, "base_id": 0, "num": 1, "times": 1, "one_key": False},
        "guildboss": {"want": 3, "buy_limit": budget("guildboss", "buy_limit", 1, "公會Boss购买")},
        "endless2": {"daily_only": True, "resume_only": False},
        "dispatch": {"max_orders": maintenance["max_orders"], "maintenance": True,
                     "gold_budget": None, "diamond_refresh": True, "unlimited": True,
                     "options": maintenance,
                     "quality_min": 2, "only_diamond": True,
                     "auto_refresh": True, "refresh_first": False,
                     "refresh_max": budget("dispatch", "refresh_max", 1000, "派遣刷新"),
                     "auto_speedup": False},
        "fastcombat": {"times": 5, "max_buy_gold": 0, "buy_50": False},
        "element": {"dry_run": False, "challenge": True, "max_fight": 10,
                    "max_challenge": 5, "sweep": True, "max_sweep": 10,
                    "buy_count": False, "buy_limit": 0, "temple": 0},
        "heaven": {"dry_run": False, "sweep": True, "max_sweep": 4,
                   "do_challenge": False, "buy_count": False,
                   "claim": True, "free_draw": True},
        "bossrealm": {"dry_run": False, "challenge": True, "claim": True,
                      "max_fights": 2, "realm": 0},
    }
    for key, values in overrides.items():
        params.setdefault(key, {}).update(values)
    params.setdefault("date", {}).setdefault("times", 5)
    params["stonedun"].setdefault("clear_free", True)
    params["stonedun"].setdefault("sweep", True)
    params["stonedun"].setdefault("star_full", True)
    achievements = params.setdefault("feat", {})
    maximum = achievements.get("max_claim", 5)
    if type(maximum) is not int or not 0 <= maximum <= 50:
        raise ValueError("成就獎勵每轮上限无效")
    achievements["max_claim"] = min(5, maximum)
    achievements.setdefault("dry_run", False)
    festival = params.setdefault("festival", {})
    maximum = festival.get("max_claim", 60)
    if type(maximum) is not int or not 0 <= maximum <= 200:
        raise ValueError("盛典活躍挑戰领取上限无效")
    festival["max_claim"] = min(60, maximum)
    festival.setdefault("dry_run", False)
    festival["allow_closed"] = True
    activity = params.setdefault("actclaim", {})
    if (not isinstance(activity, dict) or any(key in activity and type(activity[key]) is not bool
            for key in ("dry_run", "free_pyramid"))):
        raise ValueError("盛典祈願首次免费设置无效")
    activity.setdefault("dry_run", False)
    activity.setdefault("free_pyramid", True)
    activity.update(pyramid_only=True, bids=[993105], generic_only=False)
    for key, title in (("orderact", "英靈戰令"), ("battlepass", "戰令免費獎勵")):
        ps = params.setdefault(key, {})
        if not isinstance(ps, dict):
            raise ValueError(title + "日常领奖设置无效")
        maximum = ps.get("max_claim", 20)
        if type(maximum) is not int or not 0 <= maximum <= 50:
            raise ValueError(title + "日常领取上限无效")
        ps["max_claim"] = min(20, maximum)
        ps.setdefault("claim", True)
        ps.setdefault("dry_run", False)
        if key == "orderact":
            ps.setdefault("submit_tasks", True)
        else:
            ps.setdefault("unlock_profitable", True)
            ps.setdefault("allow_meme_resources", True)
            ps.setdefault("max_unlock_cost", 200)
            if (any(type(ps[name]) is not bool for name in ("unlock_profitable", "allow_meme_resources"))
                    or type(ps["max_unlock_cost"]) is not int or not 0 <= ps["max_unlock_cost"] <= 10000):
                raise ValueError("戰令钻石开通设置无效")
        if any(type(ps[name]) is not bool for name in
               ("claim", "dry_run") + (("submit_tasks",) if key == "orderact" else ())):
            raise ValueError(title + "日常领奖开关必须为布尔值")
    if any(type(params["actchain"][name]) is not bool
           for name in ("claim_festival", "claim_passes")):
        raise ValueError("日常领奖开关必须为布尔值")
    if dispatch_refresh_diamonds is not None:
        params["dispatch"]["stop_on_coin"] = not dispatch_refresh_diamonds
        params["dispatch"]["diamond_refresh"] = dispatch_refresh_diamonds
        if dispatch_refresh_diamonds:
            params["dispatch"]["refresh_max"] = 1000
    keys = [key for key in SIMPLE_DAILY_FLOW
            if (key != "festival" or params["actchain"]["claim_festival"])
            and (key not in PASS_REWARD_KEYS or params["actchain"]["claim_passes"])]
    return keys, params


def primus_result_valid(data):
    """20705 opens a title/result panel; it has no generic result/type fields."""
    return (isinstance(data, dict) and not data.get("_dec_err")
            and not data.get("_trailing")
            and type(data.get("pos")) is int and 1 <= data["pos"] <= 6
            and all(type(data.get(key)) is int and 0 <= data[key] <= 0xffffffff
                    for key in ("num1", "num2"))
            and isinstance(data.get("target_role_name"), str)
            and isinstance(data.get("hurt_statistics"), list))


def practise_result_valid(data):
    """29102 is a floor-specific damage/result notification, not an ACK."""
    return (isinstance(data, dict) and not data.get("_dec_err")
            and not data.get("_trailing")
            and type(data.get("flag")) is int and data["flag"] in (0, 1, 2)
            and type(data.get("number")) is int and 1 <= data["number"] <= 0xffffffff
            and all(type(data.get(key)) is int and 0 <= data[key] <= 0xffffffff
                    for key in ("all_dps", "best_partner", "bid", "use_skin",
                                "last_anew_times"))
            and type(data.get("lev")) is int and 0 <= data["lev"] <= 65535
            and type(data.get("star")) is int and 0 <= data["star"] <= 255
            and isinstance(data.get("target_role_name"), str)
            and isinstance(data.get("hurt_statistics"), list)
            and isinstance(data.get("reward"), list)
            and all(isinstance(row, dict)
                    and type(row.get("base_id")) is int and row["base_id"] > 0
                    and type(row.get("num")) is int and 0 <= row["num"] <= 0xffffffff
                    for row in data["reward"]))


def guildwar_result_valid(data):
    """24203 is the guild-war result panel, without a combat_type field."""
    return (isinstance(data, dict) and not data.get("_dec_err")
            and not data.get("_trailing")
            and type(data.get("result")) is int and data["result"] in (0, 1, 2)
            and all(type(data.get(key)) is int and 0 <= data[key] <= 0xffffffff
                    for key in ("timer", "all_dps", "best_partner", "bid",
                                "use_skin", "replay_id"))
            and type(data.get("lev")) is int and 0 <= data["lev"] <= 65535
            and type(data.get("star")) is int and 0 <= data["star"] <= 255
            and isinstance(data.get("target_role_name"), str)
            and isinstance(data.get("hurt_statistics"), list)
            and isinstance(data.get("item_rewards"), list)
            and all(isinstance(row, dict) and type(row.get("bid")) is int
                    and 0 < row["bid"] <= 0xffffffff
                    and type(row.get("num")) is int and 0 <= row["num"] <= 0xffffffff
                    for row in data["item_rewards"]))


def wait_battle(cli, after, timeout=30, log=None, combat_type=None, stop=None,
                on_frame=None, idle_timeout=None, settlement_filter=None):
    """Acknowledge received playback frames and wait for actual settlement.

    This does not skip battle or resend its initiating mutation. The initial
    frame index includes data already consumed while awaiting the typed reply.
    """
    log = log or (lambda s: None)
    stopped = stop or (lambda: False)
    acknowledgements = BATTLE_ACKS
    # BattleDramaController.handle13016 opens the story result panel directly.
    # Other battle types must not be satisfied by a story result push.
    settlements = {20006, 13016} if combat_type == 3 else {20006}
    if combat_type == 17:
        settlements.add(20705)
    if combat_type == 43:
        settlements.add(29102)
    if combat_type == 16:
        settlements.add(24203)
    relevant = set(acknowledgements) | settlements | {20001, 20028}
    pending_ready = set()
    last_progress = time.monotonic()
    deadline = last_progress + timeout
    index = after
    while time.monotonic() < deadline:
        if stopped():
            log("已停止等待战斗；未发送退出、跳过或重复挑战")
            return None
        frames = cli.frames[index:]
        index += len(frames)
        for cmd, body in frames:
            if stopped():
                log("已停止等待战斗；未发送退出、跳过或重复挑战")
                return None
            if on_frame is not None:
                handled = on_frame(cmd, body)
                if handled is False:
                    return None
                if handled is True:
                    last_progress = time.monotonic()
            if cmd not in relevant:
                continue
            data = body if isinstance(body, dict) else cli.codec.decode(cmd, body)
            if not isinstance(data, dict) or data.get("_dec_err") or data.get("_trailing"):
                log("战斗数据解码失败，未确认结算")
                return None
            if cmd in (20001, 20028):
                if cmd in pending_ready:
                    pending_ready.remove(cmd)
                    if type(data.get("code")) is not int or data["code"] != 1:
                        log(f"战斗准备应答 {cmd} 未确认；未重发准备或挑战")
                        return None
                continue
            if (cmd not in (20705, 29102, 24203) and combat_type is not None
                    and data.get("combat_type") != combat_type):
                continue
            if cmd in settlements:
                valid = (primus_result_valid(data) if cmd == 20705 else
                         practise_result_valid(data) if cmd == 29102 else
                         guildwar_result_valid(data) if cmd == 24203 else
                         type(data.get("result")) is int and data["result"] in (0, 1, 2))
                if not valid:
                    log(f"战斗结算 {cmd} 缺少有效结果，未确认完成")
                    return None
                if settlement_filter is not None and not settlement_filter(cmd, data):
                    continue
                log(f"已收到匹配的战斗结算 {cmd}")
                return dict(data, _settlement_cmd=cmd) if combat_type in (16, 17, 43) else data
            last_progress = time.monotonic()
            # 20000 only announces the map. The original client becomes ready
            # after 20027 initialization or 20020's next-wave objects load.
            cli.send(acknowledgements[cmd], {}, sign=False)
            if cmd in (20027, 20020, 20013):
                pending_ready.add(acknowledgements[cmd])
        if getattr(cli, "sock", None) is None:
            break
        now = time.monotonic()
        remaining = deadline - now
        if idle_timeout is not None:
            idle_remaining = idle_timeout - (now - last_progress)
            if idle_remaining <= 0:
                log(f"连续 {idle_timeout:g} 秒没有有效战斗进展，结算未确认")
                return None
            remaining = min(remaining, idle_remaining)
        cli.pump(seconds=min(0.5, max(0, remaining)),
                 until=lambda cmd: cmd in relevant)
    log("战斗结算未确认；未重发挑战")
    return None


def daily_snapshot(r):
    from task_feature import QUEST_ACT

    reply = r.send(10400, {}, secs=8)
    if not isinstance(reply, dict) or reply.get("_dec_err") or reply.get("_trailing"):
        raise RuntimeError("日常任务列表未确认")
    rows = reply.get("quest_list")
    if not isinstance(rows, list):
        raise RuntimeError("日常任务列表格式无效")
    result = {}
    for row in rows:
        if not isinstance(row, dict) or type(row.get("id")) is not int:
            raise RuntimeError("日常任务身份格式无效，未使用该进度")
        qid = row.get("id")
        if qid not in QUEST_ACT:
            continue
        if qid in result:
            raise RuntimeError("日常任务身份重复，未覆盖旧进度")
        if type(row.get("finish")) is not int or row["finish"] not in (0, 1, 2):
            raise RuntimeError("日常任务完成状态无效，未使用该进度")
        progress = row.get("progress", [])
        if not isinstance(progress, list) or any(
                not isinstance(item, dict)
                or type(item.get("value")) is not int or not 0 <= item["value"] <= 0xffffffff
                or type(item.get("target_val")) is not int or not 1 <= item["target_val"] <= 0xffffffff
                for item in progress):
            raise RuntimeError("日常任务计数无效，未使用该进度")
        result[qid] = {
            "name": QUEST_ACT[qid][0],
            "finish": row.get("finish"),
            "progress": [
                {"value": p.get("value"), "target": p.get("target_val")}
                for p in progress
            ],
        }
    if not result:
        raise RuntimeError("回包没有已知日常任务，未将空列表视为完成")
    return result


def dispatch_daily_plan(row, configured_limit=3):
    """Limit this daily invocation; standalone dispatch retains its own budget."""
    if (not isinstance(row, dict) or type(row.get("finish")) is not int
            or row["finish"] != 0):
        raise ValueError("派遣日常进度未确认，未派单或刷新")
    counters = row.get("progress")
    if not isinstance(counters, list) or len(counters) != 1:
        raise ValueError("派遣日常计数缺失或不唯一，未派单或刷新")
    counter = counters[0]
    if (not isinstance(counter, dict)
            or type(counter.get("value")) is not int or not 0 <= counter["value"] <= 0xffffffff
            or type(counter.get("target")) is not int or not 1 <= counter["target"] <= 0xffffffff):
        raise ValueError("派遣日常计数无效，未派单或刷新")
    if type(configured_limit) is not int or not 0 <= configured_limit <= 100:
        raise ValueError("派遣日常预算无效，未派单或刷新")
    remaining = max(0, counter["target"] - counter["value"])
    if remaining == 0:
        raise ValueError("派遣计数已到目标但完成状态未确认，未追加派单")
    return {"objective": 90020, "before": counter["value"], "target": counter["target"],
            "remaining": remaining, "configuredLimit": configured_limit,
            "limit": min(configured_limit, remaining)}


def recruit_daily_plan(row, configured=None):
    """Keep the configured pool order while drawing only the daily deficit."""
    if (not isinstance(row, dict) or type(row.get("finish")) is not int
            or row["finish"] != 0):
        raise ValueError("招募日常进度未确认，未抽卡或献祭")
    counters = row.get("progress")
    if (not isinstance(counters, list) or len(counters) != 1
            or not isinstance(counters[0], dict)):
        raise ValueError("招募日常计数缺失或不唯一，未抽卡或献祭")
    value, target = counters[0].get("value"), counters[0].get("target")
    if (type(value) is not int or not 0 <= value <= 0xffffffff
            or type(target) is not int or not 1 <= target <= 0xffffffff):
        raise ValueError("招募日常计数无效，未抽卡或献祭")
    remaining = max(0, target - value)
    if not remaining:
        raise ValueError("招募计数已到目标但完成状态未确认，未追加抽卡")
    configured = {} if configured is None else configured
    if not isinstance(configured, dict):
        raise ValueError("招募日常预算无效，未抽卡或献祭")
    budget, planned, left = {}, {}, remaining
    for name, default in (("high_times", 1), ("normal_times", 2), ("friend_times", 0)):
        count = configured.get(name, default)
        if type(count) is not int or not 0 <= count <= 10:
            raise ValueError("招募日常预算无效，未抽卡或献祭")
        budget[name] = count
        planned[name] = min(count, left)
        left -= planned[name]
    return {"objective": 90003, "before": value, "target": target,
            "remaining": remaining, "configured": budget, "planned": planned,
            "limit": sum(planned.values())}


def chest_snapshot(r):
    reply = r.send(20300, {}, secs=8)
    if (not isinstance(reply, dict) or any(
            not isinstance(key, str) or key.startswith("_") for key in reply)):
        raise RuntimeError("宝箱领取状态未确认")
    rows = reply.get("activity_box")
    if not isinstance(rows, list):
        raise RuntimeError("宝箱领取列表格式无效")
    if any(not isinstance(row, dict)
           or any(not isinstance(key, str) or key.startswith("_") for key in row)
           or type(row.get("activity")) is not int or not 0 <= row["activity"] <= 65535
           for row in rows):
        raise RuntimeError("宝箱领取档位格式无效，未使用部分列表")
    return sorted({row["activity"] for row in rows if row["activity"] in TIERS})


def run_daily_flow(bot, params=None, log=None, stop=None, keys=None, on_progress=None):
    """Reuse registered tasks, then verify all daily objectives independently."""
    import task_feature as TF
    import task_runner as TR

    log = log or (lambda s: None)
    stopped = stop or (lambda: False)
    params = _daily_settings(params)
    options = params.get("actchain", {})
    params.setdefault("dispatch", {})["idle_headroom"] = params.get("hangji", {}).get("idle_headroom", 2000)
    session = TF.make_r(bot, log)
    client = getattr(session, "cli", None)
    socket = getattr(client, "sock", None)
    identity = tuple((getattr(bot, "role", {}) or {}).get(key)
                     for key in ("rid", "srv_id", "name"))
    day = int(getattr(client, "now", time.time)() + 28800) // 86400

    def source_changed():
        return (stopped() or getattr(bot, "cli", None) is not client
                or getattr(client, "sock", None) is not socket
                or bool(getattr(client, "_transport_err", None))
                or int(getattr(client, "now", time.time)() + 28800) // 86400 != day
                or identity != tuple((getattr(bot, "role", {}) or {}).get(field)
                                     for field in ("rid", "srv_id", "name")))

    from query_runtime import QueryReader
    session = QueryReader(session, source_changed)
    from daily_recovery import checkpoint, unchanged
    initial_check = checkpoint(client)
    try:
        snapshot = daily_snapshot(session)
    except Exception as error:
        return TaskResult(False, 0, "日常进度查询失败：" + str(error), [
            {"dailyControl": {"retryable": unchanged(initial_check, bot)}}])
    if options.get("dry_run", False):
        return TaskResult(True, 0, "只读：已检查日常进度，未执行玩法或领奖", skipped=True)
    selected = automatic_task_keys(DAILY_FLOW if keys is None else keys)
    excluded = options.get("excluded_keys", [])
    retry_only = options.get("retry_keys")
    if (not isinstance(excluded, list) or any(key not in SIMPLE_DAILY_FLOW for key in excluded)
            or retry_only is not None and (not isinstance(retry_only, list)
                or any(key not in SIMPLE_DAILY_FLOW for key in retry_only))):
        raise ValueError("日常补做范围无效")
    selected = [key for key in selected if key not in excluded
                and (retry_only is None or key in retry_only)]
    if "hangji" in selected and "dispatch" in selected:
        selected.remove("hangji")
        selected.insert(selected.index("dispatch") + 1, "hangji")
    if not options.get("do_gameplay", True):
        selected = []
    reward_tail = [key for key in dict.fromkeys(selected) if key in REWARD_TAIL_KEYS
                   and (key == "actclaim"
                        or options.get("claim_festival" if key == "festival" else "claim_passes", True))]
    selected = [key for key in selected if key not in REWARD_TAIL_KEYS]
    catalog = TR.build_tasks()
    runner = TR.Runner(bot, log=log, params=params)
    runner.ctx["stop"] = source_changed
    ensure_alive = runner.ensure_alive

    def ensure_daily_alive():
        return not source_changed() and ensure_alive() and not source_changed()

    runner.ensure_alive = ensure_daily_alive
    records = [{"key": key, "name": catalog[key].name if key in catalog else key,
                "ok": False, "done": 0, "skipped": True, "retryable": False,
                "detail": "该项目保留待核实记录，本轮只执行其他独立项目"}
               for key in excluded]
    count = 0

    def progress(key, state, detail=""):
        if on_progress is not None:
            on_progress({"key": key, "state": state, "detail": detail})

    for selected_index, key in enumerate(selected):
        if source_changed():
            records.extend({"key": pending, "name": catalog[pending].name, "ok": False,
                            "done": 0, "skipped": True, "retryable": True,
                            "detail": "前项连接已结束，本步骤尚未执行"}
                           for pending in selected[selected_index:] if pending in catalog)
            break
        qid = DAILY_OBJECTIVES.get(key)
        if (key != "date" and not (key == "arena" and params.get("arena", {}).get("daily_five") is True)
                and not (key == "dispatch" and params.get("dispatch", {}).get("maintenance") is True)
                and qid and snapshot.get(qid, {}).get("finish") in (1, 2)):
            if key == "stonedun":
                from daily_rewards_runtime import _options
                from stonedun_runtime import run_stonedun
                try:
                    ps = _options(params.get("stonedun"), ("clear_free",))
                    if ps.get("clear_free", False):
                        started = time.monotonic()
                        progress(key, "running", "日常副本免费扫荡")
                        result = run_stonedun(session, dict(ps, do_challenge=False), log, source_changed)
                        count += result.done
                        records.append({"key": key, "name": "日常副本", "ok": result.ok,
                                        "done": result.done, "detail": result.detail,
                                        "seconds": round(time.monotonic() - started, 3),
                                        "phase": "daily_resources", "verification": result.replies})
                        progress(key, "ok" if result.ok else "err", result.detail)
                        log("  活跃任务已达标；" + result.detail + "，未挑战新关")
                        continue
                except ValueError as error:
                    records.append({"key": key, "name": "日常副本", "ok": False,
                                    "done": 0, "detail": str(error)})
                    progress(key, "err", str(error))
                    continue
            if key == "dispatch":
                from guildbox_runtime import run_dispatch_claim
                started = time.monotonic()
                progress(key, "running", "派遣奖励")
                try:
                    ps = params.get("dispatch") or {}
                    maximum = ps.get("max_orders", 3)
                    if (not isinstance(ps, dict) or type(maximum) is not int
                            or not 0 <= maximum <= 100
                            or any(name in ps and type(ps[name]) is not bool
                                   for name in ("claim_first", "dry_run", "claim_only"))):
                        raise ValueError("派遣领奖设置无效，未操作")
                    if ps.get("claim_only", False) or maximum > 0 and ps.get("claim_first", True):
                        result = run_dispatch_claim(session, log, ps.get("dry_run", False), source_changed)
                        count += result.done
                        records.append({"key": key, "name": "派遣任務", "ok": result.ok,
                                        "done": result.done, "detail": result.detail,
                                        "seconds": round(time.monotonic() - started, 3),
                                        "phase": "daily_rewards", "verification": result.replies})
                        progress(key, "ok" if result.ok else "err", result.detail)
                        log("  日常次数已达标；" + result.detail + "，未派新单或刷新")
                        continue
                except (ValueError, TypeError, AttributeError) as error:
                    records.append({"key": key, "name": "派遣任務", "ok": False,
                                    "done": 0, "detail": str(error)})
                    progress(key, "err", str(error))
                    continue
            log(f"  {snapshot[qid]['name']}日常已达标，未重复消耗")
            records.append({"key": key, "name": catalog[key].name, "ok": True,
                            "done": 0, "skipped": True, "detail": "日常已达标，未重复消耗"})
            progress(key, "skip", "日常已达标，未重复消耗")
            continue
        task = catalog.get(key)
        if task is None:
            records.append({"key": key, "ok": False, "detail": "缺少任务"})
            progress(key, "err", "缺少任务")
            continue
        daily_plan = None
        if key in ("dispatch", "recruit") and not (
                key == "dispatch" and params.get("dispatch", {}).get("maintenance") is True):
            try:
                if key == "dispatch":
                    daily_plan = dispatch_daily_plan(
                        snapshot.get(qid), params.get("dispatch", {}).get("max_orders", 3))
                else:
                    daily_plan = recruit_daily_plan(snapshot.get(qid), params.get("recruit"))
            except ValueError as error:
                detail = str(error)
                records.append({"key": key, "name": task.name, "ok": False, "detail": detail, "done": 0})
                progress(key, "err", detail)
                log("  " + detail)
                continue
            if key == "dispatch":
                params.setdefault("dispatch", {})["max_orders"] = daily_plan["limit"]
                log(f"  派遣日常 {daily_plan['before']}/{daily_plan['target']}；"
                    f"本次最多补 {daily_plan['limit']} 单")
            else:
                params.setdefault("recruit", {}).update(daily_plan["planned"])
                log(f"  招募日常 {daily_plan['before']}/{daily_plan['target']}；"
                    f"本次最多补 {daily_plan['limit']} 次")
        started = time.monotonic()
        progress(key, "running", task.name)
        attempt_check = checkpoint(client)
        result = runner.run_task(task)
        count += result.done
        record = {"key": key, "name": task.name, "ok": result.ok, "detail": result.detail,
                  "done": result.done, "seconds": round(time.monotonic() - started, 3)}
        record["retryable"] = not result.ok and unchanged(attempt_check, bot)
        record["deferred"] = any(isinstance(reply, dict) and reply.get("deferred") is True
                                 for reply in result.replies)
        if daily_plan is not None:
            record["dailyPlan"] = daily_plan
        if key in ("friendenergy", "recruit", "mail", "dailygift", "7day", "yueka", "feat", "stonedun", "date", "guildboss",
                   "element", "heaven", "bossrealm"):
            record["verification"] = result.replies
        if key == "valentine":
            record["verification"] = [reply for reply in result.replies
                                      if reply.get("kind") == "valentine" or reply.get("cmd") in (28801, 28803)]
        records.append(record)
        progress(key, "ok" if result.ok else "err", result.detail)
    if source_changed():
        detail = ("已停止；未执行剩余玩法和收尾领奖" if stopped() else
                  "连接、角色或服务器日期已变化；未执行剩余玩法和收尾领奖")
        return TaskResult(False, count, detail, records)
    if options.get("skip_finalization") is True:
        records.append({"phase": "daily_finalization", "ok": False,
                        "detail": "日常收尾保留待核实记录，未重新提交或领取"})
        return TaskResult(False, count, "独立项目已检查；日常收尾仍待核实", records)
    try:
        final = finish_daily(session, log=log, stop=source_changed)
    except Exception as error:
        detail = ("日常收尾未确认：" + str(error) if isinstance(error, (ValueError, RuntimeError))
                  else "日常收尾异常：" + type(error).__name__)
        records.append({"phase": "daily_finalization", "ok": False, "detail": detail})
        return TaskResult(False, count, detail, records)
    count += final["result"].done
    records.append({"finalization": {key: value for key, value in final.items()
                                     if key != "result"}})
    missing = sorted(set(TF.QUEST_ACT) - set(final["after"]))
    tail_failed = False
    for key in reward_tail:
        task = catalog.get(key)
        if tail_failed or stopped() or not final["result"].ok or missing:
            detail = ("前项收尾领奖未确认，后续未执行" if tail_failed else
                      "日常收尾未确认或已停止，未继续收尾领奖")
            progress(key, "pending", detail)
            records.append({"key": key, "name": task.name if task else "盛典活躍挑戰",
                            "ok": False, "done": 0, "phase": "daily_rewards", "detail": detail,
                            "skipped": True, "verification": []})
            continue
        from query_runtime import QueryReader, PinnedTaskBot
        started = time.monotonic()
        progress(key, "running", task.name if task else "盛典活躍挑戰")
        result = None
        historical_fence = False
        tail_check = checkpoint(client)
        try:
            reader = QueryReader(session, source_changed)
            reader.check()
            if task is None:
                raise ValueError("缺少收尾领奖任务")
            tail_runner = TR.Runner(PinnedTaskBot(bot, reader, log), log=log, params=params)
            tail_runner.ctx["stop"] = source_changed
            tail_runner.ensure_alive = lambda: bool(reader.check() is None)
            prior_pass = None
            if key == "battlepass":
                from pass_unlock import read_receipt
                prior_pass = read_receipt(identity)
            result = tail_runner.run_task(task)
            reader.check()
            if key == "battlepass" and not result.ok:
                historical_fence = _preexisting_pass_refusal(result, prior_pass, read_receipt(identity))
            remaining = 0
            if result.ok and key in PASS_REWARD_KEYS:
                kind, field = (("new-order-rewards", "remaining") if key == "orderact"
                               else ("battlepass", "remainingClaims"))
                summary = result.replies[0] if result.replies else {}
                if (not isinstance(summary, dict) or summary.get("kind") != kind
                        or type(summary.get(field)) is not int or summary[field] < 0):
                    raise ValueError("战令收尾结果缺少已验证的剩余奖励统计")
                remaining = summary[field]
        except Exception as error:
            detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
            result = TaskResult(False, result.done if result else 0, detail,
                                result.replies if result else [])
            remaining = 0
        count += result.done
        records.append({"key": key, "name": task.name if task else "盛典活躍挑戰",
                        "ok": result.ok, "detail": result.detail, "done": result.done,
                        "seconds": round(time.monotonic() - started, 3),
                        "phase": "daily_rewards", "verification": result.replies,
                        "remainingRewards": remaining, "historicalFence": historical_fence,
                        "readOnlyFailure": not result.ok and unchanged(tail_check, bot)})
        progress(key, "ok" if result.ok else "err", result.detail)
        tail_failed = not result.ok and not historical_fence and not unchanged(tail_check, bot)
        if historical_fence:
            log("  戰令历史未确认记录保持拦截；继续检查独立的盛典免费奖励")
    incomplete = [q["name"] for q in final["pending"]]
    failed = [catalog[record["key"]].name if record["key"] in catalog else record["key"]
              for record in records if "key" in record and not record["ok"]]
    ok = final["result"].ok and not failed and not missing
    detail = final["result"].detail
    rewards = [record for record in records if record.get("phase") == "daily_rewards"]
    if rewards:
        detail += "；" + "；".join(record["detail"] for record in rewards)
    if failed:
        detail += "；需检查任务：" + "、".join(failed)
    if incomplete:
        detail += "；未达标：" + "、".join(incomplete)
    if missing:
        detail += f"；另有 {len(missing)} 项日常未返回，未确认整套完成"
    return TaskResult(ok, count, detail, records, idle=ok and count == 0)


def finish_daily(r, log=None, stop=None, submit=True, claim=True):
    """Never infer eligibility from 10302 or replay an unconfirmed submission."""
    log = log or (lambda s: None)
    stopped = stop or (lambda: False)
    before = daily_snapshot(r)
    attempted = {}
    confirmations = []
    errors = []
    current = before
    for _ in range(2):
        if stopped():
            break
        ready = [qid for qid, q in current.items()
                 if q["finish"] == 1 and qid not in attempted]
        if not submit or not ready:
            break
        for qid in ready:
            if stopped():
                break
            reply = r.send(10406, {"id": qid}, secs=8)
            attempted[qid] = reply
            good = (isinstance(reply, dict) and not reply.get("_dec_err")
                    and reply.get("flag") == 1 and reply.get("id") == qid)
            confirmations.append({"id": qid, "accepted": good})
            log(f"  提交 {current[qid]['name']}："
                + ("回包已确认，待复查" if good else "未确认，不自动补发"))
        current = daily_snapshot(r)
    if attempted:
        for qid in attempted:
            if current.get(qid, {}).get("finish") != 2:
                errors.append(f"{before[qid]['name']}提交后状态未确认")
    have = chest_snapshot(r)
    claimed = []
    refused = []
    if claim and not stopped():
        # These four tiers are free claims; the server decides eligibility.
        for tier in TIERS:
            if tier in have or stopped():
                continue
            reply = r.send(20301, {"activity": tier}, secs=8)
            if (not isinstance(reply, dict)
                    or any(not isinstance(key, str) or key.startswith("_") for key in reply)
                    or type(reply.get("code")) is not int
                    or type(reply.get("activity")) is not int or not 0 <= reply["activity"] <= 255
                    or "msg" in reply and not isinstance(reply["msg"], str)):
                errors.append(f"{tier}档宝箱无有效回包，结果未知")
                break
            if reply.get("code") == 1 and reply.get("activity") == tier:
                claimed.append(tier)
            elif reply.get("code") == 0:
                refused.append({"tier": tier, "message": reply.get("msg", "")})
            else:
                errors.append(f"{tier}档宝箱返回未知结果")
                break
    after_boxes = chest_snapshot(r) if claimed else have
    for tier in claimed:
        if tier not in after_boxes:
            errors.append(f"{tier}档宝箱领取后状态未确认")
    if claimed:
        current = daily_snapshot(r)
    pending = [{"id": qid, **q} for qid, q in current.items()
               if q["finish"] != 2]
    done = sum(1 for qid in attempted if current.get(qid, {}).get("finish") == 2)
    detail = f"确认提交 {done} 项；已领宝箱 {after_boxes}；仍有 {len(pending)} 项日常未提交"
    if errors:
        detail += "；" + "；".join(errors)
    if stopped():
        detail += "；已停止"
    log("  " + detail)
    for q in pending:
        log(f"    待办 {q['name']}：状态={q['finish']} 进度={q['progress']}")
    result = TaskResult(not errors and not stopped(), done + len(claimed),
                        detail, idle=not errors and not stopped() and done == 0 and not claimed)
    return {
        "result": result, "before": before, "after": current,
        "submissions": confirmations, "chests": after_boxes,
        "claimed": claimed, "refused": refused,
        "pending": pending, "errors": errors, "cancelled": stopped(),
    }
