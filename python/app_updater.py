"""Signed, EXE-only updates with isolated staging and exit-time replacement."""

import base64
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time
import urllib.parse
import urllib.request
import uuid

PUBLIC_KEY = """-----BEGIN PUBLIC KEY-----
MCowBQYDK2VwAyEAHcapp0CtZbvlRUjHGp4anr/QK2vjY8QxOU45KzRNxUc=
-----END PUBLIC KEY-----"""
MAX_EXE = 200 * 1024 * 1024
FIELDS = {"schema", "product", "version", "build", "sequence", "size", "sha256",
          "url", "notes", "published_at", "signature"}


def canonical(value):
    return json.dumps({key: item for key, item in value.items() if key != "signature"},
                      sort_keys=True, ensure_ascii=False, separators=(",", ":")).encode("utf-8")


def verify_manifest(value):
    if (not isinstance(value, dict) or set(value) != FIELDS or value["schema"] != 1
            or value["product"] != "nvshen-daily"
            or any(type(value[key]) is not int or value[key] <= 0
                   for key in ("sequence", "size", "published_at"))
            or value["size"] > MAX_EXE
            or any(not isinstance(value[key], str) or not value[key] or len(value[key]) > 4096
                   for key in ("version", "build", "sha256", "url", "signature"))
            or not re.fullmatch(r"[0-9a-f]{64}", value["sha256"])
            or not isinstance(value["notes"], str) or len(value["notes"]) > 16000):
        raise ValueError("更新清单格式无效")
    from Crypto.PublicKey import ECC
    from Crypto.Signature import eddsa
    try:
        signature = base64.b64decode(value["signature"], validate=True)
        eddsa.new(ECC.import_key(PUBLIC_KEY), "rfc8032").verify(canonical(value), signature)
    except (ValueError, TypeError) as error:
        raise ValueError("更新签名校验失败，未采用该更新") from error
    return value


def digest(path):
    result = hashlib.sha256()
    with Path(path).open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            result.update(chunk)
    return result.hexdigest()


def atomic_json(path, value):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    temp = path.with_name(path.name + "." + uuid.uuid4().hex + ".tmp")
    try:
        with temp.open("x", encoding="utf-8") as stream:
            json.dump(value, stream, ensure_ascii=False, indent=2)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(temp, path)
    finally:
        temp.unlink(missing_ok=True)


def source_url(source):
    source = str(source).strip()
    if not source:
        raise ValueError("尚未设置更新源")
    parsed = urllib.parse.urlparse(source)
    if parsed.scheme.lower() in ("https", "file"):
        if parsed.username or parsed.password:
            raise ValueError("更新地址不能包含账号密码")
        return source
    if Path(source).is_absolute():
        return Path(source).resolve().as_uri()
    raise ValueError("更新源须为 HTTPS 地址或本地完整路径")


def payload_url(source, manifest):
    source = source_url(source)
    url = urllib.parse.urljoin(source, manifest["url"])
    parsed, origin = urllib.parse.urlparse(url), urllib.parse.urlparse(source)
    if (parsed.scheme not in ("https", "file") or parsed.username or parsed.password
            or origin.scheme == "https" and parsed.scheme != "https"):
        raise ValueError("更新下载地址无效")
    return url


def open_source(url):
    response = urllib.request.urlopen(url, timeout=15)
    final = urllib.parse.urlparse(response.geturl())
    if final.scheme not in ("https", "file"):
        response.close()
        raise ValueError("更新地址发生不允许的跳转")
    return response


def check_update(source, current_sequence):
    url = source_url(source)
    with open_source(url) as stream:
        data = stream.read(65537)
    if len(data) > 65536:
        raise ValueError("更新清单过大")
    manifest = verify_manifest(json.loads(data.decode("utf-8-sig")))
    payload_url(url, manifest)
    return manifest if manifest["sequence"] > current_sequence else None


