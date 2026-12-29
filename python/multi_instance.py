#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★ 多开引擎 —— 多个账号并发跑同一套任务。

## 为什么能多开

实测约束（ROUND 早期验证）：

```
✗ 同一账号同时登录两次  → 后登的会把先登的顶下线
✓ 不同账号同时登录      → 互不影响
```

⇒ **多开 = N 个「不同账号」并发**，每个账号一条独立 TCP 连接。

## 与「批量执行」的区别

| | 批量执行（原有） | 多开（本模块） |
|---|---|---|
| 方式 | 串行：登录→进服→跑→下一个 | 并发：N 个同时跑 |
| 耗时 | N × 单账号耗时 | ≈ 单账号耗时（受并发数限制） |
| 适用 | 少量账号 | 大量账号 |

## 安全设计

1. **并发数上限12**（默认3）—— 限制本机连接和任务资源
2. **同账号登录间隔与失败退避** —— 不让一个账号等待阻塞其它账号
3. **单账号失败不影响其它** —— 每个实例独立 try/except
4. **同账号去重** —— 同一账号在队列里只保留一次（防自踢）

## 用法

```python
from multi_instance import MultiRunner

mr = MultiRunner(accounts, keys, params, formation,
                 concurrency=12, channel_default="gjx",
                 log=print, on_status=cb, on_progress=cb)
mr.run()          # 阻塞；或放进 QThread
```
"""
import os
import sys
import threading
import time
import traceback
from copy import deepcopy

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
except Exception:
    pass


# ------------------------------------------------------------------ 状态
def batch_outcome_counts(rows):
    """Count terminal account failures separately from manual or pending work."""
    counts = dict(total=0, ok=0, part=0, fail=0, running=0, cancelled=0)
    for row in rows:
        counts["total"] += 1
        state = row.get("state", "")
        if state == "已取消":
            kind = "cancelled"
        elif state.startswith(("✅", "⚠️", "❌")):
            if state.startswith("❌") or row.get("fail", 0) > 0:
                kind = "fail"
            else:
                kind = "ok" if state.startswith("✅") else "part"
        elif state == "等待":
            continue
        else:
            kind = "running"
        counts[kind] += 1
    return counts


class Inst:
    """一个账号实例的运行时状态。"""

    __slots__ = ("account", "password", "channel", "note", "primary_role",
                 "state", "role", "cur", "total", "ok", "skip", "fail",
                 "detail", "bot", "stop", "daily", "manual", "results")

    def __init__(self, account, password, channel="gjx", note="", primary_role=None):
        self.account = account
        self.password = password
        self.channel = channel or "gjx"
        self.note = note
        self.primary_role = primary_role
        self.state = "等待"
        self.role = ""
        self.cur = 0
        self.total = 0
        self.ok = 0
        self.skip = 0
        self.fail = 0
        self.detail = ""
        self.bot = None
        self.stop = False
        self.daily = None
        self.manual = 0
        self.results = {}

    def to_row(self):
        return [self.account, self.channel, self.role, self.state,
                f"{self.ok}/{self.skip}/{self.fail}", self.detail[:80]]


# ------------------------------------------------------------------ 引擎
class MultiRunner:
    """多账号并发执行器（不依赖 Qt，可独立跑也可塞进线程）。"""

    # 未拿到角色可能是SDK/目录/网关失败，不统一解释为限流。
    LOGIN_RETRY = 3
    RETRY_WAIT = [8, 20, 40]

    def __init__(self, accounts, keys, params=None, formation=0,
                 concurrency=12, log=None, on_status=None, on_progress=None,
                 on_log=None, channel_default="gjx", retry=None,
                 daily_mode=False, dispatch_refresh_diamonds=None, on_result=None):
        """
        accounts: [{"account","password","channel"?,"note"?}, ...]
        keys:     要跑的任务 key 列表
        concurrency: 并发数（1~12）
        retry:    登录重试次数（默认 3；0 = 不重试）
        """
        if params is not None and not isinstance(params, dict):
            raise ValueError("多账号任务设置必须为对象，未启用默认任务")
        if type(daily_mode) is not bool:
            raise ValueError("批量日常开关必须为明确的布尔值")
        # ★ 同账号去重（同账号并发会互踢）
        seen = set()
        self.insts = []
        for a in accounts:
            acc = str(a.get("account") or "").strip()
            if not acc or acc in seen:
                continue
            seen.add(acc)
            self.insts.append(Inst(
                acc, a.get("password") or "",
                a.get("channel") or channel_default,
                a.get("note") or "", a.get("primary_role")))
        self.daily_mode = daily_mode
        self.daily_keys = None
        from task_registry import canonical_task_keys
        self.keys = canonical_task_keys(keys)
        self.params = deepcopy({} if params is None else params)
        if daily_mode:
            from daily_runtime import simple_daily_profile
            self.daily_keys, self.params = simple_daily_profile(
                self.params, dispatch_refresh_diamonds=dispatch_refresh_diamonds)
            self.keys = ["actchain"]
        self.formation = formation
        self.concurrency = max(1, min(12, int(concurrency or 12)))
        self.retry = self.LOGIN_RETRY if retry is None else max(0, int(retry))
        self._log = log or (lambda s: None)
        self._on_status = on_status or (lambda acc, st, dt: None)
        self._on_progress = on_progress or (lambda acc, i, n: None)
        self._on_log = on_log or (lambda acc, s: None)
        self._on_result = on_result or (lambda acc, row: None)
        self._stop = threading.Event()
        self._lock = threading.Lock()
        self._done = 0

    # ---------- 对外 ----------
    def log(self, s):
        try:
            self._log(str(s))
        except Exception:
            pass

    def stop(self):
        self._stop.set()
        for it in self.insts:
            it.stop = True

    def _set(self, it, state, detail=""):
        it.state = state
        it.detail = detail
        try:
            self._on_status(it.account, state, detail)
        except Exception:
            pass

    def _ilog(self, it, s):
        try:
            self._on_log(it.account, str(s))
        except Exception:
            pass

    def _record_task(self, it, key, name, result):
        from task_registry import task_result_kind
        kind = task_result_kind(key, result)
        it.results[key] = {
            "name": name, "kind": kind,
            "status": "已查询" if kind == "queried" else result.status_text,
            "ok": result.ok, "done": result.done, "skipped": result.skipped,
            "idle": result.idle, "manual": result.manual, "detail": result.detail,
        }
        if (key == "dispatch" and self.params.get("dispatch", {}).get("maintenance") is True
                and result.replies and isinstance(result.replies[0], dict)):
            it.results[key]["maintenance"] = deepcopy(result.replies[0])
        if (key == "gemrealm" and self.params.get("gemrealm", {}).get("caretaker") is True
                and result.replies and result.replies[0].get("kind") == "gem-caretaker"):
            it.results[key]["gemcare"] = deepcopy(result.replies[0])
        if kind == "manual":
            it.manual += 1
        elif kind in ("skipped", "unexecuted"):
            it.skip += 1
        elif kind == "failed":
            it.fail += 1
        else:
            it.ok += 1

    # ---------- 单实例 ----------
    def _run_one(self, it):
        """一个账号的完整链路：登录 → 进服 → 跑任务。"""
        from offline_login3 import OfflineLogin
        import task_runner as TR
        from task_registry import TaskResult

        label = (it.primary_role or {}).get("name") or it.note or it.account
        tag = f"[{label}]"
        ol = None
        try:
            if self._stop.is_set() or it.stop:
                self._set(it, "已取消")
                return

            # ① 登录（保留阶段错误和有界重试）
            ol = OfflineLogin(it.account, it.password,
                              log=lambda s: self._ilog(it, f"{tag} {s}"),
                              channel=it.channel)
            roles = []
            last_err = ""
            for attempt in range(self.retry + 1):
                if self._stop.is_set() or it.stop:
                    self._set(it, "已取消")
                    return
                self._set(it, "登录中" if attempt == 0
                          else f"登录重试 {attempt}/{self.retry}")
                self._ilog(it, f"{tag} 渠道 {it.channel}，登录中"
                               + (f"（第 {attempt+1} 次）" if attempt else "…"))
                try:
                    roles = ol.fetch_roles(it.primary_role["srv_id"]) if it.primary_role else ol.fetch_roles()
                    if roles and it.primary_role:
                        from saved_role_account import select_primary_role
                        select_primary_role(roles, it.primary_role)
                except Exception as e:
                    roles = []
                    last_err = f"{type(e).__name__}: {e}"
                if not roles:
                    # 用登录器记录的具体阶段失败原因。
                    last_err = getattr(ol, "last_error", "") or last_err
                if roles:
                    break
                # 密码错 → 永久失败，不重试
                if "密碼" in last_err or "密码" in last_err:
                    self._set(it, "❌ 密码错误", last_err[:60])
                    it.fail += 1
                    return
                if attempt < self.retry:
                    w = self.RETRY_WAIT[min(attempt, len(self.RETRY_WAIT) - 1)]
                    self._ilog(it, f"{tag} 登录没拿到角色，{w}s 后重试…")
                    self._set(it, f"登录重试 {attempt+1}/{self.retry}",
                              f"等待 {w}s")
                    # 可中断的等待
                    for _ in range(int(w * 10)):
                        if self._stop.is_set() or it.stop:
                            self._set(it, "已取消")
                            return
                        time.sleep(0.1)
            if not roles:
                self._set(it, "❌ 登录失败", last_err or "重试后仍没拿到角色")
                it.fail += 1
                return
            # 选最高级角色
            from saved_role_account import select_primary_role
            role = select_primary_role(roles, it.primary_role)
            it.role = f"{role.get('name')}@{role.get('srv_id')}"
            self._set(it, "进服中", f"{len(roles)} 个角色")
            self._ilog(it, f"{tag} {len(roles)} 个角色，进服 "
                           f"{role.get('name')}…")

            # ② 进服
            if self._stop.is_set() or it.stop:
                self._set(it, "已取消")
                return
            bot = ol.connect(role)
            if not bot:
                self._set(it, "❌ 进服失败",
                          getattr(ol, "last_error", "") or "进服状态未确认")
                it.fail += 1
                return
            it.bot = bot
            self._ilog(it, f"{tag} ✅ 进服 {role.get('name')} "
                           f"lev={role.get('lev')}")

            # ③ 跑任务
            tasks = TR.build_tasks()
            sel = list(self.keys)
            it.total = len(self.daily_keys) + 1 if self.daily_mode else len(sel)
            self._set(it, "执行中", f"0/{it.total}")

            runner = TR.Runner(bot, log=lambda s: self._ilog(it, f"{tag} {s}"),
                               params=deepcopy(self.params),
                               formation=self.formation)
            if self.daily_mode:
                per_account = self.params.get("_care_daily", {}).get(it.account, {})
                runner.ctx["params"].setdefault("actchain", {}).update(per_account)
            runner.ctx["stop"] = lambda: self._stop.is_set() or it.stop
            if self.daily_mode:
                states = {}
                def daily_progress(event):
                    states[event["key"]] = event["state"]
                    it.cur = sum(state in ("ok", "skip", "err") for state in states.values())
                    it.total = len(self.daily_keys) + 1
                    name = tasks[event["key"]].name if event["key"] in tasks else "日常"
                    self._set(it, f"执行中 {it.cur}/{it.total}", name)
                    self._on_progress(it.account, it.cur, it.total)
                runner.ctx.update(daily_keys=list(self.daily_keys), daily_progress=daily_progress)
            for i, k in enumerate(sel, 1):
                if self._stop.is_set() or it.stop:
                    for remaining in sel[i - 1:]:
                        name = tasks[remaining].name if remaining in tasks else "未知任务"
                        self._record_task(it, remaining, name, TaskResult(
                            False, 0, "已停止，未执行该任务", skipped=True))
                    self._set(it, "已取消", f"{i-1}/{it.total}")
                    return
                it.cur = 0 if self.daily_mode else i
                try:
                    self._on_progress(it.account, it.cur, it.total)
                except Exception:
                    pass
                if k not in tasks:
                    self._record_task(it, k, "未知任务", TaskResult(False, 0, "未知任务，未执行"))
                    self._ilog(it, f"{tag} [{k}] 未知任务，未执行")
                    continue
                self._set(it, f"执行中 {it.cur}/{it.total}",
                          tasks[k].name)
                try:
                    from daily_recovery import checkpoint, unchanged
                    attempt_check = checkpoint(bot.cli)
                    result = runner.run_task(tasks[k])
                    if self.daily_mode:
                        from daily_runtime import daily_outcome, pending_daily_rewards
                        final = next((row["finalization"] for row in reversed(result.replies)
                                      if isinstance(row, dict) and "finalization" in row), None)
                        it.daily = {
                            "workflowOk": bool(result.ok and final is not None), "detail": result.detail,
                            "outcome": daily_outcome(result, self._stop.is_set() or it.stop),
                            "finalized": final is not None,
                            "chests": deepcopy(final.get("chests", [])) if final else [],
                            "pending": ((deepcopy(final.get("pending", [])) if final else [])
                                        + pending_daily_rewards(result.replies)
                                        + [{"name": row.get("name", "掛機獎勵"), "key": row.get("key"),
                                            "progress": []} for row in result.replies
                                           if isinstance(row, dict) and row.get("deferred")]),
                            "errors": deepcopy(final.get("errors", [])) if final else [],
                            "tasks": deepcopy(result.replies),
                            "control": next((deepcopy(row["dailyControl"]) for row in result.replies
                                             if isinstance(row, dict) and "dailyControl" in row), {}),
                        }
                        if it.daily["pending"]:
                            lines = []
                            for row in it.daily["pending"]:
                                counters = "、".join(
                                    f"{value['value']}/{value['target']}"
                                    for value in row.get("progress", []))
                                remaining = f" 待领{row['remaining']}项" if row.get("remaining") else ""
                                lines.append(row["name"] + (" " + counters if counters else remaining))
                            it.daily["detail"] += "\n待办：" + "；".join(lines)
                        if final is not None and not self._stop.is_set() and not it.stop:
                            it.cur = it.total = len(self.daily_keys) + 1
                            self._on_progress(it.account, it.cur, it.total)
                        if result.ok and final is None:
                            result = TaskResult(False, 0, "日常未返回可验证的收尾结果")
                    self._record_task(it, k, tasks[k].name, result)
                    it.results[k]["retryable"] = not result.ok and unchanged(attempt_check, bot)
                except Exception as e:
                    self._record_task(it, k, tasks[k].name, TaskResult(
                        False, 0, "异常 " + type(e).__name__))
                    self._ilog(it, f"{tag} [{k}] 异常 {type(e).__name__}: {e}")

            if self._stop.is_set() or it.stop:
                if it.daily is not None:
                    it.daily["outcome"] = "stopped"
                self._set(it, "已取消", f"{it.cur}/{it.total}")
                return
            if self.daily_mode and it.daily and it.daily["finalized"]:
                state = {"complete": "✅ 完成", "pending": "⚠️ 有待办",
                         "error": "❌ 流程失败"}[it.daily["outcome"]]
                self._set(it, state, f"活跃宝箱 {len(it.daily['chests'])}/4；"
                          f"待办 {len(it.daily['pending'])} 项"
                          + ("" if it.daily["outcome"] == "complete" else "；请查看明细"))
            elif it.ok == 0 and it.manual == 0 and it.fail > 0:
                self._set(it, "❌ 任务全失败",
                          f"成功 0 / 失败 {it.fail}（看日志）")
            elif it.fail > 0:
                self._set(it, "⚠️ 部分失败",
                          f"成功 {it.ok} / 跳过 {it.skip} / 失败 {it.fail}")
            elif it.manual > 0:
                self._set(it, "\u26a0\ufe0f 有待手动",
                          f"成功 {it.ok} / 跳过 {it.skip} / 失败 0 / 待手动 {it.manual}")
            elif any(row["kind"] == "unexecuted" for row in it.results.values()):
                self._set(it, "\u26a0\ufe0f 有未执行",
                          f"成功 {it.ok} / 跳过 {it.skip} / 失败 0；请查看明细")
            elif it.ok == 0 and it.skip > 0:
                self._set(it, "\u26a0\ufe0f 仅预览或跳过", f"跳过 {it.skip}；未完成执行")
            else:
                self._set(it, "✅ 完成",
                          f"成功 {it.ok} / 跳过 {it.skip} / 失败 {it.fail}")
            if not self.daily_mode:
                pending = [f"{row['name']}：{row['status']}；{row['detail']}"
                           for row in it.results.values() if row["kind"] in
                           ("manual", "failed", "unexecuted")]
                if pending:
                    self._set(it, it.state, it.detail + "\n" + "\n".join(pending))
            self._ilog(it, f"{tag} {it.state} "
                           f"（成功 {it.ok} 跳过 {it.skip} 失败 {it.fail}）")
        except Exception as e:
            self._set(it, "❌ 异常", f"{type(e).__name__}: {e}")
            self._ilog(it, f"{tag} 异常 {traceback.format_exc()[-300:]}")
            it.fail += 1
        finally:
            if ol is not None:
                pending = getattr(ol, "_pending_cli", None)
                if pending is not None and (
                        it.bot is None or pending is not getattr(it.bot, "cli", None)):
                    try:
                        pending.close()
                    except Exception:
                        pass
            if it.bot:
                try:
                    it.bot.close()
                except Exception:
                    pass
                it.bot = None
            with self._lock:
                self._done += 1
            try:
                self._on_result(it.account, self.result_row(it))
            except Exception:
                pass

    @staticmethod
    def result_row(it):
        return {
            "state": it.state, "role": it.role,
            "ok": it.ok, "skip": it.skip, "fail": it.fail,
            "manual": it.manual, "taskResults": deepcopy(it.results),
            "detail": it.detail, "channel": it.channel,
            "daily": deepcopy(it.daily),
            "maintenance": deepcopy(it.results.get("dispatch", {}).get("maintenance")),
            "gemcare": deepcopy(it.results.get("gemrealm", {}).get("gemcare")),
        }

    # ---------- 主循环 ----------
    def run(self):
        """阻塞执行全部账号（受 concurrency 限制）。"""
        n = len(self.insts)
        if not n:
            self.log("没有可执行的账号")
            return {}
        self.log(f"=== 多开启动：{n} 个账号，并发 {self.concurrency} ===")

        # 用信号量控制并发
        sem = threading.Semaphore(self.concurrency)
        threads = []

        def worker(it):
            sem.acquire()
            try:
                self._run_one(it)
            finally:
                sem.release()

        t0 = time.time()
        for it in self.insts:
            t = threading.Thread(target=worker, args=(it,), daemon=True)
            t.start()
            threads.append(t)

        for t in threads:
            t.join()

        dt = time.time() - t0
        counts = self.summary()
        self.log(f"=== 多开结束：{counts['ok']} 成功 / {counts['part']} 部分 / "
                 f"{counts['fail']} 失败 / {n} 总数，耗时 {dt:.0f}s ===")

        return {it.account: self.result_row(it) for it in self.insts}

    def snapshot(self):
        """当前状态快照（给 GUI 刷新用）。"""
        return [it.to_row() for it in self.insts]

    def summary(self):
        counts = batch_outcome_counts(
            {"state": it.state, "fail": it.fail} for it in self.insts)
        return dict(counts, done=self._done)


# ------------------------------------------------------------------ Qt 封装
try:
    from PyQt5 import QtCore

    class MultiWorker(QtCore.QThread):
        """Qt 线程版多开执行器。"""

        log_line = QtCore.pyqtSignal(str)
        inst_status = QtCore.pyqtSignal(str, str, str)   # account, state, detail
        inst_progress = QtCore.pyqtSignal(str, int, int)
        inst_log = QtCore.pyqtSignal(str, str)
        inst_result = QtCore.pyqtSignal(str, dict)
        all_done = QtCore.pyqtSignal(dict)

        def __init__(self, accounts, keys, params=None, formation=0,
                     concurrency=12, channel_default="gjx", parent=None,
                     daily_mode=False, dispatch_refresh_diamonds=None):
            super().__init__(parent)
            self.mr = MultiRunner(
                accounts, keys, params, formation, concurrency,
                log=lambda s: self.log_line.emit(str(s)),
                on_status=lambda a, s, d: self.inst_status.emit(a, s, d),
                on_progress=lambda a, i, n: self.inst_progress.emit(a, i, n),
                on_log=lambda a, s: self.inst_log.emit(a, s),
                on_result=lambda a, row: self.inst_result.emit(a, row),
                channel_default=channel_default, daily_mode=daily_mode,
                dispatch_refresh_diamonds=dispatch_refresh_diamonds)

        def run(self):
            try:
                res = self.mr.run()
            except Exception:
                self.log_line.emit(traceback.format_exc()[-400:])
                res = {}
            self.all_done.emit(res)

        def stop(self):
            self.mr.stop()

        def snapshot(self):
            return self.mr.snapshot()

        def summary(self):
            return self.mr.summary()

except Exception:
    MultiWorker = None


if __name__ == "__main__":
    # 命令行自测：python multi_instance.py acc1:pw1 acc2:pw2 --keys resources,mail
    sys.stdout.reconfigure(encoding="utf-8") if sys.stdout else None
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    keys = ["resources", "mail", "sign", "online"]
    if "--keys" in sys.argv:
        i = sys.argv.index("--keys")
        if i + 1 < len(sys.argv):
            keys = sys.argv[i + 1].split(",")
    conc = 3
    if "--conc" in sys.argv:
        i = sys.argv.index("--conc")
        if i + 1 < len(sys.argv):
            conc = int(sys.argv[i + 1])
    ch = "gjx"
    if "--channel" in sys.argv:
        i = sys.argv.index("--channel")
        if i + 1 < len(sys.argv):
            ch = sys.argv[i + 1]

    accs = []
    for a in args:
        if ":" in a:
            u, p = a.split(":", 1)
            accs.append({"account": u, "password": p, "channel": ch})
    if not accs:
        print(__doc__)
        print("示例：python multi_instance.py demo_user:demo_user demo_user:demo_user "
              "--keys resources,mail --conc 2")
        sys.exit(0)

    mr = MultiRunner(accs, keys, concurrency=conc, log=print,
                     on_log=lambda a, s: print(s))
    res = mr.run()
    print("\n结果：")
    for k, v in res.items():
        print(f"  {k:<16} {v['state']:<10} {v['detail']}")
