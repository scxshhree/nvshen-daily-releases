"""Administrative closure of three exact legacy spend receipt namespaces.

No login or gameplay imports. SQL is read-only: accounted is never settlement.
"""
from base64 import b64decode, b64encode
from contextlib import closing, contextmanager
from copy import deepcopy
from datetime import date
import argparse
import hashlib
import json
from pathlib import Path
import sqlite3
import time

TERMINAL = "abandonedUnknownNotConfirmed"
FOLDERS = {"quick_battle_receipts": "quickbattle", "stonedun_paid_receipts": "stonedun",
           "exploration_receipts": "activity-supplement"}
EXCLUDED_ROLE = [60170, "ns_414"]


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def _object(raw):
    def unique(pairs):
        value = {}
        for key, item in pairs:
            if key in value:
                raise ValueError("重复 JSON 字段")
            value[key] = item
        return value
    return json.loads(raw, object_pairs_hook=unique)


def _day(module, old):
    value = old["identity"][3] if module == "activity-supplement" else old["pending"]["day"]
    if module == "quickbattle":
        if not isinstance(value, str) or date.fromisoformat(value).isoformat() != value:
            raise ValueError("快速作戰原日期无效")
        return (date.fromisoformat(value) - date(1970, 1, 1)).days
    if type(value) is not int or value < 0:
        raise ValueError("原服务日无效")
    return value


def _role(module, old):
    identity = old.get("role" if module == "stonedun" else "identity")
    if (not isinstance(identity, list) or len(identity) != (4 if module == "activity-supplement" else 2) or type(identity[0]) is not int
            or identity[0] <= 0 or not isinstance(identity[1], str) or not identity[1]):
        raise ValueError("原角色绑定无效")
    return identity[:2]


def _pending(module, old):
    if module == "activity-supplement":
        if (len(old["identity"]) != 4 or old["identity"][2] != module
                or old.get("state") != "pending" or not isinstance(old.get("history"), list)):
            raise ValueError("非历史活跃补做 pending")
        return deepcopy(old)
    pending = old.get("pending")
    if (not isinstance(pending, dict) or not isinstance(old.get("confirmed"), list)
            or pending.get("cost") != (50 if module == "quickbattle" else 100)):
        raise ValueError("非目标付费 pending")
    return deepcopy(pending)


def validate_termination(value, module, role):
    if (not isinstance(value, dict) or value.get("schema") != 1 or value.get("disposition") != TERMINAL
            or value.get("settlementEstablished") is not False
            or value.get("historicalReplayAllowed") is not False or value.get("replayAllowed") is not False
            or value.get("module") != module or value.get("role") != role
            or type(value.get("resolvedAt")) is not int or value["resolvedAt"] <= 0
            or not isinstance(value.get("reason"), str) or not value["reason"]):
        raise ValueError("行政终态无效")
    raw = b64decode(value["originalBytesBase64"], validate=True)
    old = _object(raw)
    if (old != value.get("originalReceipt") or old.get("schema") != 1
            or digest(raw) != value.get("originalSha256") or _role(module, old) != role
            or _pending(module, old) != value.get("originalPending")
            or value.get("operationKey") != digest((module + ":" + digest(raw)).encode("ascii"))):
        raise ValueError("行政终态原尝试证据不符")
    return _day(module, old)


def abandoned_days(receipt, module, role):
    rows = receipt.get("administrativeTerminations", [])
    if not isinstance(rows, list) or len(rows) > 10000:
        raise ValueError("行政终态历史无效")
    keys, days = set(), []
    for row in rows:
        day = validate_termination(row, module, role)
        if row["operationKey"] in keys:
            raise ValueError("重复的原尝试终态")
        keys.add(row["operationKey"])
        if module != "activity-supplement":
            prefix = row["originalReceipt"]["confirmed"]
            if receipt.get("confirmed", [])[:len(prefix)] != prefix:
                raise ValueError("原已确认前缀被改写")
        days.append(day)
    return days


def require_new_day(receipt, module, role, new_day):
    if type(new_day) is not int or any(new_day <= day for day in abandoned_days(receipt, module, role)):
        raise ValueError("原日尝试已行政终止，禁止恢复或重放；新操作须重新读取当前状态")


def terminate(raw, module, *, resolved_at=None, reason="用户授权终止历史未知尝试，保留原始结果未知与预算上限记账"):
    old = _object(raw)
    if not isinstance(old, dict) or type(old.get("schema")) is not int or old["schema"] != 1 or module not in FOLDERS.values():
        raise ValueError("不支持的收据")
    role = _role(module, old)
    if role == EXCLUDED_ROLE:
        raise ValueError("角色仍由现存托管进程拥有，未变更")
    pending = _pending(module, old)
    _day(module, old)
    abandoned_days(old, module, role)
    item = {"schema": 1, "disposition": TERMINAL, "settlementEstablished": False,
            "historicalReplayAllowed": False, "replayAllowed": False, "module": module,
            "role": role, "originalSha256": digest(raw),
            "operationKey": digest((module + ":" + digest(raw)).encode("ascii")),
            "originalReceipt": deepcopy(old), "originalPending": pending,
            "originalBytesBase64": b64encode(raw).decode("ascii"),
            "resolvedAt": int(time.time()) if resolved_at is None else resolved_at, "reason": reason}
    validate_termination(item, module, role)
    result = deepcopy(old)
    result.setdefault("administrativeTerminations", []).append(item)
    if module == "activity-supplement":
        result["state"] = TERMINAL
        result["settlementEstablished"] = False
        result["historicalReplayAllowed"] = False
        result["replayAllowed"] = False
    else:
        result["pending"] = None
    return result