def stage_update(source, manifest, target, stopped=lambda: False, policy=None):
    verify_manifest(manifest)
    target = Path(target).resolve(strict=True)
    if target.suffix.lower() != ".exe":
        raise ValueError("只能更新主程序 EXE")
    folder = target.parent / "app_updates" / uuid.uuid4().hex
    folder.mkdir(parents=True, exist_ok=False)
    stage = folder / "payload.exe"
    total, checksum, header = 0, hashlib.sha256(), b""
    try:
        with open_source(payload_url(source, manifest)) as stream, stage.open("xb") as output:
            while True:
                if stopped():
                    raise RuntimeError("更新下载已取消")
                chunk = stream.read(256 * 1024)
                if not chunk:
                    break
                if not header:
                    header = chunk[:2]
                total += len(chunk)
                if total > manifest["size"]:
                    raise ValueError("更新包大小与清单不符")
                checksum.update(chunk)
                output.write(chunk)
        if stopped():
            raise RuntimeError("更新下载已取消")
        if (total != manifest["size"] or checksum.hexdigest() != manifest["sha256"]
                or header != b"MZ"):
            raise ValueError("更新包完整性校验失败")
        request = {"schema": 1, "target": str(target), "stage": str(stage),
                   "old_sha256": digest(target), "manifest": manifest,
                   "helper": str(folder / "updater.exe"), "wait_pids": [], "restart": False}
        if policy is not None:
            from version_policy import verify
            verify(policy)
            if policy["release"] != manifest:
                raise ValueError("发布清单与版本策略不符")
            request["policy"] = policy
        path = folder / "request.json"
        atomic_json(path, request)
        return path
    except Exception:
        stage.unlink(missing_ok=True)
        raise


def inspect_request(path):
    path = Path(path).resolve(strict=True)
    if path.stat().st_size > 65536:
        raise ValueError("更新请求过大")
    value = json.loads(path.read_text(encoding="utf-8"))
    fields = {"schema", "target", "stage", "old_sha256", "manifest", "helper", "wait_pids", "restart"}
    if (not isinstance(value, dict) or set(value) not in (fields, fields | {"policy"}) or value["schema"] != 1
            or type(value["restart"]) is not bool or not isinstance(value["wait_pids"], list)
            or len(value["wait_pids"]) > 4
            or any(type(pid) is not int or pid <= 0 for pid in value["wait_pids"])
            or not isinstance(value["old_sha256"], str)
            or not re.fullmatch(r"[0-9a-f]{64}", value["old_sha256"])):
        raise ValueError("更新请求无效")
    target, stage, helper = (Path(value[key]).resolve() for key in ("target", "stage", "helper"))
    if (path.name != "request.json" or stage != path.parent / "payload.exe"
            or helper != path.parent / "updater.exe" or target.suffix.lower() != ".exe"
            or path.parent.parent != target.parent / "app_updates"
            or not re.fullmatch(r"[0-9a-f]{32}", path.parent.name)):
        raise ValueError("更新路径不在指定程序目录内")
    verify_manifest(value["manifest"])
    if "policy" in value:
        from version_policy import verify
        verify(value["policy"])
        if value["policy"]["release"] != value["manifest"]:
            raise ValueError("更新请求的版本策略不匹配")
    if stage.stat().st_size != value["manifest"]["size"] or digest(stage) != value["manifest"]["sha256"]:
        raise ValueError("待更新 EXE 已变化")
    return value


def process_running(pid):
    if os.name != "nt":
        try:
            os.kill(pid, 0)
            return True
        except ProcessLookupError:
            return False
    import ctypes
    from ctypes import wintypes
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    kernel.OpenProcess.restype = wintypes.HANDLE
    kernel.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]
    handle = kernel.OpenProcess(0x100000, False, pid)
    if not handle:
        if ctypes.get_last_error() == 87:
            return False
        raise OSError("无法确认原进程是否退出")
    try:
        state = kernel.WaitForSingleObject(handle, 0)
        if state not in (0, 258):
            raise OSError("等待原进程状态失败")
        return state == 258
    finally:
        kernel.CloseHandle(handle)


