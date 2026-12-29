"""Dedicated free activity rewards, sharing the verified collection transport."""

import json
import modes_new as MN
from paths import res_path
from task_registry import TaskResult


GROUPS_CFG = res_path("ts_groups.json")


def resolve_theme_groups(events):
    with open(GROUPS_CFG, encoding="utf-8") as stream:
        config = json.load(stream)
    if not isinstance(config, list) or not config:
        raise ValueError("主题活动组配置缺失")
    types, groups, holidays = {}, set(), set()
    for row in config:
        if (not isinstance(row, dict)
                or any(type(row.get(key)) is not int or row[key] <= 0
                       for key in ("function_id", "group_id", "holiday_id"))
                or row["group_id"] > 255 or row["function_id"] in types
                or row["group_id"] in groups or row["holiday_id"] in holidays):
            raise ValueError("主题活动组配置无效或重复")
        types[row["function_id"]] = row
        groups.add(row["group_id"])
        holidays.add(row["holiday_id"])
    selected = []
    for event in events.values():
        row = types.get(event.get("cli_type"))
        if row is None:
            if event["bid"] in holidays:
                raise ValueError("主题活动页面类型与活动标识不匹配")
            continue
        if event["bid"] != row["holiday_id"]:
            raise ValueError("主题活动类型与活动标识不匹配")
        selected.append(row)
    return selected


def _expiry(data):
    value = data.get("end_time")
    if type(value) is not int or value < 0:
        raise ValueError("活动截止时间未确认")
    return value


def _awards(data):
    rows = MN._rows(data, "award_list", "star", "free_state")
    for row in rows.values():
        if row["free_state"] == 1 and any(
                type(row.get(key)) is not int or row[key] <= 0
                for key in ("free_itemid", "free_num")):
            raise ValueError("免费升星奖励内容未确认")
    return rows


def _classic(data):
    _expiry(data)
    if (type(data.get("choose_partner_bid")) is not int or data["choose_partner_bid"] < 0
            or type(data.get("choose_partner_star")) is not int
            or data["choose_partner_star"] < 0
            or type(data.get("islock")) is not int or data["islock"] not in (0, 1)):
        raise ValueError("升星计划的伙伴选择或锁定状态未确认")
    if data["islock"] and not data["choose_partner_bid"]:
        raise ValueError("升星计划已锁定但伙伴身份无效")
    return _awards(data)


def _finish(audit, title, error="", note="", skipped=False, manual=False):
    detail = f"{title}：确认领取 {audit.done} 项"
    if audit.dry:
        detail += f"；预览 {audit.planned} 项可执行动作"
    if note:
        detail += "；" + note
    if error:
        detail += "；" + error
    return TaskResult(not error, audit.done, detail, audit.records,
                      skipped=not error and (audit.dry or skipped),
                      idle=not error and not audit.dry and not skipped and audit.done == 0,
                      manual=manual and not audit.dry and not error)


