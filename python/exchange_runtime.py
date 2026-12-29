"""Current shelf/event exchanges with reserved budgets and independent receipts."""

from collections import Counter
from contextlib import ExitStack
from copy import deepcopy
import re

from daily_rewards_runtime import _PinnedClaimSession, _error, _options, _typed_reward_reply
from query_runtime import bag_snapshot_rows
from task_registry import TaskResult

SHOPS = (4, 2, 9, 16, 34, 43, 92)
DIAMONDS = {3, 4, 15}


def parse_plan(text):
    if not isinstance(text, str) or len(text) > 4096:
        raise ValueError("兑换清单必须为文本")
    if not text.strip():
        return []
    result, seen = [], set()
    for part in text.replace("，", ",").replace("；", ",").split(","):
        match = re.fullmatch(r"\s*(?:(evt|event|a):)?([0-9]+):([0-9]+)(?:\s*[*@x]\s*([0-9]+))?\s*", part, re.IGNORECASE)
        if not match:
            raise ValueError("兑换清单格式错误，未忽略错误项")
        event, first, second, count = match.groups()
        first, second, count = int(first), int(second), int(count or 1)
        kind = "evt" if event else "shelf"
        token = kind, first, second
        if (not 0 < first <= 0xffffffff or not 0 < second <= 0xffffffff
                or not 1 <= count <= 50 or token in seen or kind == "shelf" and first not in SHOPS):
            raise ValueError("兑换商品编号、份数或重复项无效")
        seen.add(token)
        result.append((*token, count))
    if len(result) > 40 or sum(row[3] for row in result) > 200:
        raise ValueError("兑换清单超过本轮上限")
    return result


def parse_keep(text):
    if not isinstance(text, str) or len(text) > 4096:
        raise ValueError("保留货币下限必须为文本")
    result = {}
    if not text.strip():
        return result
    for part in text.replace("，", ",").split(","):
        match = re.fullmatch(r"\s*([0-9]+):([0-9]+)\s*", part)
        if not match:
            raise ValueError("保留货币格式无效，未忽略错误项")
        bid, count = map(int, match.groups())
        if not 0 < bid <= 0xffffffff or not 0 <= count <= 0xffffffffffffffff or bid in result:
            raise ValueError("保留货币编号重复或数量无效")
        result[bid] = count
    return result


def options(params):
    ps = _options(params, ("dry_run", "auto", "allow_diamond"))
    plan, keep = parse_plan(ps.get("items", "")), parse_keep(ps.get("keep", ""))
    types = ps.get("types", list(SHOPS))
    if (not isinstance(types, list) or any(type(value) is not int or value not in SHOPS for value in types)
            or len(types) != len(set(types))):
        raise ValueError("兑换货架商店清单无效")
    for key, maximum, default in (("max_items", 40, 5), ("max_qty", 50, 1), ("max_diamonds", 100000, 0)):
        number = ps.get(key, default)
        if type(number) is not int or not 0 <= number <= maximum:
            raise ValueError("兑换数量或鑽石预算无效")
    if plan:
        types = list(dict.fromkeys(row[1] for row in plan if row[0] == "shelf"))
    expected = ps.get("expected_items", {})
    if (not isinstance(expected, dict) or any(
            not isinstance(key, str) or not re.fullmatch(r"[0-9]+:[0-9]+", key)
            or type(bid) is not int or bid <= 0 for key, bid in expected.items())):
        raise ValueError("兑换预期商品身份无效")
    return dict(ps, plan=plan, keep=keep, types=types,
                max_items=ps.get("max_items", 5), max_qty=ps.get("max_qty", 1),
                max_diamonds=ps.get("max_diamonds", 0))


def shelf_limit(row):
    return next((row[key] for key in ("limit_count", "limit_month", "limit_week", "limit_day")
                 if row[key]), 0)


