"""OS-owned account and role leases shared with the Rust client."""
import hashlib
import json
import os
from pathlib import Path
import tempfile


def default_root():
    if os.name == "nt" and os.environ.get("LOCALAPPDATA"):
        return Path(os.environ["LOCALAPPDATA"]) / "NvshenDaily/session-leases-v1"
    return Path(tempfile.gettempdir()) / "nvshen-session-leases-v1"


def _no_redirect(path):
    path = Path(path).absolute()
    for current in (path, *path.parents):
        try:
            stat = current.lstat()
        except FileNotFoundError:
            continue
        if current.is_symlink() or getattr(stat, "st_file_attributes", 0) & 0x400:
            raise RuntimeError("会话占用目录不可用")


def _key(value):
    return hashlib.sha256(json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode("utf-8")).hexdigest()


class Lease:
    def __init__(self, value, root=None):
        self._handle = None
        folder = Path(root) if root is not None else default_root()
        _no_redirect(folder)
        folder.mkdir(parents=True, exist_ok=True)
        path = folder / (_key(value) + ".lock")
        _no_redirect(path)
        handle = path.open("a+b")
        try:
            handle.seek(0)
            if os.name == "nt":
                import msvcrt
                msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
            else:
                import fcntl
                fcntl.flock(handle.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            handle.close()
            raise RuntimeError("该账号或角色正在其他窗口中使用，请先断开原连接") from None
        self._handle = handle

    @classmethod
    def account(cls, account, channel, root=None):
        if (not isinstance(account, str) or not account or len(account.encode("utf-8")) > 256
                or not isinstance(channel, str) or channel not in (
                    "gjx", "h365", "lsj", "jgg", "gk", "erolabs", "jsgame", "g18", "xigu")):
            raise ValueError("会话账号身份无效")
        return cls(["account", channel, account], root)

    @classmethod
    def role(cls, rid, server, root=None):
        if (type(rid) is not int or not 0 < rid <= 0xffffffff
                or not isinstance(server, str) or not server or len(server.encode("utf-8")) > 128):
            raise ValueError("会话角色身份无效")
        return cls(["role", rid, server], root)

    def close(self):
        handle, self._handle = self._handle, None
        if handle is not None:
            handle.close()

    def __del__(self):
        self.close()