def selfcheck(exe):
    report = Path(exe).parent / "logs" / "exe_selfcheck.txt"
    report.unlink(missing_ok=True)
    options = {"creationflags": subprocess.CREATE_NO_WINDOW} if os.name == "nt" else {}
    process = subprocess.Popen([str(exe), "--exe-selfcheck"], stdout=subprocess.DEVNULL,
                               stderr=subprocess.DEVNULL,
                               env=dict(os.environ, PYINSTALLER_RESET_ENVIRONMENT="1"), **options)
    try:
        code = process.wait(timeout=120)
    except subprocess.TimeoutExpired:
        if os.name == "nt":
            subprocess.run(["taskkill", "/F", "/T", "/PID", str(process.pid)],
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, **options)
        else:
            process.kill()
        process.wait(timeout=10)
        return False
    return code == 0 and report.is_file() and "SELFCHECK PASS" in report.read_text(encoding="utf-8")


def _apply_update_unfenced(path, timeout=180, validate_exe=selfcheck, *, native_recheck):
    request = inspect_request(path)
    folder = Path(path).resolve().parent
    receipt = {"passed": False, "rolled_back": False, "build": request["manifest"]["build"]}
    target, stage = Path(request["target"]), Path(request["stage"])
    backup = folder / "previous.exe"
    replaced = False
    try:
        deadline = time.monotonic() + timeout
        while any(process_running(pid) for pid in request["wait_pids"]):
            if time.monotonic() >= deadline:
                raise TimeoutError("原程序尚未退出，未替换")
            time.sleep(.2)
        if digest(target) != request["old_sha256"]:
            raise ValueError("主程序已被其他更新修改，未覆盖")
        native_recheck()
        stage_valid = validate_exe(stage)
        native_recheck()
        if not stage_valid:
            raise ValueError("新版启动自检未通过，保留原程序")
        inspect_request(path)
        if digest(target) != request["old_sha256"]:
            raise ValueError("主程序已变化，未覆盖")
        if backup.exists():
            raise FileExistsError("更新备份已存在")
        native_recheck()
        shutil.copy2(target, backup)
        if digest(backup) != request["old_sha256"]:
            raise ValueError("旧版本备份校验失败")
        # A permission retry is a new irreversible boundary, under the same
        # original source/SQLite guard, rather than a cached earlier approval.
        for attempt in range(30):
            native_recheck()
            if digest(target) != request["old_sha256"]:
                raise ValueError("主程序在替换重试前已变化，未覆盖外部文件")
            if digest(stage) != request["manifest"]["sha256"]:
                raise ValueError("待更新 EXE 在替换重试前已变化，未采用")
            try:
                os.replace(stage, target)
                replaced = True
                break
            except PermissionError:
                if attempt == 29:
                    raise
                time.sleep(.5)
        native_recheck()
        if digest(target) != request["manifest"]["sha256"]:
            raise ValueError("安装后自检失败")
        target_valid = validate_exe(target)
        native_recheck()
        if not target_valid or digest(target) != request["manifest"]["sha256"]:
            raise ValueError("安装后自检失败")
        native_recheck()
        receipt["passed"] = True
    except Exception as error:
        receipt["error"] = str(error)
        if replaced:
            try:
                native_recheck()
                current = digest(target)
                if current == request["old_sha256"]:
                    receipt["rolled_back"] = True
                elif current == request["manifest"]["sha256"]:
                    if digest(backup) != request["old_sha256"]:
                        raise ValueError("旧版备份已变化，未恢复")
                    shutil.copy2(backup, stage)
                    native_recheck()
                    current = digest(target)
                    if current == request["manifest"]["sha256"]:
                        if digest(stage) != request["old_sha256"]:
                            raise ValueError("旧版恢复副本已变化，未覆盖")
                        os.replace(stage, target)
                    elif current != request["old_sha256"]:
                        raise ValueError("回退前主程序已被外部修改，未覆盖外部文件")
                    receipt["rolled_back"] = digest(target) == request["old_sha256"]
                else:
                    raise ValueError("替换后主程序已被外部修改，未覆盖外部文件")
                native_recheck()
            except Exception as rollback_error:
                # Keep the verified old backup and actual target when the
                # original source can no longer authorize a rollback write.
                receipt["rollback_error"] = str(rollback_error)
    pending = target.parent / "app_updates" / "pending.json"
    try:
        native_recheck()
        expected = request["manifest"]["sha256"] if receipt["passed"] else request["old_sha256"]
        if digest(target) != expected or "rollback_error" in receipt:
            raise ValueError("更新目标或回退状态尚未确认，保留更新请求且未重启")
        if pending.is_file():
            value = json.loads(pending.read_text(encoding="utf-8"))
            if value.get("request") == str(Path(path).resolve()):
                native_recheck()
                pending.unlink()
        native_recheck()
        if receipt["passed"] and request["restart"]:
            native_recheck()
            if digest(target) != request["manifest"]["sha256"]:
                raise ValueError("重启前主程序已被外部修改，未启动")
            subprocess.Popen([str(target)], cwd=str(target.parent), close_fds=True,
                             env=dict(os.environ, PYINSTALLER_RESET_ENVIRONMENT="1"))
        native_recheck()
    except Exception as error:
        receipt["passed"] = False
        receipt.setdefault("error", str(error))
        receipt["finalization_error"] = str(error)
    atomic_json(folder / "result.json", receipt)
    return receipt


