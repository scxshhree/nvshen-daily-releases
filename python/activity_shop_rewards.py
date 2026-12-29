"""Earned commerce-adjacent rewards. No payment or pass-unlock operations."""

import json

from activity_rewards import _finish
import modes_new as MN
from paths import res_path


CFG = res_path("activity_reward_cfg.json")


def _number(data, key, minimum=0, maximum=None):
    value = data.get(key)
    if (type(value) is not int or value < minimum
            or (maximum is not None and value > maximum)):
        raise ValueError(f"{key} 数值未确认")
    return value


def _clean(data):
    if not isinstance(data, dict) or data.get("_dec_err") or data.get("_trailing"):
        raise ValueError("活动协议字段未完整匹配")


def _config(section):
    with open(CFG, encoding="utf-8") as stream:
        data = json.load(stream)
    rows = data.get(section) if isinstance(data, dict) else None
    if not isinstance(rows, dict) or not rows:
        raise ValueError("活动奖励配置缺失")
    return rows


def _audit(bot, ctx):
    return MN._Claims(bot, stop=ctx.get("stop"), log=ctx.get("log"),
                      dry=bool(((ctx.get("params") or {}).get("actclaim") or {})
                               .get("dry_run")))


def _items(row, required=False):
    values = row.get("item_list")
    if not isinstance(values, list) or (required and not values):
        raise ValueError("奖励物品列表未确认")
    if not all(isinstance(item, dict) for item in values):
        raise ValueError("奖励物品条目无效")
    return tuple(sorted((_number(item, "item_bid", 1), _number(item, "item_num", 1))
                        for item in values))


def _stages(data, grouped):
    _clean(data)
    gifts = (MN._rows(data, "gift_list", "gift_id") if grouped
             else {_number(data, "gift_id", 1, 255): data})
    out = {}
    for ident, gift in gifts.items():
        _number(gift, "charge_id")
        rewards = MN._rows(gift, "reward_list", "reward_id", "state")
        for row in rewards.values():
            _items(row, row["state"] == 1)
        out[ident] = (gift["charge_id"], rewards)
    return out


def _run_stages(bot, ctx, query, claim, title, grouped):
    audit = _audit(bot, ctx)
    try:
        data = audit.query(query)
        gifts = _stages(data, grouped)
        remaining = sum(len(rows) for _, rows in gifts.values())
        for _ in range(remaining):
            candidates = [(ident, rows) for ident, (_, rows) in gifts.items()
                          if any(row["state"] == 1 for row in rows.values())]
            if not candidates:
                break
            ident, before = candidates[0]
            ready = {key for key, row in before.items() if row["state"] == 1}
            audit.records[-1]["readyRewards"] = sorted(ready)
            if audit.dry:
                audit.planned += len(candidates)
                break
            charge = gifts[ident][0]

            def verified(after):
                updated = _stages(after, grouped)
                if ident not in updated or updated[ident][0] != charge:
                    return False
                rows = updated[ident][1]
                return (all(gid in updated and updated[gid][0] == old_charge
                            and all(updated[gid][1].get(key, {}).get("state") == 2
                                    for key, row in old_rows.items() if row["state"] == 2)
                            for gid, (old_charge, old_rows) in gifts.items())
                        and any(rows.get(key, {}).get("state") == 2
                                and _items(rows[key]) == _items(before[key])
                                for key in ready))

            data = audit.claim(claim, {"gift_id": ident} if grouped else {}, query, {},
                               verified, ack=lambda reply: not reply.get("_trailing"))
            gifts = _stages(data, grouped)
        if not audit.dry and any(row["state"] == 1 for _, rows in gifts.values()
                                 for row in rows.values()):
            raise ValueError("已达本轮复查上限，仍有待领奖励，未继续发送")
        return _finish(audit, title)
    except Exception as error:
        return _finish(audit, title, f"{type(error).__name__}：{error}")


def run_myth(bot, ctx):
    return _run_stages(bot, ctx, 29391, 29392, "神話首充", True)


def run_honor(bot, ctx):
    return _run_stages(bot, ctx, 29398, 29399, "榮耀特權", False)


def run_victory(bot, ctx):
    return _run_stages(bot, ctx, 29396, 29397, "決勝特權", False)


def _diy(data):
    _clean(data)
    _number(data, "end_time")
    _number(data, "state", 0, 2)
    selected = _number(data, "selected_id", 0, 255)
    gifts = MN._rows(data, "gift_list", "gift_id")
    for gift in gifts.values():
        _number(gift, "item_bid", 1)
        _number(gift, "item_num", 1)
    if selected and selected not in gifts:
        raise ValueError("已选礼包不在当前列表")
    return gifts


def run_diy(bot, ctx):
    audit = _audit(bot, ctx)
    try:
        data = audit.query(29366)
        gifts = _diy(data)
        audit.records[-1]["state"] = data["state"]
        if data["state"] != 1:
            return _finish(audit, "單筆豪禮", note="没有当前可领的已获得奖励；未充值或选购")
        ident = data["selected_id"]
        if not ident:
            return _finish(audit, "單筆豪禮", note="奖励待自选，未自动配置", skipped=True)
        selected = gifts[ident]

        def verified(after):
            updated = _diy(after)
            return (after["state"] == 2 and after["selected_id"] == ident
                    and updated.get(ident) == selected)

        audit.claim(29368, {}, 29366, {}, verified,
                    ack=lambda reply: not reply.get("_trailing"))
        return _finish(audit, "單筆豪禮")
    except Exception as error:
        return _finish(audit, "單筆豪禮", f"{type(error).__name__}：{error}")