def ledger_snapshot(root):
    path = root / "diamond_spending.sqlite3"
    if not path.is_file():
        raise ValueError("原预算库不存在")
    with closing(sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)) as db:
        return [list(row) for row in db.execute("SELECT * FROM entries ORDER BY id")]


def plan(root, inventory):
    result, excluded = [], []
    for row in inventory["records"]:
        path = Path(row["file"])
        if len(path.parts) != 3 or path.parts[0] != "bot" or path.parts[1] not in FOLDERS:
            continue
        if [row["rid"], row["server"]] == EXCLUDED_ROLE:
            excluded.append(row["file"])
            continue
        leaf = root / path.parts[1] / path.parts[2]
        if leaf.is_symlink() or leaf.resolve().parent != (root / path.parts[1]).resolve():
            raise ValueError("收据路径跳转")
        raw = leaf.read_bytes()
        replacement = terminate(raw, FOLDERS[path.parts[1]])
        if _role(FOLDERS[path.parts[1]], replacement) != [row["rid"], row["server"]]:
            raise ValueError("清单与原收据绑定不符")
        result.append({"path": str(path.relative_to("bot")), "sha256": digest(raw),
                       "module": FOLDERS[path.parts[1]], "role": [row["rid"], row["server"]]})
    return {"schema": 1, "root": str(root.resolve()), "operations": result, "excluded": excluded,
            "ledgerSnapshotSha256": digest(json.dumps(ledger_snapshot(root), ensure_ascii=True).encode("ascii"))}


@contextmanager
def operation_lock(path, module):
    lock = path.with_suffix(".lock")
    handle = lock.open("a+b" if module == "quickbattle" else "xb")
    locked = False
    try:
        if module == "quickbattle":
            import msvcrt
            if not handle.seek(0, 2):
                handle.write(b"\0")
                handle.flush()
            handle.seek(0)
            msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
            locked = True
        yield
    finally:
        if locked:
            handle.seek(0)
            msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
        handle.close()
        if module != "quickbattle":
            lock.unlink()


def apply_plan(document):
    from unattended_runtime import atomic_json
    root = Path(document["root"]).resolve()
    before = ledger_snapshot(root)
    if digest(json.dumps(before, ensure_ascii=True).encode("ascii")) != document["ledgerSnapshotSha256"]:
        raise ValueError("预算库在计划后变化，请重建只读计划")
    prepared = []
    for row in document["operations"]:
        relative = Path(row["path"])
        if (relative.is_absolute() or len(relative.parts) != 2 or relative.parts[0] not in FOLDERS
                or FOLDERS[relative.parts[0]] != row["module"] or relative.suffix != ".json"):
            raise ValueError("计划路径不在限定模块")
        path = root / relative
        if path.is_symlink() or path.resolve() != path.absolute():
            raise ValueError("收据路径跳转")
        raw = path.read_bytes()
        if digest(raw) != row["sha256"] or _role(row["module"], _object(raw)) != row["role"]:
            raise ValueError("原收据在计划后变化")
        prepared.append((row, path, raw, terminate(raw, row["module"])))
    completed = []
    for row, path, raw, value in prepared:
        with operation_lock(path, row["module"]):
            if path.read_bytes() != raw:
                raise ValueError("持锁后原收据发生变化")
            atomic_json(path, value)
            if _object(path.read_bytes()) != value:
                raise ValueError("终态写入后复读不符")
            completed.append(str(path))
    if ledger_snapshot(root) != before:
        raise ValueError("预算库发生外部变化；没有将 accounted 改为 confirmed")
    return completed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path)
    parser.add_argument("--inventory", type=Path)
    parser.add_argument("--plan", type=Path)
    parser.add_argument("--apply", type=Path)
    args = parser.parse_args()
    if args.apply:
        print(json.dumps({"closed": apply_plan(_object(args.apply.read_bytes()))}, ensure_ascii=False, indent=2))
    elif args.root and args.inventory and args.plan:
        document = plan(args.root.resolve(), _object(args.inventory.read_bytes()))
        args.plan.write_text(json.dumps(document, ensure_ascii=False, indent=2), encoding="utf-8")
        print(json.dumps({"planned": len(document["operations"]), "excluded": document["excluded"]}, ensure_ascii=False))
    else:
        parser.error("使用 --root BOT --inventory JSON --plan JSON 预览，或 --apply PLAN 执行")


if __name__ == "__main__":
    main()
