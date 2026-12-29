#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""GUI 专用登录/进服桥接 —— 修掉线程与状态传递的坑。

## 修的两个 bug（diag_gui / test_gui_e2e 实测发现）

### bug 1：`connect` 分支用未赋值的 `self._ol`
```python
if self.action == "connect" and self.role:
    b = self._ol.connect(self.role)     # ❌ self._ol 从没赋值 → AttributeError
```
`_ol` 只在 `run()` 的登录分支里赋值。跨线程对象不能这样传。

### bug 2：`login_obj` 赋值晚于 signal
```python
self.roles_ready.emit(out, cred)     # 主线程立刻回调 _on_roles
self.login_obj = ol                  # ❌ 赋值在 emit 之后，主线程可能读不到
```
Qt 跨线程 signal 是 queued 的，但**顺序不保证**主线程先跑完
`_on_roles` 再回来跑这一行 —— 实测会读到 None。

## 解决

把「登录器实例」随 signal **一起传过去**，不靠线程属性：
`roles_ready(list, dict, object)` —— 第三个参数是 OfflineLogin 实例。

用法：
    from gui_bridge import GuiLoginWorker
"""
import json
import os
import sys
import traceback

if not getattr(sys, "frozen", False):
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from PyQt5 import QtCore  # noqa: E402


class GuiLoginWorker(QtCore.QThread):
    """纯脱机登录 / 进服。

    signals:
        log_line(str)                  日志
        roles_ready(list, dict, object) 角色列表, 凭据, OfflineLogin 实例
        bot_ready(object)              已进服的 bot
        failed(str)                    失败原因
    """
    log_line = QtCore.pyqtSignal(str)
    roles_ready = QtCore.pyqtSignal(list, dict, object)
    bot_ready = QtCore.pyqtSignal(object)
    failed = QtCore.pyqtSignal(str)

    def __init__(self, account, password, parent=None, action="login",
                 role=None, login_obj=None, channel=None, role_binding=None):
        super().__init__(parent)
        self.account = account
        self.password = password
        self.action = action          # login / connect
        self.role = role
        self.login_obj = login_obj    # connect 时由主线程传入
        self.channel = channel        # ★ 渠道（gjx / h365 / …）
        self.role_binding = role_binding

    def log(self, s):
        self.log_line.emit(str(s))

    def run(self):
        ol = None
        try:
            from offline_login3 import OfflineLogin

            if self.isInterruptionRequested():
                self.failed.emit("已取消登录")
                return
            if self.action == "connect" and self.role:
                # ★ 用主线程传进来的实例（不是 self._ol）
                ol = self.login_obj or OfflineLogin(
                    self.account, self.password, log=self.log,
                    channel=self.channel)
                ol.cancelled = self.isInterruptionRequested
                if not self.login_obj:
                    # 没有缓存会话 → 重新登录一次
                    from saved_role_account import select_primary_role
                    roles = ol.fetch_roles(self.role["srv_id"])
                    select_primary_role(roles, {key: self.role[key] for key in ("rid", "srv_id", "name")})
                b = ol.connect(self.role)
                if self.isInterruptionRequested():
                    pending = b or getattr(ol, "_pending_cli", None)
                    if pending is not None:
                        pending.close()
                    self.failed.emit("已取消登录")
                    return
                if b:
                    self.log(f"[进服] ✅ {self.role.get('name')} "
                             f"@{self.role.get('srv_id')}")
                    self.bot_ready.emit(b)
                else:
                    pending = getattr(ol, "_pending_cli", None)
                    if pending is not None:
                        pending.close()
                    self.failed.emit(getattr(ol, "last_error", "")
                                     or "进服失败（角色可能已在别处登录）")
                return

            ol = OfflineLogin(self.account, self.password, log=self.log,
                              channel=self.channel)
            ol.cancelled = self.isInterruptionRequested
            self.log(f"[渠道] {ol.ch.name_cn}（{ol.ch.id} · {ol.ch.package}）")
            roles = ol.fetch_roles(self.role_binding["srv_id"]) if self.role_binding else ol.fetch_roles()
            if self.isInterruptionRequested() or not roles:
                pending = getattr(ol, "_pending_cli", None)
                if pending is not None:
                    pending.close()
                self.failed.emit("已取消登录" if self.isInterruptionRequested()
                                 else (getattr(ol, "last_error", "") or
                                       "没拿到角色（检查账号密码 / 网络）"))
                return
            if self.role_binding:
                from saved_role_account import select_primary_role
                roles = [select_primary_role(roles, self.role_binding)]
            with open(os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                   "config.json"), encoding="utf-8") as stream:
                cfg = json.load(stream)
            out = []
            for r in sorted(roles, key=lambda x: -(x.get("lev") or 0)):
                sid = r.get("srv_id")
                gw = (ol.servers or {}).get(sid) or {}
                out.append({**r,
                            "host": gw.get("ip"),
                            "port": gw.get("port"),
                            "srv_name": gw.get("name") or _srv_name(sid, cfg)})
            cred = {"user_id": ol.uid, "username": self.account,
                    "code": ol.code, "salt": ol.salt, "web": ol.web,
                    "channel": ol.ch.id, "channel_name": ol.ch.name_cn}
            self.log(f"[完成] ✅ {len(out)} 个角色")
            # ★ 实例随 signal 一起传（修 bug 2）
            self.roles_ready.emit(out, cred, ol)
        except Exception as e:
            pending = getattr(ol, "_pending_cli", None)
            if pending is not None:
                pending.close()
            self.log(traceback.format_exc()[-500:])
            self.failed.emit(f"{type(e).__name__}: {e}")


def _srv_name(srv_id, cfg=None):
    if cfg is None:
        with open(os.path.join(os.path.dirname(os.path.abspath(__file__)),
                               "config.json"), encoding="utf-8") as stream:
            cfg = json.load(stream)
    sp = cfg.get("server_list")
    if sp and os.path.exists(sp):
        try:
            with open(sp, encoding="utf-8") as stream:
                entries = json.load(stream)
            for e in entries:
                if e.get("srv_id") == srv_id:
                    return e.get("name") or srv_id
        except Exception:
            pass
    return srv_id


class GuiTaskWorker(QtCore.QThread):
    """执行勾选的任务（复用 task_runner.Runner）。"""
    log_line = QtCore.pyqtSignal(str)
    status = QtCore.pyqtSignal(str, str, str)      # key, state, detail
    done = QtCore.pyqtSignal(dict)                 # results
    resources_ready = QtCore.pyqtSignal(dict)      # 10302 资产
    bag_ready = QtCore.pyqtSignal(dict)            # 背包
    progress = QtCore.pyqtSignal(int, int)         # i / n

    def __init__(self, bot, keys, parent=None, params=None, formation=0):
        super().__init__(parent)
        self.bot = bot
        from task_registry import canonical_task_keys
        self.keys = canonical_task_keys(keys)
        self.params = params
        self.formation = formation
        self._stop = False

    def log(self, s):
        self.log_line.emit(str(s))

    def stop(self):
        self._stop = True

    def _emit_current_resources(self, client, socket, identity):
        def current():
            return (not self._stop and client is not None and socket is not None
                    and getattr(self.bot, "cli", None) is client
                    and client.sock is socket
                    and not getattr(client, "_transport_err", None)
                    and identity == tuple((getattr(self.bot, "role", {}) or {}).get(key)
                                          for key in ("rid", "srv_id", "name")))

        try:
            import task_feature as TF
            from nvshen_bot import valid_asset_snapshot
            if not current() or not any(code == 10302 for code, _ in client.frames):
                return
            latest = TF.make_r(self.bot, self.log).assets(refresh=True, secs=0)
            if current() and valid_asset_snapshot(latest):
                self.resources_ready.emit(latest)
        except Exception as error:
            self.log("任务结束后的资源读取异常：" + type(error).__name__)

    def run(self):
        try:
            import task_runner as TR
            from task_registry import TaskResult, task_result_kind
            tasks = TR.build_tasks()

            def on_status(key, res):
                try:
                    done = getattr(res, "done", 0) or 0
                    detail = getattr(res, "detail", "") or ""
                    # ★★ 状态语义（用户反馈「为什么一堆跳过」后细化）：
                    #     ✅ 成功   —— 真做了事（领到 N 项）
                    #     ○ 已就绪 —— 检查过、确实没可做的（次数用完/已领过）
                    #                 ★ 这是**正常**结果，不是失败
                    #     - 跳过   —— 参数没配（如黑市没填商品）⇒ 去设置
                    #     ❌ 失败   —— 真错误
                    kind = task_result_kind(key, res)
                    if kind == "unexecuted":
                        state = "- 未执行"
                    elif kind == "manual":
                        state = res.status_text
                    elif kind == "failed":
                        state = "❌ 失败"
                    elif kind == "skipped":
                        state = "- 跳过"
                    elif kind == "queried":
                        state = "○ 已查询"
                    elif kind == "completed":
                        state = f"✅ 成功 {done}"
                    else:
                        state = "○ 已就绪"
                    self.status.emit(key, state, str(detail)[:120])
                except Exception:
                    pass

            # ★ 传入任务参数与阵容方案
            runner = TR.Runner(self.bot, log=self.log, on_status=on_status,
                               params=self.params, formation=self.formation)
            runner.ctx["stop"] = lambda: self._stop
            results = {}
            sel = list(self.keys)
            for i, k in enumerate(sel, 1):
                if self._stop:
                    results[k] = TaskResult(False, 0, "已停止，未执行该任务", skipped=True)
                    self.status.emit(k, "- 未执行", results[k].detail)
                    continue
                if k not in tasks:
                    results[k] = TaskResult(False, 0, "未知任务，未执行")
                    self.status.emit(k, "❌ 失败", results[k].detail)
                    continue
                t = tasks[k]
                self.status.emit(k, ".. 执行中", "")
                self.progress.emit(i, len(sel))
                client = getattr(self.bot, "cli", None)
                socket = getattr(client, "sock", None)
                identity = tuple((getattr(self.bot, "role", {}) or {}).get(key)
                                 for key in ("rid", "srv_id", "name"))
                try:
                    results[k] = runner.run_task(t)
                except Exception as e:
                    results[k] = TaskResult(False, 0, f"异常 {type(e).__name__}")
                    self.log(f"[{k}] 异常 {type(e).__name__}: {e}")
                    self.status.emit(k, "❌ 失败", f"{type(e).__name__}")
                self._emit_current_resources(client, socket, identity)
                if k == "bag" and runner.ctx.get("bag"):
                    self.bag_ready.emit(runner.ctx["bag"])
            self.done.emit(results)
        except Exception as e:
            self.log(traceback.format_exc()[-500:])
            from task_registry import TaskResult
            self.done.emit({k: TaskResult(False, 0, "任务线程初始化失败：" + type(e).__name__)
                            for k in self.keys})


class GuiDailyWorker(GuiTaskWorker):
    """The shared short daily workflow with queued per-task progress."""

    def __init__(self, bot, keys, parent=None, params=None, formation=0):
        super().__init__(bot, keys, parent, params=params, formation=formation)
        self.daily_result = None
        self.task_states = {}

    def _on_daily_progress(self, event):
        key, state = event["key"], event["state"]
        self.task_states[key] = event
        labels = {"running": "执行中", "ok": "已确认", "skip": "已达标",
                  "pending": "未执行", "err": "失败"}
        self.status.emit(key, labels.get(state, state), str(event.get("detail", ""))[:120])
        finished = sum(row["state"] in ("ok", "skip", "err") for row in self.task_states.values())
        self.progress.emit(finished, len(self.keys) + 1)

    def run(self):
        import task_runner as TR
        from task_registry import TaskResult
        client = getattr(self.bot, "cli", None)
        socket = getattr(client, "sock", None)
        identity = tuple((getattr(self.bot, "role", {}) or {}).get(key)
                         for key in ("rid", "srv_id", "name"))
        self.progress.emit(0, len(self.keys) + 1)
        try:
            runner = TR.Runner(self.bot, params=self.params, log=self.log,
                               formation=self.formation)
            runner.ctx.update(stop=lambda: self._stop, daily_keys=self.keys,
                              daily_progress=self._on_daily_progress)
            self.daily_result = runner.run_task(TR.build_tasks()["actchain"])
        except Exception as error:
            self.log(f"日常异常 {type(error).__name__}: {error}")
            self.daily_result = TaskResult(False, 0, "日常异常：" + type(error).__name__)
        self._emit_current_resources(client, socket, identity)
        for key in self.keys:
            if key not in self.task_states:
                event = {"key": key, "state": "pending", "detail": "已停止或异常；保留待办"}
                self.task_states[key] = event
                self.status.emit(key, "未执行", event["detail"])
        if not self._stop and any(isinstance(row, dict) and "finalization" in row
               for row in self.daily_result.replies):
            self.progress.emit(len(self.keys) + 1, len(self.keys) + 1)
        self.log(self.daily_result.detail)
        self.done.emit({"actchain": self.daily_result})


class GuiDashboardWorker(GuiTaskWorker):
    """Use the Main worker lifetime for a pinned readonly overview refresh."""

    def __init__(self, bot, parent=None):
        super().__init__(bot, ["dashboard"], parent)
        self.client = getattr(bot, "cli", None)
        self.socket = getattr(self.client, "sock", None)
        self.identity = tuple((getattr(bot, "role", {}) or {}).get(key)
                              for key in ("rid", "srv_id", "name"))
        self.snapshot = None

    def source_current(self):
        return (self.client is not None and self.socket is not None
                and self.bot.cli is self.client and self.client.sock is self.socket
                and self.identity == tuple((getattr(self.bot, "role", {}) or {}).get(key)
                                           for key in ("rid", "srv_id", "name"))
                and not getattr(self.client, "_transport_err", None))

    def run(self):
        from query_runtime import QueryReader, dashboard_snapshot
        from task_registry import TaskResult
        import license_guard as LG
        import task_feature as TF

        try:
            if self._stop or not self.source_current():
                raise RuntimeError("首页查询已停止或连接已变化")
            allowed, action, _ = LG.check(self.bot)
            if not allowed or action != "pass":
                raise RuntimeError("当前角色未通过正常授权，未查询活动")
            reader = QueryReader(TF.make_r(self.bot, self.log),
                                 lambda: self._stop or not self.source_current())
            self.snapshot = dashboard_snapshot(reader)
            result = TaskResult(True, 0, "活动概览已确认", idle=True)
        except Exception as error:
            self.snapshot = None
            detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
            result = TaskResult(False, 0, detail)
        self.done.emit({"dashboard": result})


class GuiDetailWorker(GuiDashboardWorker):
    """Detail dialogs share Main's task lifetime and independently verified rewards."""

    def __init__(self, bot, kind, values=None, parent=None):
        super().__init__(bot, parent)
        self.keys = ["detail"]
        self.kind, self.values = kind, dict(values or {})

    def run(self):
        import license_guard as LG
        import panel_role as RP
        import query_runtime as QR
        import task_feature as TF
        import task_runner as TR
        from task_registry import TaskResult
        result = None
        try:
            if self._stop or not self.source_current():
                raise RuntimeError("详情操作已停止或连接已变化")
            allowed, action, _ = LG.check(self.bot)
            if not allowed or action != "pass":
                raise RuntimeError("当前角色未通过正常授权，未执行详情操作")
            reader = QR.QueryReader(TF.make_r(self.bot, self.log),
                                    lambda: self._stop or not self.source_current())
            if self.kind == "resources":
                assets = RP.fetch_assets(reader)
                reader.check()
                from nvshen_bot import valid_asset_snapshot
                if not valid_asset_snapshot(assets):
                    raise ValueError("资源快照未完整确认")
                self.snapshot = {"assets": assets}
            elif self.kind == "activity_group":
                self.snapshot = QR.dashboard_snapshot(reader)
            elif self.kind == "activity_aims":
                self.snapshot = QR.activity_detail_snapshot(reader, self.values.get("bid"))
                from panel_bag import load_item_names
                self.snapshot["itemNames"] = load_item_names()
                reader.check()
            elif self.kind in ("activity_claim", "activity_one_claim"):
                single = self.kind == "activity_one_claim"
                bids = self.values.get("bids")
                if single:
                    current = QR.activity_detail_snapshot(reader, self.values.get("bid"))
                    if current.get("route") == "native-readonly":
                        raise ValueError("当前页面需要选择伙伴或兑换商品，未执行通用领奖")
                    bids = [current["bid"]]
                if not isinstance(bids, list) or not bids:
                    raise ValueError("活动领取范围未确认")
                bot = QR.PinnedTaskBot(self.bot, reader, self.log)
                festival = single and current.get("route") == "festival"
                native_charge = single and current.get("route") == "seven-charge"
                if festival and current["camp_id"] != self.values.get("camp_id"):
                    raise ValueError("所选活动批次已变化，请刷新后再确认")
                if native_charge:
                    if current["event"]["camp_id"] != self.values.get("camp_id"):
                        raise ValueError("積天好禮批次已变化，请刷新后再确认")
                    base_stop = reader.stop
                    reader.stop = lambda: (
                        base_stop() or int(reader.client.now() + 28800) // 86400 != current["serverDay"]
                        or reader.client.now() >= current["expiresAt"])
                key = "festival" if festival else "actclaim"
                runner = TR.Runner(bot, log=self.log, params={
                    key: ({"dry_run": False, "max_claim": 60,
                           "expected_camp": current["camp_id"]} if festival else
                          {"dry_run": False, "bids": bids, "generic_only": single and not native_charge,
                           **({"native_charge_only": True} if native_charge else {})})})
                if native_charge:
                    runner.ctx["expected_activity_events"] = [current["event"]]
                runner.ctx["stop"] = lambda: self._stop or not self.source_current()
                # A dialog borrows Main's transport; it must not reconnect it.
                runner.ensure_alive = lambda: bool(reader.check() is None)
                result = runner.run_task(TR.build_tasks()[key])
                reader.check()
                if result.ok:
                    if single:
                        aims = QR.activity_detail_snapshot(reader, bids[0])
                        from panel_bag import load_item_names
                        aims["itemNames"] = load_item_names()
                        self.snapshot = {"aims": aims, "dashboard": QR.dashboard_snapshot(reader)}
                    else:
                        self.snapshot = QR.dashboard_snapshot(reader)
                    reader.check()
            else:
                raise ValueError("详情操作类型无效")
            if result is None:
                result = TaskResult(True, 0, "详情查询已确认", idle=True)
        except Exception as error:
            self.snapshot = None
            detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
            result = TaskResult(False, result.done if result else 0, detail,
                                result.replies if result else [])
        self.done.emit({"detail": result})


