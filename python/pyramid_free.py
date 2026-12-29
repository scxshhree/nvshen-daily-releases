"""Only the native first-free prayer, with a durable no-replay receipt."""

from collections import Counter
from contextlib import contextmanager
from copy import deepcopy
import hashlib
import json
import os
from pathlib import Path

from daily_rewards_runtime import _PinnedClaimSession, _options, _typed_reward_reply, _error
from paths import APP_DIR
from query_runtime import bag_snapshot_rows, validate_fields
from task_registry import TaskResult

BID, PANEL, CLI, TICKET, SLOTS = 993105, 207, 55, 720009, 10
RECEIPT_DIR = Path(APP_DIR) / "pyramid_free_receipts"


def native_state(codec, reply):
    value = deepcopy(_typed_reward_reply(codec, 30111, reply))
    ids = [row["id"] for row in value["list"]]
    if (value["cnt"] > SLOTS or len(ids) != value["cnt"] or len(ids) != len(set(ids))
            or any(not 1 <= ident <= SLOTS for ident in ids)):
        raise ValueError("盛典祈願次数与奖池记录不一致")
    return value


def receipt_path(role):
    if (len(role) < 2 or type(role[0]) is not int or role[0] <= 0
            or not isinstance(role[1], str) or not role[1]):
        raise ValueError("盛典祈願角色身份缺失")
    return RECEIPT_DIR / (hashlib.sha256(json.dumps(list(role[:2])).encode()).hexdigest() + ".json")


def _validate_receipt(value, role):
    if (not isinstance(value, dict) or set(value) != {"version", "role", "pending", "completed"}
            or type(value["version"]) is not int or value["version"] != 1
            or not isinstance(value["role"], list) or len(value["role"]) != 2
            or type(value["role"][0]) is not int or value["role"] != list(role[:2])):
        raise ValueError("盛典祈願收据身份或结构无效")
    for field in ("pending", "completed"):
        item = value[field]
        if item is None:
            continue
        keys = {"camp_id", "end_time", "day"} if field == "pending" else {"camp_id", "end_time", "slot"}
        if (not isinstance(item, dict) or set(item) != keys
                or any(type(number) is not int or number < 0 for number in item.values())
                or item["camp_id"] == 0 or item["end_time"] == 0
                or field == "completed" and not 1 <= item["slot"] <= SLOTS):
            raise ValueError("盛典祈願待核实或已完成记录无效")
    return value


def read_receipt(role):
    path = receipt_path(role)
    if not path.exists():
        return {"version": 1, "role": list(role[:2]), "pending": None, "completed": None}
    with path.open("rb") as source:
        raw = source.read(65537)
    if len(raw) > 65536:
        raise ValueError("盛典祈願收据超过大小上限")
    return _validate_receipt(json.loads(raw.decode("utf-8")), role)


@contextmanager
def receipt(role):
    path = receipt_path(role)
    path.parent.mkdir(parents=True, exist_ok=True)
    lock = path.with_suffix(".lock")
    try:
        handle = lock.open("x", encoding="utf-8")
    except FileExistsError:
        raise RuntimeError("盛典祈願已有执行或遗留锁，未发送")
    try:
        saved = read_receipt(role)

        def write(pending, completed=None):
            updated = dict(saved, pending=deepcopy(pending),
                           completed=deepcopy(saved["completed"] if completed is None else completed))
            _validate_receipt(updated, role)
            temporary = path.with_suffix(".tmp")
            with temporary.open("w", encoding="utf-8") as output:
                json.dump(updated, output, ensure_ascii=False, indent=2)
                output.flush()
                os.fsync(output.fileno())
            temporary.replace(path)
            saved.update(updated)
        yield saved, write
    finally:
        handle.close()
        lock.unlink()


def holiday_assets(client):
    """10350 is a login snapshot; 10351 updates that same socket's asset map."""
    balances = None
    for command, raw in client.frames:
        if command not in (10350, 10351):
            continue
        value = raw if isinstance(raw, dict) else client.codec.decode(command, raw)
        validate_fields(client.codec.recv[str(command)], value)
        ids = [row["id"] for row in value["holiday_assets"]]
        if any(ident <= 0 for ident in ids) or len(ids) != len(set(ids)):
            raise ValueError("盛典祈願活动资产身份重复或无效")
        if command == 10350:
            balances = {}
        if balances is None:
            raise ValueError("盛典祈願没有原会话活动资产初始快照")
        balances.update((row["id"], row["val"]) for row in value["holiday_assets"])
    if balances is None:
        raise ValueError("盛典祈願活动资产快照缺失，未抽取")
    return balances


