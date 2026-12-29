"""Labyrinth merchant snapshots and explicitly confirmed single purchases."""

from collections import Counter
from copy import deepcopy
import hashlib
import json
import os
from pathlib import Path

from daily_rewards_runtime import _PinnedClaimSession
from query_runtime import validate_fields


def receipt_path(identity):
    from paths import APP_DIR
    token = json.dumps(identity, ensure_ascii=True, sort_keys=True).encode("ascii")
    return Path(APP_DIR) / "exploration_receipts" / (hashlib.sha256(token).hexdigest() + ".json")


class SpendReceipt:
    """Reserve before sending; uncertain writes remain fenced across restarts."""

    def __init__(self, role, *identity, allow_confirmed=False):
        if (not isinstance(role, dict) or type(role.get("rid")) is not int or role["rid"] <= 0
                or not isinstance(role.get("srv_id"), str) or not role["srv_id"]):
            raise ValueError("探索消费角色身份未确认")
        self.identity = [role["rid"], role["srv_id"], *identity]
        self.path = receipt_path(self.identity)
        self.handle = None
        self.allow_confirmed, self.history = allow_confirmed, []

    def __enter__(self):
        self.path.parent.mkdir(parents=True, exist_ok=True)
        try:
            self.handle = self.path.with_suffix(".lock").open("x", encoding="ascii")
            if self.path.exists():
                previous = json.loads(self.path.read_text(encoding="utf-8"))
                if (not self.allow_confirmed or previous.get("schema") != 1
                        or previous.get("identity") != self.identity or previous.get("state") != "confirmed"):
                    raise ValueError("此项探索消费已有执行记录，未重复发送；请查看原结果")
                self.history = previous.pop("history", [])
                if not isinstance(self.history, list):
                    raise ValueError("探索消费历史损坏，未发送")
                self.history.append(previous)
        except Exception:
            self.close()
            raise
        return self

    def save(self, state, **values):
        if self.handle is None:
            raise ValueError("探索消费未持有记录锁")
        value = dict(schema=1, identity=self.identity, state=state, history=self.history, **values)
        temporary = self.path.with_suffix(".tmp")
        with temporary.open("w", encoding="utf-8") as stream:
            json.dump(value, stream, ensure_ascii=True, indent=2)
            stream.flush()
            os.fsync(stream.fileno())
        temporary.replace(self.path)

    def close(self):
        if self.handle is not None:
            self.handle.close()
            self.handle = None
            self.path.with_suffix(".lock").unlink()

    def __exit__(self, *_):
        self.close()


def catalog(codec, reply, command=20632):
    validate_fields(codec.recv[str(command)], reply)
    rows, seen = deepcopy(reply["list"]), set()
    for row in rows:
        if (not row["id"] or row["id"] in seen or not row["bid"] or not row["num"]
                or not row["pay_type"] or row["pay_type"] == 15
                or row["is_buy"] not in (0, 1) or row["discount"] > 10):
            raise ValueError("隕落迷宮商店商品、数量或消耗无效")
        seen.add(row["id"])
    return sorted(rows, key=lambda row: row["id"])


def verify_delta(client, cursor, before, after, money, delta):
    from task_feature import ASSET_NAME2ID
    fields = {bid: name for name, bid in ASSET_NAME2ID.items()}
    if any(bid in fields for bid in delta):
        pushes = [raw for code, raw in client.frames[cursor:] if code == 10302]
        newest = pushes[-1] if pushes else None
        if isinstance(newest, bytes):
            newest = client.codec.decode(10302, newest)
        validate_fields(client.codec.recv["10302"], newest)
        if any(newest[fields[bid]] != money[fields[bid]] for bid in delta if bid in fields):
            raise ValueError("探索资源与本次推送不符，未重复消费")
    if any(after[bid] != before[bid] + change for bid, change in delta.items()):
        raise ValueError("探索扣款或道具到账未确认，未重复消费")


