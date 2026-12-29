"""Durable per-role records for sequence-rank matching and settlement."""

from contextlib import contextmanager
from datetime import datetime
import hashlib
import json
from pathlib import Path
import uuid

from paths import APP_DIR
from unattended_runtime import atomic_json
from historical_other_terminal import operation_terminal

RECEIPTS = Path(APP_DIR) / "elite_match_receipts"


def identity(role):
    if (not isinstance(role, dict) or type(role.get("rid")) is not int or role["rid"] <= 0
            or not isinstance(role.get("srv_id"), str) or not role["srv_id"]):
        raise ValueError("序列段位角色身份未确认")
    return [role["rid"], role["srv_id"]]


@contextmanager
def exclusive(role):
    import msvcrt
    key = hashlib.sha256(json.dumps(identity(role)).encode()).hexdigest()
    folder = RECEIPTS / key
    folder.mkdir(parents=True, exist_ok=True)
    with (folder / "operation.lock").open("a+b") as handle:
        if not handle.seek(0, 2):
            handle.write(b"\0")
            handle.flush()
        handle.seek(0)
        try:
            msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
        except OSError as error:
            raise ValueError("此角色已有序列段位操作") from error
        try:
            yield folder
        finally:
            handle.seek(0)
            msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)


def pending(folder, role):
    result = []
    for path in sorted(folder.glob("*.json")):
        row = json.loads(path.read_text(encoding="utf-8"))
        if (row.get("schema") != 1 or row.get("identity") != identity(role)
                or row.get("status") not in ("pending", "finished")
                and not operation_terminal(row, "status", identity(role))):
            raise ValueError("序列段位记录无效，未继续")
        if row["status"] == "pending":
            result.append((path, row))
    if len(result) > 1:
        raise ValueError("存在多条未确认的序列段位记录")
    return result[0] if result else None


def reserve(folder, role, now, combat_type, cycle, target=None):
    if pending(folder, role):
        raise ValueError("存在未确认的序列段位记录")
    path = folder / (datetime.now().strftime("%Y%m%d-%H%M%S-%f-") + uuid.uuid4().hex[:8] + ".json")
    row = {"schema": 1, "identity": identity(role), "status": "pending",
           "started": now, "combatType": combat_type, "period": cycle["period"],
           "startTime": cycle["start_time"], "endTime": cycle["end_time"], "target": target}
    atomic_json(path, row)
    return path, row