def shelf(codec, reply, shop):
    value = deepcopy(_typed_reward_reply(codec, 13403, reply))
    if value["type"] != shop or value["code"] != 1:
        raise ValueError("兑换货架被拒绝或商店不匹配")
    seen = set()
    for row in value["item_list"]:
        if (not row["order"] or row["order"] in seen or not row["item_id"]
                or not row["item_num"] or not row["pay_type"]
                or shelf_limit(row) and row["has_buy"] > shelf_limit(row)
                or row["discount"] > row["price"]):
            raise ValueError("兑换货架商品、价格或限购无效")
        seen.add(row["order"])
    value["item_list"].sort(key=lambda row: row["order"])
    return value


def events(codec, reply):
    value = deepcopy(_typed_reward_reply(codec, 16660, reply))
    seen = set()
    for event in value["holiday_exchanges"]:
        if not event["bid"] or event["bid"] in seen or not event["end_time"]:
            raise ValueError("活动兑换身份、期限重复或缺失")
        seen.add(event["bid"])
        aims = set()
        for row in event["exchange_list"]:
            if (not row["aim"] or row["aim"] in aims or not row["expend_id"]
                    or not row["expend_num"] or not row["item_list"]
                    or row["limit_buy"] and row["buy_count"] > row["limit_buy"]
                    or len({arg["aim_args_key"] for arg in row["aim_args"]}) != len(row["aim_args"])
                    or any(not item["bid"] or not item["num"] for item in row["item_list"])):
                raise ValueError("活动兑换商品、消耗、奖励或限购无效")
            aims.add(row["aim"])
        event["exchange_list"].sort(key=lambda row: row["aim"])
    value["holiday_exchanges"].sort(key=lambda row: row["bid"])
    return value


def candidates(shelves, event_state, now):
    result = {}
    for shop, page in shelves.items():
        if page["refresh_time"] and now >= page["refresh_time"]:
            continue
        for row in page["item_list"]:
            result[("shelf", shop, row["order"])] = {
                "kind": "shelf", "owner": shop, "id": row["order"], "source": row,
                "cost": row["discount"] or row["price"], "currency": row["pay_type"],
                "left": max(0, shelf_limit(row) - row["has_buy"]) if shelf_limit(row) else 0,
                "awards": [[row["item_id"], row["item_num"]]],
                "expiry": page["refresh_time"], "locked": False}
    for event in event_state["holiday_exchanges"]:
        if event["end_time"] <= now:
            continue
        for row in event["exchange_list"]:
            locked = any(arg["aim_args_key"] == 3 and arg["aim_args_val"] != 1 for arg in row["aim_args"])
            result[("evt", event["bid"], row["aim"])] = {
                "kind": "evt", "owner": event["bid"], "id": row["aim"], "source": row,
                "cost": row["expend_num"], "currency": row["expend_id"],
                "left": max(0, row["limit_buy"] - row["buy_count"]) if row["limit_buy"] else 0,
                "awards": [[item["bid"], item["num"]] for item in row["item_list"]],
                "expiry": event["end_time"], "locked": locked}
    return result