class ShopSession(_PinnedClaimSession):
    def __init__(self, reader, stop=None):
        super().__init__(reader, stop, "隕落迷宮商店")
        self.codec = self.reader.client.codec
        self.day = int(self.reader.client.now() + 28800) // 86400

    def check(self):
        super().check()
        if int(self.reader.client.now() + 28800) // 86400 != self.day:
            raise ValueError("探索消费已跨日，请重新查看")

    def request(self, command, body=None):
        if command not in (20600, 20632, 20633, 10500):
            raise ValueError("迷宫商店不允许其它操作")
        reply = self.query(command, body)
        validate_fields(self.codec.recv[str(command)], reply)
        return reply

    def cycle(self):
        from daily_plus import labyrinth_base
        base = labyrinth_base(self.request(20600))
        now = self.reader.client.now()
        if (base["start_time"] > now or base["start_time"] and not base["end_time"]
                or base["end_time"] and now >= base["end_time"] - 60):
            raise ValueError("迷宫周期未确认或即将重置，未消费")
        return [base["start_time"], base["end_time"]]

    def snapshot(self):
        role = getattr(self.bot, "role", {}) or {}
        before = self.cycle()
        rows = catalog(self.codec, self.request(20632))
        if self.cycle() != before:
            raise ValueError("迷宫商店周期已变化")
        self.check()
        return dict(role=[role.get("rid"), role.get("srv_id")], cycle=before, rows=rows)

    def resources(self):
        from exchange_runtime import Session
        return Session.resources(self)


def buy(reader, snapshot, target, stop=None):
    """One UI-authorized shelf entry, with no automatic retry or next item."""
    session = ShopSession(reader, stop)
    if not isinstance(snapshot, dict) or target not in snapshot.get("rows", []):
        raise ValueError("未选择已查询的商品")
    # Native buy replies have uint8 IDs, while the catalog has uint32 IDs.
    if target["is_buy"] or not 1 <= target["id"] <= 255:
        raise ValueError("商品已售完或购买应答无法关联")
    if session.snapshot() != snapshot:
        raise ValueError("角色、周期、商品或价格已变化，请重新查看")
    before, _ = session.resources()
    if before[target["pay_type"]] < target["pay_val"]:
        raise ValueError("购买余额不足")
    if session.snapshot() != snapshot:
        raise ValueError("购买前货架已变化，请重新查看")
    session.check()
    role = getattr(session.bot, "role", None)
    from spending import spending
    # Some servers omit both timestamps. Fresh unsold stock can rearm a fully
    # delivered purchase, but never a pending/unknown one or a calendar guess.
    with spending(session.reader.client, "merchant",
                  target["pay_val"] if target["pay_type"] == 3 else 0, before[3]) as debit, \
            SpendReceipt(role, "merchant", snapshot["cycle"], target["id"],
                      allow_confirmed=snapshot["cycle"] == [0, 0]) as receipt:
        receipt.save("pending", target=target, before=dict(before))
        session.check()
        cursor = len(session.reader.client.frames)
        debit.sent()
        ack = session.request(20633, {"id": target["id"]})
        if ack["code"] != 1 or ack["id"] != target["id"]:
            raise ValueError("商店购买应答未确认，未重复购买")
        fresh = session.snapshot()
        expected = deepcopy(snapshot)
        next(row for row in expected["rows"] if row["id"] == target["id"])["is_buy"] = 1
        if fresh != expected:
            raise ValueError("购买后售罄状态未独立确认，未重复购买")
        after, money = session.resources()
        delta = Counter()
        delta[target["pay_type"]] -= target["pay_val"]
        delta[target["bid"]] += target["num"]
        verify_delta(session.reader.client, cursor, before, after, money, delta)
        session.check()
        debit.confirm(target["pay_val"] if target["pay_type"] == 3 else 0,
                      target["num"] if target["bid"] == 3 else 0)
        receipt.save("confirmed", target=target, before=dict(before), after=dict(after))
        return fresh
