#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★ 定时任务 —— 对标参考工具雷小伊的「时钟」按钮。

## 为什么

参考工具底部有一个时钟图标按钮（`Button` 30x32 @595,592），
用来配置**定时任务**（到点自动跑日常）。我们之前完全没有。

## 设计

**两种触发方式**：
```
daily     每天 HH:MM 跑（可选只在某几天）
interval  每隔 N 分钟跑一次
```

**判定逻辑**（每 30 秒 tick 一次）：
```
daily    : 当前 HH:MM == 目标 且 今天还没跑过 且 今天在 days 里
interval : now - last_run >= N*60 秒
```

**关键细节（都是踩过的坑）**：
1. **跨天重置**：`daily` 记 `last_date`（YYYY-MM-DD），
   换天就允许再跑 —— 不能用「24 小时内没跑过」，否则
   23:50 跑过之后第二天 00:10 就不会跑。
2. **补跑**：程序重启后，如果今天该跑但已过点（且没跑过），
   给一次**补跑**机会（可关）。
3. **防重复**：一次 tick 里同一 schedule 只触发一次。
4. **落盘**：每次跑完立刻写 `schedule.json`（断电不丢）。

## 用法

```python
from scheduler import Scheduler, load_schedules, save_schedules
sch = Scheduler(on_due=lambda s: run_tasks(s["tasks"]))
sch.start()
```

    python scheduler.py            # 列出所有定时任务
    python scheduler.py --test     # 干跑一次 tick，打印会不会触发
