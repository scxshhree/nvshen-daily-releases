#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""同账号登录间隔与失败退避；不同账号不默认串行。

EOF、超时和网关无回包不是 SDK 限流证据。只把明确频繁提示/HTTP429
识别为限流。失败退避是本地恢复策略，不代表已判断出服务端失败原因。
状态文件供下次启动恢复，不提供跨进程原子锁。
"""
import json
import os
import sys
import threading
import time

try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录，可写）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)

STATE = os.path.join(HERE, "throttle_state.json")
LOCK = threading.Lock()
_INIT_LOCK = threading.Lock()

MIN_INTERVAL = 2.0        # 同账号最小间隔（秒）
GLOBAL_INTERVAL = 0.0     # 12号正常SDK并发实测通过；保留显式配置能力
BACKOFF_BASE = 8.0        # 失败退避基数
BACKOFF_MAX = 120.0       # 退避上限（2 分钟）


class Throttle:
    """进程内线程安全的登录节流器，持久化仅供后续启动恢复。"""

    def __init__(self, state_path=STATE, min_interval=MIN_INTERVAL,
                 global_interval=GLOBAL_INTERVAL):
        self.path = state_path
        self.min_interval = min_interval
        self.global_interval = global_interval
        self.state = self._load()

    # ---------- 持久化 ----------
    def _load(self):
        try:
            with open(self.path, encoding="utf-8") as source:
                d = json.load(source)
            if isinstance(d, dict):
                d.setdefault("last", {})       # account -> ts
                d.setdefault("fail", {})       # account -> 连续失败次数
                d.setdefault("global_ts", 0.0)
                return d
        except Exception:
            pass
        return {"last": {}, "fail": {}, "global_ts": 0.0}

    def _save(self):
        try:
            with open(self.path, "w", encoding="utf-8") as output:
                json.dump(self.state, output, ensure_ascii=False, indent=1)
        except Exception:
            pass

    # ---------- 等待 ----------
    def wait(self, account="", log=None):
        """必要时睡眠，返回实际等待秒数。"""
        key, waited = str(account or ""), 0.0
        while True:
            with LOCK:
                now = time.time()
                last = float((self.state.get("last") or {}).get(key) or 0)
                fails = int((self.state.get("fail") or {}).get(key) or 0)
                need = (min(BACKOFF_BASE * (2 ** min(fails - 1, 16)), BACKOFF_MAX)
                        if fails > 0 else self.min_interval)
                delay = max(0.0, self.global_interval - (
                    now - float(self.state.get("global_ts") or 0)), need - (now - last))
                if delay <= 0:
                    self.state["global_ts"] = now
                    self.state.setdefault("last", {})[key] = now
                    self._save()
                    return waited
            # A failed account must not hold the shared lock while it waits.
            if log:
                log(f"[节流] 等待 {delay:.1f}s（连续失败 {fails}）")
            time.sleep(delay)
            waited += delay

    # ---------- 反馈 ----------
    def report(self, account, ok, log=None):
        """报告结果，更新退避状态。"""
        with LOCK:
            key = str(account or "")
            if ok:
                self.state.setdefault("fail", {})[key] = 0
            else:
                n = int((self.state.get("fail") or {}).get(key) or 0) + 1
                self.state.setdefault("fail", {})[key] = n
                if log and n >= 2:
                    log(f"[节流] {key} 连续失败 {n} 次，"
                        f"下次间隔 {min(BACKOFF_BASE * (2 ** (n-1)), BACKOFF_MAX):.0f}s")
            self.state.setdefault("last", {})[key] = time.time()
            self._save()

    def reset(self, account=None):
        with LOCK:
            if account is None:
                self.state = {"last": {}, "fail": {}, "global_ts": 0.0}
            else:
                self.state.setdefault("fail", {})[str(account)] = 0
            self._save()


# ---- 便捷函数 ----
_global = None


def get():
    global _global
    with _INIT_LOCK:
        if _global is None:
            _global = Throttle()
        return _global


def wait(account="", log=None):
    return get().wait(account, log)


def report(account, ok, log=None):
    return get().report(account, ok, log)


def looks_like_limit(res):
    """判断一个 SDK 返回是不是「被限流」。"""
    if not isinstance(res, dict):
        return False
    raw = str(res.get("raw") or "")
    if res.get("ok"):
        return False
    keys = ("操作頻繁", "操作频繁", "too many requests")
    return res.get("http") == 429 or any(k in raw.lower() for k in keys)


if __name__ == "__main__":
    import argparse
    try:
        sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
    except Exception:
        pass
    ap = argparse.ArgumentParser()
    ap.add_argument("--reset", action="store_true")
    ap.add_argument("--show", action="store_true")
    a = ap.parse_args()
    t = get()
    if a.reset:
        t.reset()
        print("已重置节流状态")
    if a.show or not (a.reset):
        print(json.dumps(t.state, ensure_ascii=False, indent=1))