def apply_update(path, timeout=180, validate_exe=selfcheck):
    # One original unified guard covers child checks, every retry, rollback,
    # pending cleanup and restart. No second SQLite connection is acquired.
    from native_usegift_guard import replacement_guard
    request = inspect_request(path)
    receipt = None
    try:
        deadline = time.monotonic() + timeout
        while any(process_running(pid) for pid in request["wait_pids"]):
            if time.monotonic() >= deadline:
                raise TimeoutError("原程序尚未退出，未替换")
            time.sleep(.2)
        with replacement_guard(Path(request["target"]).parent) as native_recheck:
            if not callable(native_recheck):
                raise RuntimeError("原生更新来源围栏未提供最终重查，未替换或回退")
            receipt = _apply_update_unfenced(path, max(0, deadline-time.monotonic()),
                                           validate_exe, native_recheck=native_recheck)
        return receipt
    except Exception as error:
        # A guard's final exit may itself fail. Retain already known rollback
        # facts instead of inventing a new false/false receipt after a safe undo.
        if receipt is None:
            receipt = {"passed": False, "rolled_back": False, "build": request["manifest"]["build"]}
        receipt["passed"] = False
        receipt.setdefault("error", str(error))
        receipt["fence_error"] = str(error)
        atomic_json(Path(path).resolve().parent / "result.json", receipt)
        return receipt


def launch_helper(path, restart=False):
    request = inspect_request(path)
    import app_info as AI
    if request["manifest"]["sequence"] <= AI.UPDATE_SEQUENCE:
        from version_policy import permits_downgrade
        if (request["manifest"]["sequence"] == AI.UPDATE_SEQUENCE or "policy" not in request
                or not permits_downgrade(request["policy"], request["manifest"])):
            raise ValueError("未授权回退，未安装旧版本")
    if not getattr(sys, "frozen", False) or Path(sys.executable).resolve() != Path(request["target"]):
        raise ValueError("请从桌面 EXE 执行程序更新")
    request["wait_pids"] = list(dict.fromkeys([os.getpid(), os.getppid()]))
    request["restart"] = bool(restart)
    helper = Path(request["helper"])
    if helper.exists() and digest(helper) != digest(sys.executable):
        raise ValueError("更新助手文件已变化")
    if not helper.exists():
        shutil.copy2(sys.executable, helper)
    atomic_json(path, request)
    options = {"creationflags": subprocess.CREATE_NO_WINDOW} if os.name == "nt" else {}
    return subprocess.Popen([str(helper), "--apply-app-update", str(Path(path).resolve())],
                            cwd=str(helper.parent), close_fds=True,
                            env=dict(os.environ, PYINSTALLER_RESET_ENVIRONMENT="1"), **options)


def helper_main(path):
    request = inspect_request(path)
    if Path(sys.executable).resolve() != Path(request["helper"]):
        raise ValueError("更新助手路径不匹配")
    import app_info as AI
    from version_policy import permits_downgrade
    if request["manifest"]["sequence"] <= AI.UPDATE_SEQUENCE:
        if (request["manifest"]["sequence"] == AI.UPDATE_SEQUENCE or "policy" not in request
                or not permits_downgrade(request["policy"], request["manifest"])):
            raise ValueError("更新助手拒绝未授权回退")
    return 0 if apply_update(path)["passed"] else 1