class GuiFormationWorker(GuiDashboardWorker):
    """Homepage formation actions use Main's normal pinned worker lifetime."""

    def __init__(self, bot, action, mode, plan=None, valid=None, parent=None):
        super().__init__(bot, parent)
        self.keys = ["formation"]
        self.action, self.mode, self.plan = action, mode, plan
        self.valid = valid or (lambda: True)

    def source_current(self):
        return super().source_current() and self.valid()

    def run(self):
        import license_guard as LG
        import task_feature as TF
        import query_runtime as QR
        import formation_runtime as F
        from task_registry import TaskResult
        result = None
        try:
            if self._stop or not self.source_current():
                raise RuntimeError("布阵操作已停止或来源已变化")
            allowed, action, _ = LG.check(self.bot)
            if not allowed or action != "pass":
                raise RuntimeError("当前角色未通过正常授权，未执行布阵")
            reader = QR.QueryReader(TF.make_r(self.bot, self.log),
                                    lambda: self._stop or not self.source_current())
            if self.action == "query":
                self.snapshot = {"current": F.query(reader, self.mode)}
            elif self.action == "auto":
                plan = F.preview(reader, self.mode, self.log)
                self.snapshot = {"current": plan["base"], "plan": plan}
            elif self.action == "save":
                result, current = F.save(reader, self.mode, self.plan, self.log)
                if result.ok:
                    self.snapshot = {"current": current}
            elif self.action == "editor_query":
                self.snapshot = F.editor_snapshot(reader, self.mode, self.log)
            elif self.action == "editor_hallows":
                self.snapshot = {"hallows": F.active_hallows(reader)}
            elif self.action == "editor_save":
                result, current = F.save(reader, self.mode, self.plan, self.log, allow_settings=True)
                if result.ok:
                    self.snapshot = {"current": current}
            else:
                raise ValueError("布阵操作无效")
            reader.check()
            if result is None:
                result = TaskResult(True, 0, "阵容查询或预览已确认", idle=True)
        except Exception as error:
            self.snapshot = None
            detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
            result = TaskResult(False, result.done if result else 0, detail,
                                result.replies if result else [])
        self.done.emit({"formation": result})


