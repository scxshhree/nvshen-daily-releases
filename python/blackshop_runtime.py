"""Native black-market cart with fresh shelf and payment confirmations."""

from copy import deepcopy
from contextlib import ExitStack
import hashlib
import json
from pathlib import Path
import re
import uuid
from datetime import datetime

from daily_rewards_runtime import _PinnedClaimSession, _error, _options, _typed_reward_reply
from query_runtime import bag_snapshot_rows
from task_registry import TaskResult
from historical_other_terminal import operation_terminal


SHOP = 4
MAX_FREE = 5
MAX_REFRESH = 100
REFRESH_GOLD = 20


def options(params=None):
    ps = _options(params, ("dry_run", "allow_paid", "allow_diamonds", "auto_coin", "auto_refresh"))
    result = dict(auto_coin=True, auto_refresh=True, allow_diamonds=False, allow_paid=False,
                  dry_run=False, items="", max_refresh=5, coin_budget=5000000,
                  coin_reserve=1000000, diamond_budget=200)
    result.update(ps)
    parse_cart(result["items"])
    for key, maximum in (("max_refresh", 30), ("coin_budget", 2147483647),
                         ("coin_reserve", 2147483647), ("diamond_budget", 10000000)):
        if type(result[key]) is not int or not 0 <= result[key] <= maximum:
            raise ValueError("黑市刷新次数或消费预算无效")
    return result


def journal_path(role):
    from paths import APP_DIR
    if (not isinstance(role, dict) or type(role.get("rid")) is not int or role["rid"] <= 0
            or not isinstance(role.get("srv_id"), str) or not role["srv_id"]):
        raise ValueError("黑市角色身份未确认")
    token = json.dumps([role["rid"], role["srv_id"]]).encode()
    return Path(APP_DIR) / "blackshop_receipts" / (hashlib.sha256(token).hexdigest() + ".json")


class Journal:
    def __init__(self, role):
        self.path, self.handle = journal_path(role), None
        self.identity = [role["rid"], role["srv_id"]]
        self.value = None

    def __enter__(self):
        import msvcrt
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self.handle = self.path.with_suffix(".lock").open("a+b")
        try:
            if self.handle.seek(0, 2) == 0:
                self.handle.write(b"0")
                self.handle.flush()
            self.handle.seek(0)
            msvcrt.locking(self.handle.fileno(), msvcrt.LK_NBLCK, 1)
            if self.path.exists():
                value = json.loads(self.path.read_text(encoding="utf-8"))
                if (value.get("schema") != 1 or value.get("identity") != self.identity
                        or value.get("state") != "confirmed"
                        and not operation_terminal(value, "state", self.identity)):
                    raise ValueError("黑市有未确认的操作记录，未重复购买或刷新")
                self.value = value
            return self
        except Exception:
            self.__exit__()
            raise

    def save(self, state, **values):
        from unattended_runtime import atomic_json
        if self.handle is None:
            raise ValueError("黑市操作记录未持有锁")
        if self.value is None and self.path.exists():
            self.value = json.loads(self.path.read_text(encoding="utf-8"))
        current = self.value or {}
        if state == "pending" and current.get("state") != "pending":
            retained = {key: deepcopy(item) for key, item in current.items()
                        if key == "administrativeDisposition"}
            current = dict(retained, operationId=uuid.uuid4().hex,
                           startedAt=datetime.now().astimezone().isoformat())
        current = dict(current, schema=1, identity=self.identity, state=state, **values)
        if state == "confirmed":
            current.setdefault("operationId", uuid.uuid4().hex)
            current["confirmedAt"] = datetime.now().astimezone().isoformat()
            history = self.path.parent / "history" / self.path.stem
            atomic_json(history / (current["operationId"] + ".json"), current)
        atomic_json(self.path, current)
        self.value = current

    def __exit__(self, *_):
        if self.handle is not None:
            self.handle.close()
            self.handle = None


def parse_cart(text):
    if not isinstance(text, str) or len(text) > 4096:
        raise ValueError("黑市购物清单必须为商品id:份数")
    if not text.strip():
        return []
    result, seen = [], set()
    for token in text.replace("，", ",").split(","):
        match = re.fullmatch(r"\s*([0-9]+)\s*(?:[:x]\s*([0-9]+)\s*)?", token)
        if not match:
            raise ValueError("黑市购物清单格式无效，未忽略错误项")
        bid, count = int(match[1]), int(match[2] or 1)
        if not 0 < bid <= 0xffffffff or not 1 <= count <= 100 or bid in seen:
            raise ValueError("黑市商品id/份数无效或重复，未操作")
        seen.add(bid)
        result.append((bid, count))
    if len(result) > 30 or sum(count for _, count in result) > 100:
        raise ValueError("黑市购物清单超过本轮上限")
    return result


