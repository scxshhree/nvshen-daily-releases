"""Normal-shop cart with native quotas, independent receipts and weekly fencing."""

from collections import Counter
from contextlib import ExitStack
from copy import deepcopy
from datetime import datetime, timedelta, timezone
import hashlib
import json
from pathlib import Path
import re

from daily_rewards_runtime import _PinnedClaimSession, _error, _options, _typed_reward_reply
from query_runtime import bag_snapshot_rows
from task_registry import TaskResult

CMD_BUY, CMD_SHOP = 13402, 13401
TARGETS = ((1009, "daily", 1), (5009, "weekly", 1), (5014, "weekly", 2),
           (5015, "weekly", 5), (6006, "weekly", 1), (82010, "weekly", 2))


def load_catalog():
    from paths import res_path
    from parse_proto_mate import parse
    text = Path(res_path("src_lua/config/exchange_data.lua")).read_text(encoding="utf-8-sig")
    result = {}
    for match in re.finditer(r"Config\.ExchangeData\.(data_shop_exchage_\w+)\s*=\s*(?=\{)", text):
        rows, _ = parse(text, match.end())
        if rows == []:
            continue
        if not isinstance(rows, dict):
            raise ValueError("商城原生配置不是结构化数据表")
        for row in rows.values():
            if not isinstance(row, dict) or "item_bid" not in row or "id" not in row:
                continue
            eid = row["id"]
            if eid in result:
                raise ValueError("商城原生商品编号重复")
            result[eid] = deepcopy(row)
    for eid, _, _ in TARGETS:
        row = result.get(eid)
        if (row is None or any(type(row.get(key)) is not int or row[key] <= 0
                              for key in ("id", "type", "item_bid", "item_num", "price"))
                or row["type"] not in (1, 5, 6, 82)
                or row.get("pay_type") not in ("gold", "guild", "arena_cent", "secret_coin")):
            raise ValueError("商城购买清单的商品或支付配置无效")
    return result


def find_eid(kw_name, shop_type=None):
    return [(eid, row) for eid, row in load_catalog().items()
            if kw_name in row["item_name"] and (shop_type is None or row["type"] == shop_type)]


def stock(codec, reply, shop):
    value = deepcopy(_typed_reward_reply(codec, CMD_SHOP, reply))
    if value["code"] != 1 or value["type"] != shop or value["is_half"] not in (0, 1):
        raise ValueError("商城限购查询被拒绝或商店身份无效")
    result = {}
    for row in value["item_list"]:
        if row["item_id"] <= 0 or row["item_id"] in result:
            raise ValueError("商城限购商品编号重复或无效")
        ext = row["ext"]
        if (not ext or len({item["key"] for item in ext}) != len(ext)
                or any(item["key"] not in (1, 2, 3, 4) for item in ext)):
            raise ValueError("商城已购数量未确认")
        result[row["item_id"]] = {item["key"]: item["val"] for item in ext}
    return value, result


def quota(row, counters):
    limits = [(key, row.get(field, 0)) for key, field in (
        (4, "limit_count"), (3, "limit_month"), (2, "limit_week"), (1, "limit_day"))
        if row.get(field, 0)]
    if not limits:
        return None, 0
    key, limit = limits[0]
    current = counters.get(row["id"], {}).get(key, 0)
    if row["id"] in counters and key not in counters[row["id"]]:
        raise ValueError("商城限购周期与原生配置不符")
    if type(limit) is not int or limit <= 0 or current > limit:
        raise ValueError("商城限购数量超出原生上限")
    return key, current


def journal_path(identity):
    from paths import APP_DIR
    encoded = json.dumps(identity, ensure_ascii=True).encode()
    return Path(APP_DIR) / "mall_receipts" / (hashlib.sha256(encoded).hexdigest() + ".json")


