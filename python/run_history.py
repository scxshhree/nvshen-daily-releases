"""Immutable redacted account results, independent of gameplay transaction ledgers."""

from datetime import datetime
import json
from pathlib import Path
import uuid
import gzip
import os

from paths import APP_DIR
from session_log import redact
from unattended_runtime import atomic_json

HISTORY_DIR = Path(APP_DIR) / "result_history"
SECRET_KEYS = {"password", "pwd", "token", "access_token", "refresh_token",
               "secret", "ticket", "credential", "session_key", "logsign", "sdk_code",
               "authorization", "passwd", "pw", "sign"}


def clean(value, secrets=()):
    if isinstance(value, dict):
        return {str(key): "[redacted]" if str(key).lower() in SECRET_KEYS else clean(item, secrets)
                for key, item in value.items()}
    if isinstance(value, (list, tuple)):
        return [clean(item, secrets) for item in value]
    if isinstance(value, str):
        return redact(value, secrets)
    if value is None or type(value) in (bool, int, float):
        return value
    return str(type(value).__name__)


def save_result(label, kind, result, logs=(), secrets=()):
    now = datetime.now().astimezone()
    record = clean({"schema": 1, "at": now.isoformat(), "label": label, "kind": kind,
                    "result": result, "logs": list(logs)[-2000:]}, secrets)
    raw = json.dumps(record, ensure_ascii=False, allow_nan=False).encode("utf-8")
    if len(raw) > 8_000_000:
        raise ValueError("执行详情过大，未保存历史")
    path = HISTORY_DIR / (now.strftime("%Y%m%d-%H%M%S-%f-") + uuid.uuid4().hex + ".json")
    atomic_json(path, record)
    return path


def read_record(path):
    path = Path(path)
    if path.resolve().parent not in (HISTORY_DIR.resolve(), (HISTORY_DIR / "archive").resolve()) or path.is_symlink():
        raise ValueError("历史记录路径无效")
    if path.stat().st_size > 8_000_000:
        raise ValueError("历史记录过大")
    if path.name.endswith(".json.gz"):
        with gzip.open(path, "rb") as stream:
            raw = stream.read(8_000_001)
        if len(raw) > 8_000_000:
            raise ValueError("归档解压内容过大")
        value = json.loads(raw.decode("utf-8"))
    else:
        value = json.loads(path.read_text(encoding="utf-8"))
    if (not isinstance(value, dict) or value.get("schema") != 1
            or not isinstance(value.get("result"), dict)
            or not isinstance(value.get("logs"), list)
            or any(not isinstance(value.get(key), str) for key in ("at", "label", "kind"))):
        raise ValueError("历史记录格式无效")
    return clean(value)


def recent(limit=200, offset=0, label="", date_from="", date_to="", issues_only=False, stop=None):
    paths = sorted(list(HISTORY_DIR.glob("*.json")) + list(
        (HISTORY_DIR / "archive").glob("*.json.gz")), key=lambda path: path.name, reverse=True)
    rows = []
    for path in paths:
        if stop is not None and stop():
            break
        try:
            value = read_record(path)
        except (ValueError, OSError, EOFError):
            value = {"at": "", "label": path.name, "kind": "",
                     "result": {"state": "记录无法读取", "detail": "保留原文件"}}
        if label and label.casefold() not in value["label"].casefold():
            continue
        date = value["at"][:10]
        if date_from and date < date_from or date_to and date > date_to:
            continue
        if issues_only and value["result"].get("state", "").startswith("✅"):
            continue
        rows.append((path, value))
        if len(rows) >= offset + limit:
            break
    return rows[offset:offset + limit]


def archive_old(days=30, now=None, stop=None):
    """Compress verified execution history only; never touch receipt/lock folders."""
    from datetime import timedelta
    now = now or datetime.now().astimezone()
    cutoff = now - timedelta(days=days)
    if type(days) is not int or days < 1:
        raise ValueError("归档天数无效")
    archived = 0
    for path in sorted(HISTORY_DIR.glob("*.json")):
        if stop is not None and stop():
            break
        if path.is_symlink():
            continue
        try:
            record = read_record(path)
            stamp = datetime.fromisoformat(record["at"])
            if stamp.tzinfo is None or stamp >= cutoff:
                continue
            raw = path.read_bytes()
            # Failures/unknowns stay in original full detail, including their logs.
            destination = HISTORY_DIR / "archive" / (path.name + ".gz")
            destination.parent.mkdir(parents=True, exist_ok=True)
            if destination.exists():
                continue
            temporary = destination.with_suffix(".tmp-" + uuid.uuid4().hex)
            try:
                with temporary.open("xb") as output:
                    output.write(gzip.compress(raw))
                    output.flush()
                    os.fsync(output.fileno())
                if gzip.decompress(temporary.read_bytes()) != raw or path.read_bytes() != raw:
                    raise ValueError("归档校验失败，原文件保留")
                os.replace(str(temporary), str(destination))
                if path.read_bytes() != raw:
                    raise ValueError("原记录已变化，未移除")
                path.unlink()
                archived += 1
            finally:
                if temporary.exists():
                    temporary.unlink()
        except (ValueError, OSError, EOFError):
            continue
    return archived


from PyQt5 import QtCore


class HistoryWorker(QtCore.QThread):
    def __init__(self, options, archive=False, parent=None):
        super().__init__(parent)
        self.options, self.archive = options, archive
        self.rows, self.count, self.error = [], 0, ""

    def run(self):
        try:
            if self.archive:
                self.count = archive_old(stop=self.isInterruptionRequested)
            self.rows = recent(**self.options, stop=self.isInterruptionRequested)
        except Exception as error:
            self.error = type(error).__name__ + ": " + str(error)