def stock(codec, reply, command=13403):
    value = deepcopy(_typed_reward_reply(codec, command, reply))
    if (value["type"] != SHOP or value["code"] != 1 or value["free_count"] > MAX_FREE
            or value["count"] > MAX_REFRESH or value["num"] > 6
            or len(value["item_list"]) > 6):
        raise ValueError("黑市货架身份、次数或状态未确认")
    seen = set()
    for row in value["item_list"]:
        if (not row["order"] or row["order"] in seen or not row["item_id"]
                or not row["item_num"] or not row["pay_type"] or row["has_buy"] > 1):
            raise ValueError("黑市格子身份、限购或商品数量无效")
        seen.add(row["order"])
    value["item_list"].sort(key=lambda row: row["order"])
    return value


def shelf_equal(first, second):
    return {key: value for key, value in first.items() if key != "msg"} == {
        key: value for key, value in second.items() if key != "msg"}


def purchase_confirmed(before, after, target):
    expected = deepcopy(before)
    for row in expected["item_list"]:
        if row["order"] == target["order"]:
            row["has_buy"] += 1
    return shelf_equal(expected, after)


class Session(_PinnedClaimSession):
    def __init__(self, reader, stop=None):
        super().__init__(reader, stop, "黑市")
        self.codec = self.reader.client.codec
        self.day = int(self.reader.client.now() + 28800) // 86400

    def check(self):
        super().check()
        if int(self.reader.client.now() + 28800) // 86400 != self.day:
            raise RuntimeError("黑市任务已跨日，未继续操作")

    def request(self, command, values=None):
        if command not in (13403, 13405, 13407, 10500):
            raise ValueError("不属于黑市购物流程")
        reply = self.query(command, values)
        _typed_reward_reply(self.codec, command, reply)
        return reply

    def money(self, bid):
        from nvshen_bot import valid_asset_snapshot
        from task_feature import ASSET_NAME2ID
        self.check()
        assets = self.reader.assets(refresh=True, secs=6)
        self.check()
        if not valid_asset_snapshot(assets) or not {"gold", "red_gold", "coin"} <= set(assets):
            raise ValueError("黑市支付资源未确认")
        fields = [name for name, identity in ASSET_NAME2ID.items() if identity == bid]
        if fields:
            if len(fields) != 1 or type(assets.get(fields[0])) is not int:
                raise ValueError("黑市支付货币未在完整资源快照中确认")
            balance = assets[fields[0]]
        else:
            bag = self.request(10500)
            balance = sum(row["quantity"] for row in bag_snapshot_rows(bag) if row["base_id"] == bid)
        return balance, assets

    def before_write(self, value):
        self.check()
        if value["refresh_time"] and self.reader.client.now() >= value["refresh_time"]:
            raise ValueError("黑市自动恢复时间已到，未发送操作")


