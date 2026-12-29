"""Passive process health evidence; never logs in or starts gameplay."""

from datetime import datetime
import json
from pathlib import Path
import threading
import time
import uuid


def memory_bytes():
    import ctypes
    from ctypes import wintypes
    class Counters(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD)] + [
            (name, ctypes.c_size_t) for name in (
                "PeakWorkingSetSize", "WorkingSetSize", "QuotaPeakPagedPoolUsage",
                "QuotaPagedPoolUsage", "QuotaPeakNonPagedPoolUsage", "QuotaNonPagedPoolUsage",
                "PagefileUsage", "PeakPagefileUsage")]
    value = Counters()
    value.cb = ctypes.sizeof(value)
    kernel = ctypes.WinDLL("kernel32")
    kernel.GetCurrentProcess.restype = wintypes.HANDLE
    psapi = ctypes.WinDLL("psapi")
    psapi.GetProcessMemoryInfo.argtypes = [wintypes.HANDLE, ctypes.c_void_p, wintypes.DWORD]
    if not psapi.GetProcessMemoryInfo(kernel.GetCurrentProcess(), ctypes.byref(value), value.cb):
        return None
    return value.WorkingSetSize


class HealthLog:
    def __init__(self, directory):
        self.started = time.monotonic()
        self.previous = self.started
        self.path = Path(directory) / ("health-" + datetime.now().strftime("%Y%m%d-%H%M%S-")
                                       + uuid.uuid4().hex + ".jsonl")
        self.path.parent.mkdir(parents=True, exist_ok=True)

    def sample(self, window):
        now = time.monotonic()
        state = getattr(window, "_care_state", None)
        roles = state.value["roles"].values() if state is not None else ()
        blocked = sum(any(row.get(kind + "_state") in ("blocked", "reserved")
                          for kind in ("daily", "maintenance", "gem", "interstellar", "labyrinth"))
                      for row in roles)
        value = {"at": datetime.now().astimezone().isoformat(), "uptime_seconds": round(now - self.started, 1),
                 "sample_gap_seconds": round(now - self.previous, 1), "memory_bytes": memory_bytes(),
                 "python_threads": threading.active_count(), "blocked_roles": blocked,
                 "caretaker_enabled": bool(state is not None and state.value["enabled"]),
                 "busy": window._operation_active()}
        import app_info
        import os
        value.update(build=app_info.BUILD, pid=os.getpid())
        self.previous = now
        # A one-minute cadence produces about 0.5 MB per day; cap a single run.
        if not self.path.exists() or self.path.stat().st_size < 20_000_000:
            with self.path.open("a", encoding="utf-8") as stream:
                stream.write(json.dumps(value, allow_nan=False) + "\n")
        return value
