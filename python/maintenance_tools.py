"""Local, bounded diagnostic exports and allowlisted settings-only restoration."""

import base64
from datetime import datetime
import hashlib
import json
from pathlib import Path
import re
import sys
import uuid
import zipfile

from credential_store import atomic_bytes
from paths import APP_DIR
from session_log import redact

CONFIG_FILES = ("task_params.json", "unattended_settings.json", "whitelist.json",
                "desktop_settings.json")
LIMIT = 2_000_000
TOTAL_LIMIT = 12_000_000
SECRET_KEYS = {"password", "password_protected", "passwd", "pwd", "pw", "token",
               "access_token", "refresh_token", "secret", "credential", "authorization",
               "logsign", "session_key", "api_key"}


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def read_limited(path, limit=LIMIT):
    if path.is_symlink():
        raise ValueError("不读取链接文件")
    with path.open("rb") as stream:
        raw = stream.read(limit + 1)
    if len(raw) > limit:
        raise ValueError("文件超过导出大小上限")
    return raw


def no_secrets(value):
    if isinstance(value, dict):
        for key, item in value.items():
            if str(key).casefold() in SECRET_KEYS:
                raise ValueError("配置含凭据字段，未导出或恢复")
            no_secrets(item)
    elif isinstance(value, list):
        for item in value:
            no_secrets(item)


def sanitized(value, secrets=()):
    from run_history import clean, SECRET_KEYS as HISTORY_SECRETS
    if isinstance(value, dict):
        return {str(key): "[redacted]" if str(key).casefold() in SECRET_KEYS | HISTORY_SECRETS
                else sanitized(item, secrets) for key, item in value.items()}
    if isinstance(value, list):
        return [sanitized(item, secrets) for item in value]
    return clean(value, secrets)


def validate_config(name, raw):
    value = json.loads(raw.decode("utf-8-sig"))
    if not isinstance(value, dict):
        raise ValueError("配置必须为对象")
    no_secrets(value)
    if name == "unattended_settings.json":
        from care_settings import validate
        validate(value)
    elif name == "desktop_settings.json":
        from desktop_runtime import validate
        validate(value)
    elif name == "task_params.json":
        import task_config as TC
        for key, row in value.items():
            if key not in TC.TASK_PARAMS or not isinstance(row, dict):
                raise ValueError("任务配置含未知任务或无效分项")
    elif name == "whitelist.json":
        for key in ("names", "name_keywords", "gnames", "srv_prefixes"):
            if key in value and (not isinstance(value[key], list)
                    or any(not isinstance(item, str) for item in value[key])):
                raise ValueError("白名单名字格式无效")
        for key in ("enabled", "auto_from_roles", "allow_robots"):
            if key in value and type(value[key]) is not bool:
                raise ValueError("白名单开关无效")
        if "rids" in value and not isinstance(value["rids"], list):
            raise ValueError("白名单玩家ID格式无效")
    return value


def write_archive(destination, payloads, kind):
    destination = Path(destination)
    if destination.exists():
        raise ValueError("目标文件已存在，未覆盖")
    manifest = {"schema": 1, "kind": kind, "at": datetime.now().astimezone().isoformat(),
                "files": {name: digest(raw) for name, raw in payloads.items()}}
    temporary = destination.with_name(destination.name + "." + uuid.uuid4().hex + ".tmp")
    try:
        with zipfile.ZipFile(temporary, "x", zipfile.ZIP_DEFLATED) as archive:
            archive.writestr("manifest.json", json.dumps(manifest, ensure_ascii=False))
            for name, raw in payloads.items():
                archive.writestr(name, raw)
        # Exclusive publication avoids clobbering another export.
        with destination.open("xb") as output, temporary.open("rb") as source:
            try:
                while True:
                    block = source.read(65536)
                    if not block:
                        break
                    output.write(block)
                output.flush()
                __import__("os").fsync(output.fileno())
            except Exception:
                output.close()
                destination.unlink()
                raise
    finally:
        if temporary.exists():
            temporary.unlink()
    return manifest