def run_free(reader, params=None, log=None, stop=None, expected_event=None):
    log = log or (lambda _: None)
    summary = {"kind": "pyramid-first-free", "draws": 0, "accepted": False,
               "unknownWrite": False, "previewOnly": True, "allLootVerified": False}
    session = None

    def result(ok, detail, preview=False):
        return TaskResult(ok, summary["draws"], detail,
                          [summary] + (session.records if session else []),
                          skipped=preview, idle=ok and not preview and summary["draws"] == 0)

    try:
        ps = _options(params, ("dry_run", "free_pyramid"))
        if not ps.get("free_pyramid", True):
            return result(True, "盛典祈願首次免费已关闭，未查询或抽取", True)
        if stop is not None and not callable(stop):
            raise ValueError("盛典祈願停止开关无效")
        session = _PinnedClaimSession(reader, stop, "盛典祈願")
        codec, client = session.reader.client.codec, session.reader.client
        saved = read_receipt(session.identity)
        now = client.now()
        if type(now) is not int or now < 0:
            raise ValueError("盛典祈願服务器时间无效")
        day, deadline = (now + 28800) // 86400, [None]

        def check():
            session.check()
            now = client.now()
            if (type(now) is not int or now < 0 or (now + 28800) // 86400 != day
                    or deadline[0] is not None and now >= deadline[0]):
                raise RuntimeError("盛典祈願跨日、已到期或时间变化，未继续")

        def query(command, values=None):
            check()
            value = deepcopy(_typed_reward_reply(codec, command, session.query(command, values)))
            check()
            return value

        def catalog():
            entries = query(16601)["holiday_list"]
            ids = [row["bid"] for row in entries]
            if len(ids) != len(set(ids)) or any(ident <= 0 for ident in ids):
                raise ValueError("盛典祈願目录身份重复或无效")
            entry = next((row for row in entries if row["bid"] == BID), None)
            if entry is None or entry["remain_sec"] == 0:
                return None, None
            if (entry["panel_type"] != PANEL or entry["cli_type"] != CLI or not entry["camp_id"]
                    or sum(row["panel_type"] == PANEL and row["remain_sec"] > 0 for row in entries) != 1):
                raise ValueError("盛典祈願当前页面或奖池身份不唯一")
            if expected_event is not None and any(
                    entry[key] != expected_event.get(key) for key in ("bid", "camp_id", "panel_type", "cli_type")):
                raise ValueError("盛典祈願活动批次已变化")
            ends = query(16605, {"bid_list": [{"bid": BID}]})["status"]
            if (len(ends) != 1 or ends[0]["bid"] != BID or ends[0]["code"] != 1
                    or ends[0]["end_time"] <= client.now()):
                raise ValueError("盛典祈願结束时间未确认")
            return entry, ends[0]["end_time"]

        def resources():
            from nvshen_bot import valid_asset_snapshot
            items = Counter()
            for command in (10500, 10501, 10502, 10503):
                for item in bag_snapshot_rows(query(command)):
                    items[item["base_id"]] += item["quantity"]
            money = session.reader.assets(refresh=True, secs=0)
            check()
            if not valid_asset_snapshot(money):
                raise ValueError("盛典祈願资源快照无效")
            return {"items": dict(items), "money": {key: money[key] for key in ("gold", "red_gold", "coin")},
                    "holiday": holiday_assets(client)}

        if saved["pending"] is not None:
            summary.update(unknownWrite=True, pendingReceipt=deepcopy(saved["pending"]))
            if not ps.get("dry_run", False):
                raise RuntimeError("盛典祈願存在历史未确认请求，未重发")
        entry, end = catalog()
        if entry is None:
            return result(True, "盛典祈願当前未开放，未抽取", ps.get("dry_run", False))
        deadline[0] = end
        before = native_state(codec, query(30111))
        summary.update(event=entry, endTime=end, before=before)
        if before["end_time"] == 0:
            return result(True, "盛典祈願已结束，未抽取", ps.get("dry_run", False))
        if before["cnt"] != 0:
            return result(True, "盛典祈願首次免费已用，未消耗奖券或鑽石", ps.get("dry_run", False))
        if ps.get("dry_run", False):
            return result(True, "盛典祈願首次免费可用；仅预览，未抽取", True)
        completed = saved["completed"]
        if completed and end <= completed["end_time"]:
            raise RuntimeError("盛典祈願本期首次免费已有本地确认，未重复抽取")
        summary["previewOnly"] = False
        with receipt(session.identity) as (locked, write):
            if locked != saved:
                raise RuntimeError("盛典祈願本地记录已变化，未发送")
            before_resources = resources()
            current, current_end = catalog()
            fresh = native_state(codec, query(30111))
            if (current is None or current_end != end
                    or any(current[key] != entry[key] for key in ("bid", "camp_id", "panel_type", "cli_type"))
                    or fresh["cnt"] != 0 or fresh["list"] or fresh["end_time"] == 0):
                raise ValueError("盛典祈願免费状态或批次已变化，未发送")
            check()
            write({"camp_id": entry["camp_id"], "end_time": end, "day": day})
            summary.update(unknownWrite=True, beforeResources=before_resources)
            ack = query(30112)
            if ack["code"] != 1:
                raise ValueError("盛典祈願请求被拒绝，保留待核实记录且未重发")
            summary["accepted"] = True
            after = native_state(codec, query(30111))
            after_resources = resources()
            summary.update(after=after, afterResources=after_resources)
            if after["cnt"] != 1 or len(after["list"]) != 1 or after["end_time"] == 0:
                raise ValueError("盛典祈願次数与奖池结果未独立确认，未重发")
            for key in ("items", "money", "holiday"):
                if any(after_resources[key].get(ident, 0) < count
                       for ident, count in before_resources[key].items()):
                    raise ValueError("盛典祈願观察到资源减少，保留待核实记录")
            summary.update(draws=1, noSpendObserved=True, slot=after["list"][0]["id"])
            write(None, {"camp_id": entry["camp_id"], "end_time": end, "slot": summary["slot"]})
            summary["unknownWrite"] = False
        log("  盛典祈願：首次免费已确认；未继续抽取")
        return result(True, "盛典祈願确认首次免费1次；后续奖券抽取保留手动")
    except Exception as error:
        return result(False, "盛典祈願未完成：" + _error(error))