def run_blackshop(reader, params=None, log=None, stop=None):
    summary = {"kind": "blackshop", "purchases": [], "refreshes": [],
               "pending": {}, "planned": [], "paymentVerified": False}
    session, log = None, log or (lambda _: None)
    stack = ExitStack()
    try:
        ps = options(params)
        cart = parse_cart(ps["items"])
        maximum = ps["max_refresh"] if ps["auto_refresh"] else 0
        if not cart and not ps["auto_coin"]:
            return TaskResult(True, 0, "黑市未配置购物清单，未刷新或购买", [summary], skipped=True)
        summary["pending"] = dict(cart)
        session = Session(reader, stop)
        current = stock(session.codec, session.request(13403, {"type": SHOP}))
        summary["before"] = deepcopy(current)
        summary.update(coinSpent=0, diamondSpent=0, stopReason="", skippedOffers=[])

        def candidates(value):
            return [row for row in value["item_list"] if not row["has_buy"]
                    and not row.get("pay_type2", 0) and not row.get("price2", 0)
                    and (summary["pending"].get(row["item_id"], 0) > 0
                         or ps["auto_coin"] and row["pay_type"] == 1)
                    and (row["pay_type"] == 1
                         or row["pay_type"] == 3 and ps["allow_diamonds"]
                         or row["pay_type"] not in (1, 3, 15))]

        if ps["dry_run"]:
            remaining = dict(cart)
            for row in candidates(current):
                if remaining.get(row["item_id"], 0) > 0 or ps["auto_coin"] and row["pay_type"] == 1:
                    summary["planned"].append({"item_id": row["item_id"], "order": row["order"],
                                               "num": 1, "cost": row["discount"] or row["price"],
                                               "pay_type": row["pay_type"]})
                    if row["item_id"] in remaining:
                        remaining[row["item_id"]] -= 1
            summary["lastState"] = current
            return TaskResult(True, 0, f"黑市仅预览{len(summary['planned'])}格，未刷新或购买",
                              [summary] + session.records, skipped=True)

        journal = stack.enter_context(Journal(session.bot.role))
        skipped = set()
        while ps["auto_coin"] or any(summary["pending"].values()):
            session.check()
            ready = [row for row in candidates(current) if row["order"] not in skipped]
            if not ready and skipped:
                summary["stopReason"] = "已处理当前货架可购买商品；其余超出预算、保留额或余额"
                break
            if len(summary["purchases"]) >= 100:
                summary["stopReason"] = "已达本轮100格购买上限"
                break
            if not ready and (len(summary["refreshes"]) >= maximum or current["count"] >= MAX_REFRESH
                              or current["free_count"] == 0 and not ps["allow_paid"]):
                summary["stopReason"] = "已达刷新上限或免费次数用完"
                break
            fresh = stock(session.codec, session.request(13403, {"type": SHOP}))
            if not shelf_equal(current, fresh):
                raise ValueError("黑市操作前货架或免费次数已变化，未使用旧格子")
            if fresh["refresh_time"] and session.reader.client.now() >= fresh["refresh_time"]:
                raise ValueError("黑市自动恢复时间已到，未使用过期货架状态")
            if ready:
                target = ready[0]
                cost, currency = target["discount"] or target["price"], target["pay_type"]
                balance, before_money = session.money(currency)
                if currency == 1 and (summary["coinSpent"] + cost > ps["coin_budget"]
                                      or balance - cost < ps["coin_reserve"]):
                    reason = "已达金币预算或最低保留金币"
                    skipped.add(target["order"])
                    summary["skippedOffers"].append(dict(target, reason=reason))
                    continue
                if currency == 3 and (not ps["allow_diamonds"]
                                      or summary["diamondSpent"] + cost > ps["diamond_budget"]):
                    reason = "未授权钻石购买或已达本轮钻石预算"
                    skipped.add(target["order"])
                    summary["skippedOffers"].append(dict(target, reason=reason))
                    continue
                if balance < cost:
                    skipped.add(target["order"])
                    summary["skippedOffers"].append(dict(target, reason="支付资源不足"))
                    continue
                before_quantity, _ = session.money(target["item_id"])
                latest_balance, latest_money = session.money(currency)
                if (latest_balance != balance
                        or any(latest_money[key] != before_money[key] for key in ("gold", "red_gold", "coin"))):
                    raise ValueError("黑市付款前余额已变化，未购买；请重新读取")
                before_money = latest_money
                # Money/bag reads can outlive a shelf refresh; check once more before spending.
                stable = stock(session.codec, session.request(13403, {"type": SHOP}))
                if not shelf_equal(fresh, stable):
                    raise ValueError("黑市付款前货架已变化，未使用旧格子")
                session.before_write(stable)
                from spending import spending
                debit = stack.enter_context(spending(session.reader.client, "merchant",
                    cost if currency == 3 else 0, before_money["gold"]))
                journal.save("pending", command=13407, before=fresh, target=target,
                             cost=cost, currency=currency, beforeAssets=before_money,
                             beforeQuantity=before_quantity)
                debit.sent()
                reply = session.request(13407, {"order": target["order"], "type": SHOP,
                                                "buy_type": 1, "num": 1})
                journal.save("pending", reply=reply)
                record = session.records[-1]
                record.update(before=fresh, target=target, cost=cost, currency=currency)
                if reply["code"] != 1 or reply["order"] != target["order"] or reply["num"] != 1 or reply["type"] != SHOP:
                    raise ValueError("黑市购买未确认或身份不符，未重发")
                after = stock(session.codec, session.request(13403, {"type": SHOP}))
                after_balance, after_money = session.money(currency)
                after_quantity, _ = session.money(target["item_id"])
                record.update(after=after, beforeAssets=before_money, afterAssets=after_money)
                if (not purchase_confirmed(fresh, after, target)
                        or after_balance != balance - cost + (target["item_num"] if target["item_id"] == currency else 0)
                        or after_quantity != before_quantity + target["item_num"]
                            - (cost if target["item_id"] == currency else 0)
                        or currency != 3 and after_money["gold"] < before_money["gold"]
                        or after_money["red_gold"] < before_money["red_gold"]):
                    raise ValueError("黑市已购份数、道具到账或支付扣减未独立确认，未重发")
                debit.confirm(cost if currency == 3 else 0)
                journal.save("confirmed", command=13407, after=after, afterAssets=after_money,
                             beforeQuantity=before_quantity, afterQuantity=after_quantity)
                record["confirmed"] = True
                summary["purchases"].append({"item_id": target["item_id"], "order": target["order"],
                                             "num": 1, "cost": cost, "pay_type": currency})
                if summary["pending"].get(target["item_id"], 0) > 0:
                    summary["pending"][target["item_id"]] -= 1
                summary["coinSpent"] += cost if currency == 1 else 0
                summary["diamondSpent"] += cost if currency == 3 else 0
                summary["paymentVerified"] = True
                current = after
                log(f"  黑市已独立确认购买1格，本轮{len(summary['purchases'])}格")
            else:
                paid = fresh["free_count"] == 0
                if paid and (not ps["allow_paid"] or
                             summary["diamondSpent"] + REFRESH_GOLD > ps["diamond_budget"]):
                    summary["stopReason"] = "未授权付费刷新或已达本轮钻石预算"
                    break
                balance, before_money = session.money(3)
                if paid and balance < REFRESH_GOLD:
                    raise ValueError("黑市付费刷新钻石不足，未操作")
                stable = stock(session.codec, session.request(13403, {"type": SHOP}))
                if not shelf_equal(fresh, stable):
                    raise ValueError("黑市刷新前免费次数或货架变化，未刷新")
                session.before_write(stable)
                from spending import spending
                debit = stack.enter_context(spending(session.reader.client, "merchant",
                    REFRESH_GOLD if paid else 0, before_money["gold"]))
                journal.save("pending", command=13405, before=fresh, paid=paid, beforeAssets=before_money)
                debit.sent()
                reply = session.request(13405, {"type": SHOP})
                journal.save("pending", reply=reply)
                record = session.records[-1]
                after_reply = stock(session.codec, reply, 13405)
                after = stock(session.codec, session.request(13403, {"type": SHOP}))
                after_balance, after_money = session.money(3)
                record.update(before=fresh, after=after, paid=paid,
                              beforeAssets=before_money, afterAssets=after_money)
                if (not shelf_equal(after_reply, after) or after["count"] != fresh["count"] + (1 if paid else 0)
                        or after["free_count"] != fresh["free_count"] - (0 if paid else 1)
                        or after_balance != balance - (REFRESH_GOLD if paid else 0)
                        or after_money["red_gold"] != before_money["red_gold"]):
                    raise ValueError("黑市刷新次数或实际扣费未独立确认，未重发")
                debit.confirm(REFRESH_GOLD if paid else 0)
                journal.save("confirmed", command=13405, after=after, afterAssets=after_money)
                summary["diamondSpent"] += REFRESH_GOLD if paid else 0
                record["confirmed"] = True
                summary["refreshes"].append({"paid": paid, "freeLeft": after["free_count"]})
                current = after
                log(f"  黑市刷新已确认，免费剩余{after['free_count']}次")
            summary["lastState"] = current
        summary["lastState"] = current
        pending = sum(summary["pending"].values())
        done = len(summary["purchases"])
        detail = f"黑市独立确认购买{done}格、刷新{len(summary['refreshes'])}次"
        detail += f"；消耗金币{summary['coinSpent']:,}、钻石{summary['diamondSpent']}"
        if summary["stopReason"]:
            detail += "；" + summary["stopReason"]
        if pending:
            detail += f"；尚缺{pending}份，未上架或已达刷新上限"
        return TaskResult(not pending, done, detail, [summary] + session.records)
    except Exception as error:
        return TaskResult(False, len(summary["purchases"]), "黑市未完成：" + _error(error),
                          [summary] + (session.records if session is not None else []))
    finally:
        stack.close()