class GuiContentWorker(GuiDashboardWorker):
    """One serial worker owns all requested content reads on the borrowed socket."""

    def __init__(self, bot, section, mode=None, selected=None, valid=None, parent=None, roster=None):
        super().__init__(bot, parent)
        self.keys = ["content"]
        self.section, self.mode, self.selected = section, mode, selected
        self.roster = roster
        self.valid = valid or (lambda: True)

    def source_current(self):
        if not super().source_current() or not self.valid():
            return False
        # Recheck after the thread's result is queued, before Main publishes it.
        if self.snapshot is not None and self.roster is not None:
            from content_runtime import StaleRoster
            try:
                self.roster.check_source(self.bot)
            except StaleRoster:
                return False
        return True

    def run(self):
        import license_guard as LG
        import task_feature as TF
        from query_runtime import QueryReader
        from content_runtime import snapshot
        from task_registry import TaskResult
        try:
            if self._stop or not self.source_current():
                raise RuntimeError("游戏内容查询已停止或来源已变化")
            allowed, action, _ = LG.check(self.bot)
            if not allowed or action != "pass":
                raise RuntimeError("当前角色未通过正常授权，未查询游戏内容")
            reader = QueryReader(TF.make_r(self.bot, self.log),
                                 lambda: self._stop or not self.source_current())
            self.snapshot = snapshot(reader, self.section, mode=self.mode,
                                     selected=self.selected, log=self.log, roster=self.roster)
            self.roster = self.snapshot.get("roster", self.roster)
            result = TaskResult(True, 0, "游戏内容查询已确认", idle=True)
        except Exception as error:
            self.snapshot = None
            detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
            result = TaskResult(False, 0, detail)
        self.done.emit({"content": result})