def run_starup(bot, ctx, setup=True):
    """29200/29204; optional configured selection/lock, never paid star upgrades."""
    params = ((ctx.get("params") or {}).get("starup") or {})
    audit = MN._Claims(bot, stop=ctx.get("stop"),
                       dry=bool(params.get("dry_run", True)) or not params.get("do", False),
                       log=ctx.get("log"))
    try:
        data = audit.query(29200)
        rows = _classic(data)
        expiry = data["end_time"]
        audit.records[-1].update({
            "end_time": expiry, "selectedPartner": data["choose_partner_bid"],
            "locked": data["islock"],
            "readyStars": [star for star, row in rows.items() if row["free_state"] == 1]})
        if expiry <= bot.cli.now():
            return _finish(audit, "升星計劃", note="活动未开启或已结束")

        def identity(after, bid, locked=None):
            _classic(after)
            return (after["end_time"] == expiry and after["choose_partner_bid"] == bid
                    and (locked is None or after["islock"] == locked))

        if not data["choose_partner_bid"]:
            if not setup:
                return _finish(audit, "升星計劃", note="需先选择并锁定伙伴，未自动更改",
                               skipped=True, manual=True)
            choices = audit.query(29201)
            if type(choices.get("code")) is not int or choices["code"] != 1:
                raise ValueError("可选伙伴列表被拒绝")
            options = MN._rows(choices, "partner_list", "partner_id")
            if any(type(row.get("partner_baseid")) is not int
                   or row["partner_baseid"] <= 0 for row in options.values()):
                raise ValueError("可选伙伴对应身份未确认")
            requested = params.get("partner_id", 0)
            if type(requested) is not int or requested < 0:
                raise ValueError("指定伙伴参数无效")
            if requested and requested not in options:
                raise ValueError("指定伙伴不在可选列表，未改选其它伙伴")
            if not options:
                return _finish(audit, "升星計劃", note="没有可选伙伴，未选择或锁定",
                               skipped=True)
            target = options[requested] if requested else next(iter(options.values()))
            if audit.dry:
                return _finish(audit, "升星計劃", note="需先选择并锁定伙伴；仅预览")
            data = audit.claim(
                29202, {"partner_id": target["partner_id"]}, 29200, {},
                lambda after: identity(after, target["partner_baseid"], 0), count=False)
        if not data["islock"]:
            if not setup:
                return _finish(audit, "升星計劃", note="伙伴尚未锁定，未自动锁定",
                               skipped=True, manual=True)
            if audit.dry:
                return _finish(audit, "升星計劃", note="需先锁定伙伴；仅预览")
            bid = data["choose_partner_bid"]
            data = audit.claim(29203, {}, 29200, {},
                               lambda after: identity(after, bid, 1), count=False)
        rows = _classic(data)
        bid = data["choose_partner_bid"]
        for star, row in rows.items():
            if row["free_state"] == 1:
                if not audit.dry and expiry <= bot.cli.now():
                    raise ValueError("活动已结束，未继续领取")
                audit.claim(
                    29204, {"partner_star": star}, 29200, {},
                    lambda after: identity(after, bid, 1)
                    and _awards(after).get(star, {}).get("free_state") == 2)
        return _finish(audit, "升星計劃")
    except Exception as error:
        return _finish(audit, "升星計劃", f"{type(error).__name__}：{error}")


def run_fixed_starup(bot, ctx):
    params = ((ctx.get("params") or {}).get("starup") or {})
    audit = MN._Claims(bot, stop=ctx.get("stop"),
                       dry=bool(params.get("dry_run", True)) or not params.get("do", False),
                       log=ctx.get("log"))
    try:
        data = audit.query(29211)
        expiry = _expiry(data)
        bid = data.get("partner_bid")
        if type(bid) is not int or bid < 0:
            raise ValueError("指定升星伙伴未确认")
        rows = _awards(data)
        if expiry <= bot.cli.now():
            return _finish(audit, "専屬升星", note="活动未开启或已结束")
        if not bid:
            raise ValueError("活动已开启但没有指定伙伴")
        for star, row in rows.items():
            if row["free_state"] == 1:
                audit.claim(
                    29212, {"partner_star": star}, 29211, {},
                    lambda after: _expiry(after) == expiry and after.get("partner_bid") == bid
                    and _awards(after).get(star, {}).get("free_state") == 2)
        return _finish(audit, "専屬升星")
    except Exception as error:
        return _finish(audit, "専屬升星", f"{type(error).__name__}：{error}")


def _gifts(data):
    rows = MN._rows(data, "gift_list", minimum=0)
    for row in rows.values():
        if any(type(row.get(key)) is not int or row[key] < 0
               for key in ("price", "cnt", "limit")) or row["cnt"] > row["limit"]:
            raise ValueError("主题礼包价格或已领次数未确认")
        if row["id"] == 0 and row["price"] != 0:
            raise ValueError("零号主题礼包不是免费项，未领取")
    return rows


def _monday_states(data):
    if not isinstance(data.get("reward_list"), list):
        raise ValueError("週一補給奖励列表未确认")
    rows = data["reward_list"]
    if _expiry(data) > 0 and len(rows) != 3:
        raise ValueError("週一補給奖励档数与客户端不匹配")
    for row in rows:
        if (not isinstance(row, dict) or type(row.get("state")) is not int
                or row["state"] not in (0, 1, 2)
                or not isinstance(row.get("item_list"), list)):
            raise ValueError("週一補給奖励状态无效")
        if row["state"] == 1 and (not row["item_list"] or any(
                not isinstance(item, dict)
                or any(type(item.get(key)) is not int or item[key] <= 0
                       for key in ("item_id", "item_num"))
                for item in row["item_list"])):
            raise ValueError("週一補給待领奖励内容未确认")
    return rows