def _pass(data):
    _clean(data)
    _number(data, "end_time")
    _number(data, "group_id")
    _number(data, "activity")
    _number(data, "junior_status", 0, 1)
    _number(data, "senior_status", 0, 1)
    rows = MN._rows(data, "reward_list", "reward_id", "status1", allowed=(0, 1))
    for row in rows.values():
        _number(row, "status2", 0, 1)
    return rows


def run_battle_pass(bot, ctx):
    import battlepass_runtime as passes
    import task_feature as TF
    options = ((ctx.get("params") or {}).get("actclaim") or {})
    result = passes.run_battlepass(
        TF.make_r(bot, ctx.get("log")), {
            "claim": True, "dry_run": options.get("dry_run", False),
            "unlock_profitable": False, "max_claim": 50},
        ctx.get("log"), ctx.get("stop"), queries=(29331,))
    result.detail = "招募戰令：" + result.detail + "；仅检查已解锁档位，未开通或购买"
    return result


def _self_rows(data, config):
    _clean(data)
    _number(data, "end_time")
    if not isinstance(data.get("gift_list"), list):
        raise ValueError("自选礼包列表未确认")
    result = {}
    for ident, gift in enumerate(data["gift_list"], 1):
        cfg = config.get(str(ident))
        if not isinstance(gift, dict) or not isinstance(cfg, dict):
            raise ValueError("自选礼包配置未匹配")
        charge = _number(gift, "charge_id")
        limit = _number(gift, "limit_buy", 0, 255)
        count = _number(gift, "buy_times", 0, limit)
        if (_number(cfg, "gift_id", 1) != ident or charge != _number(cfg, "charge_id")
                or limit > _number(cfg, "limit_buy", 0, 255)):
            raise ValueError("自选礼包价格或限额与配置未匹配")
        slots = MN._rows(gift, "slot_list", "slot_id")
        if not isinstance(cfg.get("slots"), dict):
            raise ValueError("自选礼包选项配置无效")
        for slot, row in slots.items():
            choice = [_number(row, "item_id", 1), _number(row, "num", 1)]
            if choice not in cfg["slots"].get(str(slot), []):
                raise ValueError("自选物品不在当前配置")
        result[ident] = {"charge": charge, "limit": limit, "count": count, "slots": slots}
    return result


def _choices(ctx, config):
    raw = (((ctx.get("params") or {}).get("actclaim") or {}).get("self_select_choices") or "")
    choices = json.loads(raw) if isinstance(raw, str) and raw else raw or {}
    if not isinstance(choices, dict):
        raise ValueError("零元自选参数必须是JSON对象")
    result = {}
    for key, slots in choices.items():
        ident = int(key)
        cfg = config.get(str(ident))
        if str(ident) != str(key) or not isinstance(cfg, dict) or cfg.get("charge_id") != 0:
            raise ValueError("只允许配置零元礼包，未配置付费礼包")
        if not isinstance(slots, dict):
            raise ValueError("自选档位参数无效")
        result[ident] = {}
        for slot_key, choice in slots.items():
            slot = int(slot_key)
            if (str(slot) != str(slot_key) or not isinstance(choice, list)
                    or len(choice) != 2 or any(type(value) is not int or value <= 0 for value in choice)
                    or choice not in cfg["slots"].get(str(slot), [])):
                raise ValueError("自选物品参数不在当前配置")
            result[ident][slot] = choice
    return result


def run_self_select(bot, ctx):
    audit = _audit(bot, ctx)
    notes = []
    try:
        config = _config("self_select")
        choices = _choices(ctx, config)
        data = audit.query(29301)
        gifts = _self_rows(data, config)
        if set(choices) - set(gifts):
            raise ValueError("指定自选礼包未在服务端列表")
        for ident, gift in gifts.items():
            if gift["charge"] != 0 or gift["count"] >= gift["limit"]:
                continue
            for slot, choice in choices.get(ident, {}).items():
                current = gift["slots"].get(slot)
                if current and [current["item_id"], current["num"]] == choice:
                    continue
                values = {"gift_id": ident, "slot_id": slot, "item_id": choice[0], "num": choice[1]}

                def verified(after):
                    fresh = _self_rows(after, config).get(ident, {})
                    selected = fresh.get("slots", {}).get(slot, {})
                    return (fresh.get("charge") == 0 and fresh.get("count") == gift["count"]
                            and [selected.get("item_id"), selected.get("num")] == choice)

                after = audit.claim(29302, values, 29301, {}, verified, count=False,
                                    ack=lambda reply: reply.get("gift_id") == ident
                                    and not reply.get("_trailing"))
                if not audit.dry:
                    gift = _self_rows(after, config)[ident]
            required = {int(key) for key in config[str(ident)]["slots"]}
            available = set(gift["slots"]) | set(choices.get(ident, {}))
            if available != required:
                notes.append(f"零元礼包{ident}仍需自选，未自动选择")
                continue
            if audit.dry:
                audit.planned += 1
                continue
            while gift["count"] < gift["limit"]:
                before = gift

                def verified(after):
                    fresh = _self_rows(after, config).get(ident, {})
                    return (fresh.get("charge") == 0 and fresh.get("limit") == before["limit"]
                            and fresh.get("count") == before["count"] + 1
                            and fresh.get("slots") == before["slots"])

                data = audit.claim(29303, {"gift_id": ident}, 29301, {}, verified,
                                   ack=lambda reply: not reply.get("_trailing"))
                gift = _self_rows(data, config)[ident]
        return _finish(audit, "3折自選", note="；".join(notes), skipped=bool(notes))
    except Exception as error:
        return _finish(audit, "3折自選", f"{type(error).__name__}：{error}")