def make_plan(ps, available, balances):
    remaining, todo, pending = Counter(balances), [], []
    diamond_budget = ps["max_diamonds"]
    if ps["plan"]:
        requested = ps["plan"]
    elif ps.get("auto", True):
        choices = sorted(available.items(), key=lambda pair: (
            -(balances.get(pair[1]["currency"], 0) - ps["keep"].get(pair[1]["currency"], 0))
            // max(1, pair[1]["cost"]), pair[0]))
        requested = [(*token, ps["max_qty"]) for token, _ in choices]
    else:
        requested = []
    for kind, first, second, wanted in requested:
        if len(todo) >= ps["max_items"] or not ps["max_qty"]:
            if ps["plan"]:
                pending.append({"key": [kind, first, second], "missing": wanted, "reason": "run-limit"})
            continue
        token = kind, first, second
        row = available.get(token)
        reason, count = "not-available", 0
        if row is not None and row["cost"] > 0 and not row["locked"]:
            cur, cost = row["currency"], row["cost"]
            if cur == 15:
                reason = "ambiguous-diamond-payment"
            elif cur in DIAMONDS and not ps.get("allow_diamond", False):
                reason = "diamonds-disabled"
            else:
                count = min(wanted, row["left"], max(0, (remaining[cur] - ps["keep"].get(cur, 0)) // cost))
                if cur in DIAMONDS:
                    count = min(count, diamond_budget // cost)
                reason = "quota-or-resources"
                if count:
                    remaining[cur] -= count * cost
                    if cur in DIAMONDS:
                        diamond_budget -= count * cost
                    todo.append(dict(row, count=count))
        if ps["plan"] and count < wanted:
            pending.append({"key": list(token), "missing": wanted - count, "reason": reason})
    return todo, pending


class Session(_PinnedClaimSession):
    def __init__(self, reader, stop):
        super().__init__(reader, stop, "兌換商店")
        self.codec = self.reader.client.codec
        self.day = int(self.reader.client.now() + 28800) // 86400

    def check(self):
        super().check()
        if int(self.reader.client.now() + 28800) // 86400 != self.day:
            raise RuntimeError("兑换已跨日，未继续操作")

    def request(self, command, values=None):
        if command not in (13403, 13407, 16660, 16661, 10500):
            raise ValueError("兑换不刷新、不补购材料、不发送其它操作")
        reply = self.query(command, values)
        _typed_reward_reply(self.codec, command, reply)
        return reply

    def resources(self):
        from nvshen_bot import valid_asset_snapshot
        from task_feature import ASSET_NAME2ID
        bag = self.request(10500)
        money = self.reader.assets(refresh=True, secs=6)
        self.check()
        if not valid_asset_snapshot(money) or not {"gold", "red_gold"} <= set(money):
            raise ValueError("兑换资源快照未确认")
        items = Counter()
        for row in bag_snapshot_rows(bag):
            items[row["base_id"]] += row["quantity"]
        balances = Counter(items)
        for name, bid in ASSET_NAME2ID.items():
            if type(money.get(name)) is int:
                balances[bid] = money[name]
        return balances, money


def run_exchange(reader, params=None, log=None, stop=None):
    summary = {"kind": "exchange", "purchases": 0, "units": 0, "planned": [],
               "pending": [], "spent": {}, "unknownWrite": False}
    session, log = None, log or (lambda _: None)

    def result(ok, detail, preview=False):
        return TaskResult(ok, summary["purchases"], detail,
                          [summary] + (session.records if session else []),
                          skipped=preview, idle=ok and not preview and summary["purchases"] == 0)

    stack = ExitStack()
    try:
        ps = options(params)
        if (not ps["plan"] and not ps.get("auto", True) or ps["max_items"] == 0 or ps["max_qty"] == 0):
            return result(True, "兌換商店未配置执行项，未购买", True)
        session = Session(reader, stop)
        shelves = {shop: shelf(session.codec, session.request(13403, {"type": shop}), shop) for shop in ps["types"]}
        event_state = events(session.codec, session.request(16660))
        balances, _ = session.resources()
        available = candidates(shelves, event_state, session.reader.client.now())
        for key, bid in ps.get("expected_items", {}).items():
            owner, ident = map(int, key.split(":"))
            target = available.get(("shelf", owner, ident))
            if target is None or target["awards"][0][0] != bid:
                raise ValueError("兑换货架商品已变化，未购买其他物品")
        todo, pending = make_plan(ps, available, balances)
        summary.update(planned=deepcopy(todo), pending=pending, initialBalances=dict(balances),
                       shelvesBefore=deepcopy(shelves), eventsBefore=deepcopy(event_state))
        if ps.get("dry_run", True):
            return result(True, f"兌換商店仅预览{len(todo)}项，未消费；缺额{len(pending)}项", True)
        for target in todo:
            session.check()
            kind, owner, ident, count = (target[key] for key in ("kind", "owner", "id", "count"))
            if target["expiry"] and session.reader.client.now() >= target["expiry"]:
                raise ValueError("兑换活动或货架已到刷新时间，未使用旧清单")
            before, money = session.resources()
            currency, cost = target["currency"], target["cost"] * count
            if before[currency] - cost < ps["keep"].get(currency, 0):
                raise ValueError("兑换前余额不足或低于保留额，未发送")
            if kind == "shelf":
                page = shelf(session.codec, session.request(13403, {"type": owner}), owner)
                if page != shelves[owner]:
                    raise ValueError("兑换货架、价格或限购已变化，未使用旧格子")
            else:
                page = events(session.codec, session.request(16660))
                if page != event_state:
                    raise ValueError("兑换活动、期限或限购已变化，未使用旧条目")
            session.check()
            if target["expiry"] and session.reader.client.now() >= target["expiry"]:
                raise ValueError("兑换活动或货架已过期，未发送")
            command = 13407 if kind == "shelf" else 16661
            values = ({"order": ident, "type": owner, "buy_type": 1, "num": count}
                      if kind == "shelf" else {"bid": owner, "aim": ident, "num": count})
            cursor = len(session.reader.client.frames)
            from spending import spending
            debit = stack.enter_context(spending(session.reader.client, "merchant",
                cost if currency == 3 else 0, before[3]))
            debit.sent()
            summary["unknownWrite"] = True
            ack = session.request(command, values)
            record = session.records[-1]
            if ack["code"] != 1:
                summary["unknownWrite"] = False
                raise ValueError("兑换被拒绝，未继续下一项或重发")
            if kind == "shelf":
                if any(ack[key] != values[key] for key in ("order", "type", "num")):
                    raise ValueError("兑换购买回包身份不符，未重发")
                after_page = shelf(session.codec, session.request(13403, {"type": owner}), owner)
                expected = deepcopy(page)
                next(row for row in expected["item_list"] if row["order"] == ident)["has_buy"] += count
                if after_page != expected:
                    raise ValueError("兑换后货架已购次数未独立确认，未重发")
                shelves[owner] = after_page
            else:
                expected = deepcopy(page)
                event = next(event for event in expected["holiday_exchanges"] if event["bid"] == owner)
                row = next(row for row in event["exchange_list"] if row["aim"] == ident)
                row["buy_count"] += count
                if ack["bid"] != owner or ack["aim"] != ident or ack["buy_count"] != row["buy_count"]:
                    raise ValueError("活动兑换回包身份或次数不符，未重发")
                after_page = events(session.codec, session.request(16660))
                if after_page != expected:
                    raise ValueError("活动兑换后限购未独立确认，未重发")
                event_state = after_page
            after, received = session.resources()
            delta = Counter()
            delta[currency] -= cost
            for bid, amount in target["awards"]:
                delta[bid] += amount * count
            from task_feature import ASSET_NAME2ID
            fields = {bid: name for name, bid in ASSET_NAME2ID.items()}
            changed_assets = {bid for bid in delta if bid in fields}
            if changed_assets:
                pushes = [raw for code, raw in session.reader.client.frames[cursor:] if code == 10302]
                newest = pushes[-1] if pushes else None
                if isinstance(newest, bytes):
                    newest = session.codec.decode(10302, newest)
                _typed_reward_reply(session.codec, 10302, newest)
                if any(newest.get(fields[bid]) != received.get(fields[bid]) for bid in changed_assets):
                    raise ValueError("兑换资源读取与本次新推送不一致，未重发")
            if (any(after[bid] != before[bid] + change for bid, change in delta.items())
                    or received["gold"] != money["gold"] + delta[3]
                    or received["red_gold"] != money["red_gold"] + delta[4]):
                raise ValueError("兑换材料扣除或全部奖励到账未独立确认，未重发")
            session.check()
            debit.confirm(cost if currency == 3 else 0,
                          sum(amount * count for bid, amount in target["awards"] if bid == 3))
            record.update(confirmed=True, target=target, beforeBalances=dict(before), afterBalances=dict(after))
            summary["unknownWrite"] = False
            summary["purchases"] += 1
            summary["units"] += count
            summary["spent"][str(currency)] = summary["spent"].get(str(currency), 0) + cost
            log(f"  兌換商店确认{summary['purchases']}项、{summary['units']}份")
        summary.update(shelvesAfter=deepcopy(shelves), eventsAfter=deepcopy(event_state))
        return result(not pending, f"兌換商店确认{summary['purchases']}项、{summary['units']}份；"
                      f"未满足清单{len(pending)}项")
    except Exception as error:
        return result(False, "兌換商店未完成：" + _error(error))
    finally:
        stack.close()