class WeeklyReceipt:
    """Fence the requested once-weekly unlimited item across runs and processes."""
    def __init__(self, identity, now):
        if (len(identity) != 2 or type(identity[0]) is not int or identity[0] <= 0
                or not isinstance(identity[1], str) or not identity[1]):
            raise ValueError("竞技商店购买角色身份未确认")
        date = datetime.fromtimestamp(now, timezone(timedelta(hours=8))).date()
        self.week = (date - timedelta(days=date.weekday())).isoformat()
        self.path = journal_path(identity)
        self.token = json.dumps(identity, ensure_ascii=True)
        self.data = {"schema": 1, "identity": self.token, "week": self.week, "count": 0,
                     "pending": False}
        self.handle = None

    def read(self):
        if not self.path.exists():
            return deepcopy(self.data)
        value = json.loads(self.path.read_text(encoding="utf-8"))
        if (not isinstance(value, dict) or value.get("schema") != 1
                or value.get("identity") != self.token
                or type(value.get("pending")) is not bool
                or type(value.get("count")) is not int or not 0 <= value["count"] <= 1
                or not isinstance(value.get("week"), str)):
            raise ValueError("竞技商店本地周购买记录损坏，未购买")
        if value["pending"]:
            raise ValueError("竞技商店有未确认的购买，请先核账；未再次购买")
        if value["week"] == self.week:
            return value
        return deepcopy(self.data)

    def acquire(self):
        self.path.parent.mkdir(parents=True, exist_ok=True)
        try:
            self.handle = self.path.with_suffix(".lock").open("x", encoding="utf-8")
        except FileExistsError as error:
            raise ValueError("竞技商店另一个购买任务尚未释放，未重复运行") from error
        self.data = self.read()

    def write(self, **values):
        if self.handle is None:
            raise ValueError("商城周购买记录未锁定")
        self.data.update(values)
        temporary = self.path.with_suffix(".tmp")
        with temporary.open("w", encoding="utf-8") as output:
            json.dump(self.data, output, ensure_ascii=True, indent=2)
            output.flush()
            import os
            os.fsync(output.fileno())
        temporary.replace(self.path)

    def close(self):
        if self.handle is not None:
            self.handle.close()
            self.handle = None
            self.path.with_suffix(".lock").unlink()


class Session(_PinnedClaimSession):
    def __init__(self, r, stop):
        super().__init__(r, stop, "商城買物")
        self.codec = self.reader.client.codec
        self.day = int(self.reader.client.now() + 28800) // 86400

    def check(self):
        super().check()
        if int(self.reader.client.now() + 28800) // 86400 != self.day:
            raise RuntimeError("商城购买已跨日，未继续发送")

    def request(self, command, values=None):
        if command not in (13401, 13402, 10500):
            raise ValueError("商城购买不刷新、不改阵、不发送其它消费")
        reply = self.query(command, values)
        _typed_reward_reply(self.codec, command, reply)
        return reply

    def resources(self):
        bag = self.request(10500)
        money = self.reader.assets(refresh=True, secs=6)
        self.check()
        from nvshen_bot import valid_asset_snapshot
        if not valid_asset_snapshot(money) or not {"gold", "red_gold"} <= set(money):
            raise ValueError("商城支付资源未确认")
        items = Counter()
        for row in bag_snapshot_rows(bag):
            items[row["base_id"]] += row["quantity"]
        return items, money


