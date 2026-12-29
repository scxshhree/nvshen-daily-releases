"""Current-user Windows credential protection; never fall back to plaintext."""

import base64
from copy import deepcopy
import ctypes
from ctypes import wintypes
import json
import os
from pathlib import Path
import tempfile

FIELD = "password_protected"
PREFIX = "dpapi-user-v1:"


class CredentialError(ValueError):
    pass


def _crypt(raw, decrypt=False):
    if os.name != "nt":
        raise CredentialError("本地密码保护需要 Windows；未改为明文保存")

    class Blob(ctypes.Structure):
        _fields_ = [("size", wintypes.DWORD), ("data", ctypes.POINTER(ctypes.c_ubyte))]

    buffer = ctypes.create_string_buffer(raw)
    source = Blob(len(raw), ctypes.cast(buffer, ctypes.POINTER(ctypes.c_ubyte)))
    target = Blob()
    library = ctypes.WinDLL("crypt32", use_last_error=True)
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.LocalFree.argtypes = [ctypes.c_void_p]
    kernel.LocalFree.restype = ctypes.c_void_p
    if decrypt:
        operation = library.CryptUnprotectData
        operation.argtypes = [ctypes.POINTER(Blob), ctypes.c_void_p, ctypes.c_void_p,
                              ctypes.c_void_p, ctypes.c_void_p, wintypes.DWORD,
                              ctypes.POINTER(Blob)]
        arguments = [ctypes.byref(source), None, None, None, None, 1, ctypes.byref(target)]
    else:
        operation = library.CryptProtectData
        operation.argtypes = [ctypes.POINTER(Blob), wintypes.LPCWSTR, ctypes.c_void_p,
                              ctypes.c_void_p, ctypes.c_void_p, wintypes.DWORD,
                              ctypes.POINTER(Blob)]
        arguments = [ctypes.byref(source), "Nvshen local credentials", None,
                     None, None, 1, ctypes.byref(target)]
    operation.restype = wintypes.BOOL
    if not operation(*arguments):
        raise CredentialError("密码保护无法完成，请使用原 Windows 用户与原电脑，或重新导入账号")
    try:
        return ctypes.string_at(target.data, target.size)
    finally:
        kernel.LocalFree(ctypes.cast(target.data, ctypes.c_void_p))


def protect(raw):
    return PREFIX + base64.b64encode(_crypt(raw)).decode("ascii")


def unprotect(value):
    if not isinstance(value, str) or not value.startswith(PREFIX):
        raise CredentialError("本地受保护密码格式无效")
    try:
        return _crypt(base64.b64decode(value[len(PREFIX):], validate=True), decrypt=True)
    except (ValueError, TypeError) as error:
        raise CredentialError("本地受保护密码无法读取，原账号文件未修改") from error


def encode_accounts(rows):
    if not isinstance(rows, list) or any(not isinstance(row, dict) for row in rows):
        raise CredentialError("账号列表格式无效")
    result = deepcopy(rows)
    for row in result:
        password = row.pop("password", "")
        if not isinstance(password, str):
            raise CredentialError("密码必须为文本")
        row[FIELD] = protect(password.encode("utf-8"))
    return result


def decode_accounts(rows):
    if not isinstance(rows, list) or any(not isinstance(row, dict) for row in rows):
        raise CredentialError("账号列表格式无效")
    result = deepcopy(rows)
    for row in result:
        if FIELD in row:
            if row.get("password"):
                raise CredentialError("账号文件同时包含两种密码格式，未自动覆盖")
            row["password"] = unprotect(row.pop(FIELD)).decode("utf-8")
        elif not isinstance(row.get("password", ""), str):
            raise CredentialError("账号密码格式无效")
    return result


def atomic_bytes(path, raw):
    path = Path(path)
    temporary = None
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(dir=str(path.parent), delete=False) as stream:
            temporary = Path(stream.name)
            stream.write(raw)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(str(temporary), str(path))
    finally:
        if temporary is not None and temporary.exists():
            temporary.unlink()


def save(path, rows):
    path = Path(path)
    encoded = encode_accounts(rows)
    raw = json.dumps(encoded, ensure_ascii=False, indent=1).encode("utf-8")
    if path.exists():
        previous = path.read_bytes()
        old = json.loads(previous.decode("utf-8-sig"))
        # Keep the exact old bytes recoverable, but never create a plaintext copy.
        if any("password" in row for row in old):
            backup = path.with_name(path.name + ".migration.dpapi")
            if not backup.exists():
                atomic_bytes(backup, protect(previous).encode("ascii"))
            if unprotect(backup.read_text(encoding="ascii")) != previous:
                raise CredentialError("旧账号恢复副本与当前文件不符，未覆盖账号文件")
    atomic_bytes(path, raw)