def backup_settings(destination, root=None):
    root = Path(root or APP_DIR)
    ensure_restore_clear(root)
    payloads = {}
    for name in CONFIG_FILES:
        path = root / name
        if path.exists():
            raw = read_limited(path)
            validate_config(name, raw)
            payloads[name] = raw
    if not payloads:
        raise ValueError("没有已保存的配置")
    if any(read_limited(root / name) != raw for name, raw in payloads.items()):
        raise ValueError("配置在备份时发生变化，请重试")
    return write_archive(destination, payloads, "settings-backup")


def inspect_backup(source):
    with zipfile.ZipFile(source) as archive:
        entries = archive.infolist()
        names = [entry.filename for entry in entries]
        if (len(names) != len(set(names)) or "manifest.json" not in names
                or not set(names) <= set(CONFIG_FILES) | {"manifest.json"}
                or any(entry.file_size > LIMIT or entry.flag_bits & 1 for entry in entries)
                or sum(entry.file_size for entry in entries) > TOTAL_LIMIT):
            raise ValueError("备份含重复、额外、加密或超大文件，未恢复")
        manifest = json.loads(archive.read("manifest.json"))
        if (not isinstance(manifest, dict) or type(manifest.get("schema")) is not int
                or manifest["schema"] not in (1, 2)
                or manifest.get("kind") != "settings-backup"
                or not isinstance(manifest.get("files"), dict)
                or set(manifest["files"]) != set(names) - {"manifest.json"}
                or not manifest["files"]):
            raise ValueError("备份清单无效")
        payloads = {name: archive.read(name) for name in manifest["files"]}
    for name, raw in payloads.items():
        if digest(raw) != manifest["files"][name]:
            raise ValueError("备份校验失败，未恢复")
        validate_config(name, raw)
    return payloads


def journal_path(root):
    return Path(root) / "settings_restore.pending.json"


def ensure_restore_clear(root=None):
    if journal_path(root or APP_DIR).exists():
        raise ValueError("上次配置恢复尚未完成，请先恢复原配置；未启动托管")


def rollback_restore(root=None):
    root = Path(root or APP_DIR)
    path = journal_path(root)
    if not path.exists():
        return False
    journal = json.loads(read_limited(path, TOTAL_LIMIT).decode("utf-8"))
    if (not isinstance(journal, dict) or journal.get("schema") != 1
            or not isinstance(journal.get("files"), dict)
            or not journal["files"] or not set(journal["files"]) <= set(CONFIG_FILES)):
        raise ValueError("配置恢复日志无效，保留现场")
    originals = {}
    for name, row in journal["files"].items():
        if not isinstance(row, dict) or set(row) != {"before", "after"}:
            raise ValueError("配置恢复日志条目无效")
        before = None if row["before"] is None else base64.b64decode(row["before"], validate=True)
        after = base64.b64decode(row["after"], validate=True)
        validate_config(name, after)
        if before is not None:
            validate_config(name, before)
        current = read_limited(root / name) if (root / name).exists() else None
        if current not in (before, after):
            raise ValueError("恢复期间配置被其他操作修改，未覆盖新资料")
        originals[name] = before
    for name, before in originals.items():
        if before is None:
            if (root / name).exists():
                (root / name).unlink()
        else:
            atomic_bytes(root / name, before)
    path.unlink()
    return True


def _merge_task_params(raw, before):
    incoming = validate_config("task_params.json", raw)
    merged = {} if before is None else validate_config("task_params.json", before)
    complete = all(key in incoming and row.keys() <= incoming[key].keys()
                   for key, row in merged.items())
    # A portable ZIP may omit both whole tasks and individual saved fields.
    for key, patch in incoming.items():
        row = merged.setdefault(key, {})
        if "dry_run" in patch:
            preview = patch["dry_run"]
            if type(preview) is not bool:
                raise ValueError("任务的只查看开关无效，未恢复")
            if row.get("dry_run") is True and not preview:
                raise ValueError("备份会关闭已保存的只查看，请在对应任务设置中修改")
        row.update(patch)
    if complete:
        return raw.removeprefix(b"\xef\xbb\xbf")
    result = json.dumps(merged, ensure_ascii=False, indent=1).encode("utf-8")
    if len(result) > LIMIT:
        raise ValueError("合并后的任务配置超过大小上限，未恢复")
    return result