def run_monday_gifts(bot, ctx):
    audit = MN._Claims(bot, stop=ctx.get("stop"),
                       dry=bool(((ctx.get("params") or {}).get("actclaim") or {})
                                .get("dry_run")), log=ctx.get("log"))
    try:
        if ctx.get("expected_activity_events") is not None:
            from daily_rewards_runtime import _typed_reward_reply
            icons = _typed_reward_reply(bot.cli.codec, 10924, audit.query(10924))["act_list"]
            if len({row["id"] for row in icons}) != len(icons):
                raise ValueError("个人活动入口重复，未猜测週一補給状态")
            status = next((row["status"] for row in icons if row["id"] == 621), 0)
            if status == 0:
                return _finish(audit, "週一補給", note="个人活动入口未开放，未发送领奖请求")
        data = audit.query(30116)
        rows = _monday_states(data)
        # 30116 reports remaining seconds; the client gates its button on state.
        for _ in range(len(rows)):
            ready = {index for index, row in enumerate(rows) if row["state"] == 1}
            if not ready:
                break
            audit.records[-1]["readyStages"] = sorted(index + 1 for index in ready)
            if audit.dry:
                audit.planned += 1
                break
            def verified(after):
                updated = _monday_states(after)
                return (len(updated) == len(rows)
                        and all(updated[index]["state"] == 2
                                for index, row in enumerate(rows) if row["state"] == 2)
                        and any(updated[index]["state"] == 2
                                and updated[index]["item_list"] == rows[index]["item_list"]
                                for index in ready))

            data = audit.claim(30117, {}, 30116, {}, verified)
            rows = _monday_states(data)
        return _finish(audit, "週一補給")
    except Exception as error:
        return _finish(audit, "週一補給", f"{type(error).__name__}：{error}")


def run_themes(bot, ctx, events=None):
    audit = MN._Claims(bot, stop=ctx.get("stop"),
                       dry=bool(((ctx.get("params") or {}).get("ts") or {}).get("dry_run")),
                       log=ctx.get("log"))
    try:
        audit.check()
        if events is None:
            events = MN._rows(audit.query(16601), "holiday_list", "bid")
        groups = resolve_theme_groups(events)
        for group in groups:
            values = {"group_id": group["group_id"]}
            expiry = _expiry(audit.query(30400, values))
            audit.records[-1].update(dict(values, end_time=expiry))
            if expiry <= bot.cli.now():
                continue
            data = audit.query(30401, values)
            if type(data.get("partner_star")) is not int or data["partner_star"] < 0:
                raise ValueError("主题伙伴星级未确认")
            rows = _awards(data)
            audit.records[-1].update(dict(
                values, readyStars=[star for star, row in rows.items()
                                    if row["free_state"] == 1]))

            def same_period():
                return (expiry > bot.cli.now()
                        and _expiry(audit.query(30400, values)) == expiry)

            for star, row in rows.items():
                if row["free_state"] == 1:
                    if star > 255:
                        raise ValueError("主题星级超出协议范围")
                    if not audit.dry and expiry <= bot.cli.now():
                        raise ValueError("主题活动已结束，未继续领取")
                    audit.claim(
                        30402, dict(values, star=star), 30401, values,
                        lambda after: _awards(after).get(star, {}).get("free_state") == 2
                        and same_period())
            gifts = _gifts(audit.query(30416, values))
            free = {key: row for key, row in gifts.items()
                    if row["price"] == 0 and row["cnt"] < row["limit"]}
            audit.records[-1].update(dict(values, readyFreeGifts=len(free)))
            if free:
                if not audit.dry and expiry <= bot.cli.now():
                    raise ValueError("主题活动已结束，未领取礼包")
                def verified(after):
                    updated = _gifts(after)
                    return same_period() and any(updated.get(key, {}).get("price") == 0
                               and updated[key]["limit"] == before["limit"]
                               and updated[key]["cnt"] == before["cnt"] + 1
                               for key, before in free.items())

                audit.claim(30417, values, 30416, values, verified)
        return _finish(audit, "升星免費獎勵", note=f"检查 {len(groups)} 个当前主题组")
    except Exception as error:
        return _finish(audit, "升星免費獎勵", f"{type(error).__name__}：{error}")
