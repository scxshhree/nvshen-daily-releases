"""Server catalog discovery; no activity commands or executable downloads."""

from copy import deepcopy
import hashlib
import json
import os
from pathlib import Path
import tempfile
import threading

from paths import app_path


POLL_SECONDS = 300
_LOCK = threading.RLock()
IDENTITY_FIELDS = ("bid", "camp_id", "panel_type", "cli_type")


def scope_for(bot, channel=None):
    role = getattr(bot, "role", {}) or {}
    channel = channel or getattr(getattr(getattr(bot, "ol", None), "ch", None), "id", None)
    if (not isinstance(channel, str) or not channel
            or type(role.get("rid")) is not int or role["rid"] <= 0
            or not isinstance(role.get("srv_id"), str) or not role["srv_id"]):
        raise ValueError("活动自动发现缺少渠道或角色身份")
    return {"channel": channel, "srv_id": role["srv_id"], "rid": role["rid"]}


def state_path(scope):
    key = hashlib.sha256(json.dumps(scope, sort_keys=True).encode("utf-8")).hexdigest()
    return Path(app_path("activity_discovery")) / (key + ".json")


def _catalog(snapshot):
    activities, ends = snapshot.get("activities"), snapshot.get("ends")
    if not isinstance(activities, list) or not isinstance(ends, dict):
        raise ValueError("活动发现快照缺失")
    result = {}
    for row in activities:
        if (not isinstance(row, dict)
                or any(type(row.get(key)) is not int or not 0 <= row[key] <= maximum
                       for key, maximum in (("bid", 0xffffffff), ("camp_id", 0xffffffff),
                                            ("panel_type", 255), ("cli_type", 0xffffffff),
                                            ("remain_sec", 0xffffffff)))
                or row["bid"] <= 0 or str(row["bid"]) in result
                or not isinstance(row.get("title"), str)):
            raise ValueError("活动发现目录身份或内容无效")
        end = ends.get(row["bid"])
        if (not isinstance(end, dict) or end.get("bid") != row["bid"]
                or type(end.get("end_time")) is not int or not 0 <= end["end_time"] <= 0xffffffff
                or type(end.get("code")) is not int or not 0 <= end["code"] <= 255):
            raise ValueError("活动发现结束时间未完整确认")
        result[str(row["bid"])] = dict(
            {key: row[key] for key in IDENTITY_FIELDS}, title=row["title"],
            end_time=end["end_time"], end_code=end["code"])
    if set(ends) != {row["bid"] for row in activities}:
        raise ValueError("活动发现结束时间与目录不一致")
    return result


def compare(previous, current):
    old = (previous or {}).get("activities", {})
    added = sorted(set(current) - set(old), key=int)
    removed = sorted(set(old) - set(current), key=int)
    changed = sorted((key for key in set(old) & set(current) if old[key] != current[key]), key=int)
    return {"first": previous is None, "added": added, "removed": removed, "changed": changed}


def next_check(activities, server_now, interval=POLL_SECONDS):
    # A server may briefly return the expired catalog while switching batches.
    expiries = [row["end_time"] + 2 for row in activities.values()
                if row["end_time"] > server_now]
    delay = min([interval] + [expiry - server_now for expiry in expiries])
    if any(0 < row["end_time"] <= server_now for row in activities.values()):
        delay = min(delay, 30)
    return max(5, delay)


def record_snapshot(bot, snapshot, channel=None, path=None, now=None):
    """Commit only a completed, pinned query. Each role has an atomic cache."""
    scope = scope_for(bot, channel)
    current = _catalog(snapshot)
    captured = int(now if now is not None else bot.cli.now())
    path = Path(path) if path is not None else state_path(scope)
    with _LOCK:
        previous = None
        if path.is_file():
            try:
                if path.stat().st_size > 4 * 1024 * 1024:
                    raise ValueError("活动发现缓存过大")
                previous = json.loads(path.read_text(encoding="utf-8"))
                if (previous.get("schema") != 1 or previous.get("scope") != scope
                        or not isinstance(previous.get("activities"), dict)
                        or not isinstance(previous.get("history"), list)
                        or type(previous.get("capturedAt")) is not int):
                    raise ValueError("活动发现缓存身份或版本无效")
            except (OSError, ValueError, AttributeError) as error:
                raise ValueError("活动发现缓存损坏，原文件已保留") from error
        delta = compare(previous, current)
        history = deepcopy((previous or {}).get("history", []))
        if any(delta[key] for key in ("added", "removed", "changed")):
            history.append(dict(delta, capturedAt=captured))
        data = {"schema": 1, "scope": scope, "capturedAt": captured,
                "activities": current, "history": history[-32:]}
        path.parent.mkdir(parents=True, exist_ok=True)
        name = None
        try:
            with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=path.parent,
                                             prefix=path.stem + "-", suffix=".tmp",
                                             delete=False) as output:
                name = output.name
                json.dump(data, output, ensure_ascii=False, indent=2)
                output.flush()
                os.fsync(output.fileno())
            os.replace(name, path)
        finally:
            if name is not None and os.path.exists(name):
                os.unlink(name)
    return dict(delta, capturedAt=captured,
                previousAt=previous["capturedAt"] if previous else None, count=len(current),
                delay=next_check(current, captured), path=str(path))


def panel_gaps(activities):
    """Missing source mappings are hints, not verdicts on reward-route support."""
    from activity_hub import load_map
    mapping = load_map().get("panel_types", {})
    return [deepcopy(row) for row in activities if str(row["panel_type"]) not in mapping]


class RefreshSchedule:
    """Monotonic scheduling avoids countdown drift and wall-clock adjustments."""

    def __init__(self):
        self.due = 0
        self.failures = 0
        self.push_epoch = 0
        self.started_epoch = 0
        self.paused = False
        self.boundary = None

    def ready(self, now, push_epoch, server_now=None):
        if self.paused:
            return False
        return (push_epoch != self.push_epoch or now >= self.due
                or self.boundary is not None and server_now is not None
                and server_now >= self.boundary)

    def started(self, push_epoch):
        self.started_epoch = push_epoch

    def finished(self, ok, now, delay=POLL_SECONDS, boundary=None):
        self.push_epoch = self.started_epoch
        self.boundary = boundary
        if ok:
            self.failures = 0
            self.due = now + delay
        else:
            self.failures += 1
            self.due = now + min(POLL_SECONDS, 30 * 2 ** min(self.failures - 1, 4))