def restore_settings(source, root=None):
    root = Path(root or APP_DIR)
    ensure_restore_clear(root)
    payloads = inspect_backup(source)
    before = {name: read_limited(root / name) if (root / name).exists() else None for name in payloads}
    if "task_params.json" in payloads:
        payloads["task_params.json"] = _merge_task_params(
            payloads["task_params.json"], before["task_params.json"])
    journal = {"schema": 1, "files": {
        name: {"before": base64.b64encode(raw).decode("ascii") if raw is not None else None,
               "after": base64.b64encode(payloads[name]).decode("ascii")}
        for name, raw in before.items()}}
    marker = journal_path(root)
    # The exclusive journal also prevents two simultaneous restore operations.
    with marker.open("xb") as stream:
        stream.write(json.dumps(journal).encode("ascii"))
        stream.flush()
        __import__("os").fsync(stream.fileno())
    try:
        for name, raw in payloads.items():
            current = read_limited(root / name) if (root / name).exists() else None
            if current != before[name]:
                raise ValueError("配置已被其他操作修改，未覆盖")
            atomic_bytes(root / name, raw)
        if any(read_limited(root / name) != raw for name, raw in payloads.items()):
            raise ValueError("恢复后的配置校验失败")
    except Exception:
        rollback_restore(root)
        raise
    marker.unlink()
    return sorted(payloads)


def export_diagnostics(destination, root=None, label="", date_from="", date_to=""):
    import app_info as AI
    root = Path(root or APP_DIR)
    secrets = []
    accounts = root / "accounts_saved.json"
    if accounts.exists():
        from credential_store import decode_accounts
        for row in decode_accounts(json.loads(read_limited(accounts).decode("utf-8-sig"))):
            secrets.append(row.get("password", ""))
    payloads, skipped = {}, []
    metadata = {"schema": 1, "build": AI.BUILD, "version": AI.VERSION,
                "executableHash": digest(Path(sys.executable).read_bytes()) if getattr(sys, "frozen", False) else None,
                "label": label, "dateFrom": date_from, "dateTo": date_to,
                "skipped": skipped}
    for name in CONFIG_FILES:
        path = root / name
        if path.exists():
            payloads["settings/" + name] = json.dumps(sanitized(
                json.loads(read_limited(path).decode("utf-8-sig")), secrets),
                ensure_ascii=False).encode("utf-8")
    # Reuse the bounded historical reader, including lossless archives.
    history_root = root / "result_history"
    candidates = sorted(list(history_root.glob("*.json")) + list(
        (history_root / "archive").glob("*.json.gz")), key=lambda path: path.name, reverse=True)
    for path in candidates[:1000]:
        try:
            raw = read_limited(path, 8_000_000)
            if path.suffix == ".gz":
                import gzip
                with gzip.open(path, "rb") as stream:
                    raw = stream.read(8_000_001)
                if len(raw) > 8_000_000:
                    raise ValueError("历史解压内容过大")
            value = json.loads(raw.decode("utf-8"))
            date = value["at"][:10]
            if (label and label.casefold() not in value["label"].casefold()
                    or date_from and date < date_from or date_to and date > date_to):
                continue
            body = json.dumps(sanitized(value, secrets), ensure_ascii=False).encode("utf-8")
            if sum(map(len, payloads.values())) + len(body) > TOTAL_LIMIT:
                skipped.append("history-size-limit")
                break
            payloads["history/" + path.name.removesuffix(".gz")] = body
            if len([name for name in payloads if name.startswith("history/")]) >= 50:
                break
        except (ValueError, OSError, KeyError, EOFError):
            skipped.append("unreadable-history")
    # Account-specific exports omit shared logs because they can mix accounts.
    if not label:
        logs = sorted((root / "logs").glob("gui_*.log*"),
                      key=lambda path: path.stat().st_mtime, reverse=True)
        for path in logs[:3]:
            day = datetime.fromtimestamp(path.stat().st_mtime).date().isoformat()
            if date_from and day < date_from or date_to and day > date_to:
                continue
            try:
                raw = redact(read_limited(path, 2_100_000).decode("utf-8", errors="replace"), secrets).encode("utf-8")
                if sum(map(len, payloads.values())) + len(raw) <= TOTAL_LIMIT:
                    payloads["logs/" + path.name] = raw
            except (ValueError, OSError):
                skipped.append("unreadable-log")
    payloads["environment.json"] = json.dumps(metadata, ensure_ascii=False).encode("utf-8")
    return write_archive(destination, payloads, "redacted-diagnostics")