"""
import json
import inspect
import os
import sys
import tempfile
import time
import uuid
from copy import deepcopy
from datetime import datetime

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
except Exception:
    pass

try:
    from PyQt5 import QtCore
    _HAS_QT = True
except Exception:
    _HAS_QT = False
    QtCore = None

from paths import APP_DIR
CONF = os.path.join(APP_DIR, "schedule.json")
WEEK = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"]


# ---------------------------------------------------------------- 配置
def _blank():
    """一条空白定时任务。"""
    return {
        "id": uuid.uuid4().hex,
        "name": "新定时任务",
        "enabled": False,
        "mode": "daily",        # daily | interval
        "time": "08:00",        # daily 用
        "interval_min": 120,    # interval 用
        "days": [0, 1, 2, 3, 4, 5, 6],   # daily 用，0=周一
        "tasks": [],            # 要跑的任务 key 列表（空=全部已勾选）
        "accounts": [],         # 要跑的账号（空=当前账号）
        "catch_up": True,       # 过点补跑
        "last_run": 0,          # unix 秒
        "last_date": "",        # YYYY-MM-DD（daily 防重）
        "run_count": 0,
    }


def load_schedules():
    if not os.path.exists(CONF):
        return []
    try:
        with open(CONF, encoding="utf-8-sig") as stream:
            d = json.load(stream)
        if isinstance(d, dict):
            d = d.get("schedules") or []
        out = []
        for s in (d or []):
            if not isinstance(s, dict):
                continue
            base = _blank()
            base["id"] = None
            base.update(s)
            out.append(base)
        return out
    except Exception:
        return []


def save_schedules(schedules):
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8",
                                         dir=os.path.dirname(os.path.abspath(CONF)), delete=False) as stream:
            temporary = stream.name
            json.dump({"_note": "定时任务配置（GUI 可改）", "schedules": schedules},
                      stream, ensure_ascii=False, indent=1)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(temporary, CONF)
        return True
    except Exception:
        return False
    finally:
        if temporary:
            try:
                os.unlink(temporary)
            except OSError:
                pass


def add_schedule(schedules, **kw):
    s = _blank()
    s.update(kw)
    schedules.append(s)
    return s


# ---------------------------------------------------------------- 判定
def _clock(s):
    raw = s.get("time", "08:00")
    if (not isinstance(raw, str) or len(raw) != 5 or raw[2] != ":"
            or not raw[:2].isdigit() or not raw[3:].isdigit()):
        raise ValueError("定时时间须为 HH:MM")
    hh, mm = int(raw[:2]), int(raw[3:])
    if not 0 <= hh <= 23 or not 0 <= mm <= 59:
        raise ValueError("定时时间超出范围")
    return hh, mm


def _valid(s):
    if (not isinstance(s, dict) or type(s.get("enabled")) is not bool
            or s.get("mode") not in ("daily", "interval")
            or type(s.get("catch_up", True)) is not bool
            or s.get("dispatch_state", "") not in ("", "reserved", "unknown", "started", "not_started")
            or type(s.get("run_count", 0)) is not int or s.get("run_count", 0) < 0
            or type(s.get("last_run", 0)) not in (int, float)
            or not 0 <= s.get("last_run", 0) < float("inf")):
        return False
    if s["mode"] == "interval":
        return type(s.get("interval_min")) is int and 1 <= s["interval_min"] <= 525600
    days = s.get("days")
    if (not isinstance(days, list) or any(type(day) is not int or not 0 <= day <= 6 for day in days)
            or len(set(days)) != len(days)):
        return False
    try:
        _clock(s)
        return True
    except ValueError:
        return False


def due_reason(s, now=None, catch_up_window_min=180):
    """判断一条定时任务此刻是否该跑。

    返回 None（不跑）或原因字符串（该跑）。

    ★ daily 的跨天重置用 `last_date` 比较，不是时间差 ——
      否则 23:50 跑过之后第二天 00:10 就不会跑。
    """
    if (not _valid(s) or not s.get("enabled")
            or s.get("dispatch_state") in ("reserved", "unknown")):
        return None
    now = now or datetime.now()
    today = now.strftime("%Y-%m-%d")
    mode = s.get("mode") or "daily"

    if mode == "interval":
        n = max(1, int(s.get("interval_min") or 1))
        last = float(s.get("last_run") or 0)
        if now.timestamp() - last >= n * 60:
            mins = int((now.timestamp() - last) / 60) if last else 0
            return (f"间隔 {n} 分钟已到"
                    + (f"（上次 {mins} 分钟前）" if last else "（从未跑过）"))
        return None

    # ---- daily ----
    if now.weekday() not in (s.get("days") or []):
        return None
    if s.get("last_date") == today:
        return None                      # 今天已跑过
    try:
        hh, mm = _clock(s)
    except Exception:
        return None
    target = now.replace(hour=hh, minute=mm, second=0, microsecond=0)
    if now >= target:
        late = int((now - target).total_seconds() / 60)
        if late <= 1:
            return f"到点 {hh:02d}:{mm:02d}"
        # 过点了：允许补跑（可关）
        if s.get("catch_up") and late <= catch_up_window_min:
            return f"补跑（{hh:02d}:{mm:02d} 已过 {late} 分钟）"
        if late > catch_up_window_min:
            return None                  # 过期太久，等明天
    return None


def mark_run(s, now=None):
    """标记跑过一次。"""
    now = now or datetime.now()
    s["last_run"] = now.timestamp()
    s["last_date"] = now.strftime("%Y-%m-%d")
    s["run_count"] = int(s.get("run_count") or 0) + 1
    return s


def next_run(s, now=None):
    """下次触发时间（仅用于显示）。"""
    if not _valid(s) or not s.get("enabled"):
        return "-"
    if s.get("dispatch_state") in ("reserved", "unknown"):
        return "待检查（启动结果未确认）"
    now = now or datetime.now()
    if (s.get("mode") or "daily") == "interval":
        last = float(s.get("last_run") or 0)
        if not last:
            return "立即"
        nxt = last + max(1, int(s.get("interval_min") or 1)) * 60
        left = int(nxt - now.timestamp())
        if left <= 0:
            return "已到"
        return f"{left // 60} 分 {left % 60} 秒后"
    # daily
    try:
        hh, mm = _clock(s)
    except Exception:
        return "-"
    days = s.get("days") or []
    for off in range(0, 8):
        from datetime import timedelta
        d = now + timedelta(days=off)
        if d.weekday() not in days:
            continue
        t = d.replace(hour=hh, minute=mm, second=0, microsecond=0)
        if t <= now:
            continue
        if off == 0 and s.get("last_date") == now.strftime("%Y-%m-%d"):
            continue
        left = int((t - now).total_seconds())
        if off == 0:
            return f"今天 {hh:02d}:{mm:02d}（{left // 3600} 小时后）"
        return f"{WEEK[d.weekday()]} {hh:02d}:{mm:02d}"
    return "-"


# ---------------------------------------------------------------- 调度器
if _HAS_QT:
    class Scheduler(QtCore.QObject):
        """QTimer 驱动的调度器（GUI 用）。

            sch = Scheduler(on_due=lambda s: ...)
            sch.start()
        """

        due = QtCore.pyqtSignal(dict) if hasattr(QtCore, "pyqtSignal") else None

        def __init__(self, on_due=None, interval_ms=30000, parent=None, on_ready=None):
            super().__init__(parent)
            self.on_due = on_due or (lambda s: None)
            self.on_ready = on_ready or (lambda s: True)
            self.schedules = load_schedules()
            self._fired = set()          # 本轮已触发的 id（防重复）
            self._ticking = False
            self.errors = []
            self.timer = QtCore.QTimer(self)
            self.timer.setInterval(interval_ms)
            self.timer.timeout.connect(self.tick)

        def start(self):
            self.timer.start()
            return self

        def stop(self):
            self.timer.stop()

        def reload(self):
            self.schedules = load_schedules()
            self._fired.clear()
            return self.schedules

        def tick(self, schedule_id=None):
            """Persist a reservation before calling once; busy entries stay due."""
            if self._ticking:
                return []
            self._ticking = True
            fired = []
            try:
                ids = [s.get("id") for s in self.schedules]
                for s in self.schedules:
                    if schedule_id is not None and s.get("id") != schedule_id:
                        continue
                    reason = due_reason(s)
                    sid = s.get("id")
                    if type(sid) not in (str, int) or not sid or ids.count(sid) != 1:
                        self.errors.append("定时任务身份无效或重复，未执行")
                        continue
                    if not reason or sid in self._fired:
                        continue
                    try:
                        if not self.on_ready(deepcopy(s)):
                            continue
                        signature = inspect.signature(self.on_due)
                        try:
                            signature.bind(s, reason)
                            arguments = (deepcopy(s), reason)
                        except TypeError:
                            signature.bind(s)
                            arguments = (deepcopy(s),)
                    except Exception as error:
                        self.errors.append("定时预检失败：" + type(error).__name__)
                        continue
                    before = deepcopy(s)
                    mark_run(s)
                    s["dispatch_state"] = "reserved"
                    self._fired.add(sid)
                    if not save_schedules(self.schedules):
                        s.clear()
                        s.update(before)
                        self.errors.append("定时执行预留记录保存失败，未启动；请检查后重新加载")
                        continue
                    try:
                        accepted = self.on_due(*arguments)
                    except Exception as error:
                        s["dispatch_state"] = "unknown"
                        self.errors.append("定时回调异常，未重发：" + type(error).__name__)
                        accepted = None
                    else:
                        s["dispatch_state"] = "started" if accepted is not False else "not_started"
                    if accepted is False:
                        s.clear()
                        s.update(before)
                    else:
                        fired.append(s)
                    if not save_schedules(self.schedules):
                        self.errors.append("定时启动后状态保存失败，预留记录保留，未重发")
                        if accepted is False:
                            # Keep the durable reservation in memory too if its
                            # rollback could not be persisted.
                            mark_run(s)
                            s["dispatch_state"] = "reserved"
                        continue
                    self._fired.discard(sid)
            finally:
                self._ticking = False
            return fired
else:
    class Scheduler:                  # 无 PyQt 时的退化版
        def __init__(self, on_due=None, interval_ms=30000, parent=None):
            self.on_due = on_due or (lambda s: None)
            self.schedules = load_schedules()

        def start(self):
            return self

        def stop(self):
            pass

        def reload(self):
            self.schedules = load_schedules()
            return self.schedules

        def tick(self):
            return []


# ---------------------------------------------------------------- CLI
def main():
    print("=" * 74)
    print("定时任务（schedule.json）")
    print("=" * 74)
    ss = load_schedules()
    if not ss:
        print("  （还没有定时任务 —— 在 GUI「游戏 → 定时任务」里加）")
        return
    now = datetime.now()
    for s in ss:
        flag = "✅启用" if s.get("enabled") else "⏸停用"
        if (s.get("mode") or "daily") == "interval":
            when = f"每 {s.get('interval_min')} 分钟"
        else:
            ds = "".join(WEEK[d][1] for d in (s.get("days") or []))
            when = f"{s.get('time')}（{ds}）"
        print(f"  [{s.get('id')}] {flag} {s.get('name')}")
        print(f"       触发: {when}   下次: {next_run(s, now)}")
        print(f"       任务: {s.get('tasks') or '全部已勾选'}   "
              f"派发 {s.get('run_count')} 次   上次 "
              f"{datetime.fromtimestamp(s['last_run']).strftime('%m-%d %H:%M') if s.get('last_run') else '从未'}")
        r = due_reason(s, now)
        if r:
            print(f"       ★ 现在就该跑：{r}")
    if "--test" in sys.argv:
        print("\n（--test 只打印判定，不执行）")


if __name__ == "__main__":
    main()