def run_task(reader, params=None, log=None, stop=None, plan="weekly"):
    summary = {"kind": "mall-purchases", "plan": plan, "bought": 0, "planned": [],
               "skipped": [], "spent": {}, "unknownWrite": False}
    session, receipt = None, None
    stack = ExitStack()
    log = log or (lambda _: None)

    def result(ok, detail, preview=False):
        return TaskResult(ok, summary["bought"], detail,
                          [summary] + (session.records if session else []),
                          skipped=preview, idle=ok and not preview and summary["bought"] == 0)

    try:
        ps = _options(params, ("dry_run", "allow_diamonds", "allow_tokens", "allow_unlimited"))
        plan = ps.get("plan", plan)
        budget, maximum = ps.get("max_diamonds", 0), ps.get("max_total", 12)
        if (plan not in ("daily", "weekly", "all") or type(budget) is not int
                or not 0 <= budget <= 25 or type(maximum) is not int or not 0 <= maximum <= 12):
            raise ValueError("商城清单、购买上限或鑽石预算无效")
        summary["plan"] = plan
        rules, session = load_catalog(), Session(reader, stop)
        selected = [(rules[eid], period, count) for eid, period, count in TARGETS
                    if plan == "all" or period == plan]
        preview = ps.get("dry_run", False) or maximum == 0
        for row, period, wanted in selected:
            session.check()
            if summary["bought"] >= maximum and not preview:
                break
            page, counters = stock(session.codec, session.request(13401, {"type": row["type"]}), row["type"])
            key, count = quota(row, counters)
            if key is None:
                receipt = WeeklyReceipt(session.identity[:2], session.reader.client.now())
                local = receipt.read()
                count = local["count"]
            limit_field = {1: "limit_day", 2: "limit_week", 3: "limit_month", 4: "limit_count"}.get(key)
            target = min(wanted, row.get(limit_field, wanted))
            remaining = max(0, target - count)
            cost = row.get("discount", 0) or row["price"]
            if type(cost) is not int or cost <= 0 or page["is_half"]:
                raise ValueError("商城价格或额外折扣未确认，未猜测支付金额")
            summary["planned"].append({"eid": row["id"], "name": row["item_name"],
                                       "remaining": remaining, "price": cost, "pay": row["pay_type"],
                                       "nativeLimited": key is not None})
            if preview:
                receipt = None
                continue
            if not remaining:
                receipt = None
                continue
            if row["pay_type"] == "gold":
                consent = ps.get("allow_diamonds", False)
            else:
                consent = ps.get("allow_tokens", True)
            if not consent or key is None and not ps.get("allow_unlimited", False):
                summary["skipped"].append({"eid": row["id"], "reason": "consumption-not-enabled"})
                receipt = None
                continue
            if receipt is not None:
                receipt.acquire()
                remaining = min(remaining, max(0, target - receipt.data["count"]))
            for _ in range(min(remaining, maximum - summary["bought"])):
                if row["pay_type"] == "gold" and summary["spent"].get("gold", 0) + cost > budget:
                    summary["skipped"].append({"eid": row["id"], "reason": "diamond-budget"})
                    break
                items, money = session.resources()
                payment = row["pay_type"]
                if type(money.get(payment)) is not int:
                    raise ValueError("商城支付货币未在完整快照中确认")
                if money[payment] < cost:
                    summary["skipped"].append({"eid": row["id"], "reason": "insufficient-currency"})
                    break
                fresh_page, fresh = stock(session.codec, session.request(13401, {"type": row["type"]}), row["type"])
                if fresh_page != page:
                    raise ValueError("商城购买前限购或折扣已变化，未发送")
                session.check()
                from spending import spending
                debit = stack.enter_context(spending(session.reader.client, "merchant",
                    cost if payment == "gold" else 0, money["gold"]))
                if receipt is not None:
                    receipt.write(pending=True)
                cursor = len(session.reader.client.frames)
                summary["unknownWrite"] = True
                debit.sent()
                ack = session.request(13402, {"eid": row["id"], "num": 1})
                record = session.records[-1]
                if ack["code"] != 1:
                    if receipt is not None:
                        receipt.write(pending=False)
                    summary["unknownWrite"] = False
                    raise ValueError("商城购买被拒绝，未继续或重发")
                if ack["type"] != row["type"] or ack["eid"] != row["id"] or ack["is_half"] != page["is_half"]:
                    raise ValueError("商城购买回包商品或商店不匹配，未重发")
                after_page, after = stock(session.codec, session.request(13401, {"type": row["type"]}), row["type"])
                after_items, received = session.resources()
                pushes = [raw for code, raw in session.reader.client.frames[cursor:] if code == 10302]
                push = pushes[-1] if pushes else None
                if isinstance(push, bytes):
                    push = session.codec.decode(10302, push)
                _typed_reward_reply(session.codec, 10302, push)
                if (received.get(payment) != money[payment] - cost
                        or push.get(payment) != received[payment]
                        or after_items[row["item_bid"]] != items[row["item_bid"]] + row["item_num"]
                        or received["gold"] != money["gold"] - (cost if payment == "gold" else 0)
                        or received["red_gold"] != money["red_gold"]):
                    raise ValueError("商城购买扣款或入包未独立确认，未重发")
                if key is not None:
                    expected = deepcopy(counters)
                    expected.setdefault(row["id"], {})[key] = count + 1
                    if after != expected or ack["ext"] != [{"key": key, "val": count + 1}]:
                        raise ValueError("商城购买后限购数量未独立确认，未重发")
                elif after != counters or ack["ext"]:
                    raise ValueError("竞技商店无限购状态变化，未确认购买")
                if after_page["is_half"] != page["is_half"]:
                    raise ValueError("商城购买后折扣变化，未继续")
                count += 1
                debit.confirm(cost if payment == "gold" else 0)
                if receipt is not None:
                    receipt.write(count=count, pending=False)
                record.update(confirmed=True, item=row["item_bid"], quantity=row["item_num"],
                              pay=payment, cost=cost, beforeCount=count - 1, afterCount=count)
                summary["unknownWrite"] = False
                summary["bought"] += 1
                summary["spent"][payment] = summary["spent"].get(payment, 0) + cost
                page, counters = after_page, after
                log(f"  商城確認購買 {row['item_name']} ×{row['item_num']}")
            if receipt is not None:
                receipt.close()
                receipt = None
        return result(True, f"商城{'仅预览' if preview else '确认购买'}："
                      f"{len(summary['planned']) if preview else summary['bought']}"
                      f"{'项商品，未购买' if preview else '份'}", preview)
    except Exception as error:
        return result(False, "商城買物未完成：" + _error(error))
    finally:
        stack.close()
        if receipt is not None:
            receipt.close()


def mall_buy(r, log=None, plan="all", dry=True, max_total=12, **options):
    result = run_task(r, dict(options, dry_run=dry, max_total=max_total), log, plan=plan)
    return dict(result.replies[0], ok=result.ok, failed=int(not result.ok),
                msgs=[result.detail], result=result)


if __name__ == "__main__":
    print(json.dumps({str(eid): load_catalog()[eid] for eid, _, _ in TARGETS},
                     ensure_ascii=False, indent=2))
