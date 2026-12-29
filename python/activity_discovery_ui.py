"""Idle activity refreshes through Main's existing authorized query worker."""

import time
from copy import deepcopy
from functools import wraps
from inspect import signature
from PyQt5 import QtCore

from activity_discovery import RefreshSchedule, panel_gaps, record_snapshot, scope_for
from saved_role_account import session_is_live


def yield_activity_prefetch(method):
    """Let one short readonly request finish before a foreground command starts."""
    positional = len(signature(method).parameters) - 1
    @wraps(method)
    def call(window, *args, **kwargs):
        # Qt's clicked(bool) otherwise reaches the wrapper instead of being trimmed.
        if len(args) > positional and all(type(value) is bool for value in args[positional:]):
            args = args[:positional]
        monitor = getattr(window, "_activity_discovery", None)
        if monitor is not None and monitor.defer(lambda: method(window, *args, **kwargs)):
            return True
        return method(window, *args, **kwargs)
    return call


class ActivityDiscoveryController(QtCore.QObject):
    def __init__(self, window):
        super().__init__(window)
        self.window, self.target = window, None
        self.schedule = RefreshSchedule()
        self.active_worker = None
        self._has_catalog_snapshot = False
        self.prefetch_worker = None
        self.detail_cache = {}
        self.detail_errors = {}
        self._pending_foreground = None
        self._prefetch_due = 0
        self.timer = QtCore.QTimer(self)
        self.timer.setInterval(2000)
        self.timer.timeout.connect(self.tick)
        self.timer.start()
        window.task_batch_finished.connect(self.finished)
        window.dash.chk_auto_activities.toggled.connect(self.enabled_changed)

    def bind(self, bot):
        self.detail_cache.clear()
        self.detail_errors.clear()
        self._pending_foreground = None
        if self.prefetch_worker is not None:
            self.prefetch_worker.stop()
        if not session_is_live(bot):
            self.target = None
            self._has_catalog_snapshot = False
            return
        try:
            scope = scope_for(bot, self.window._cur_channel())
        except ValueError:
            self.target = None
            self._has_catalog_snapshot = False
            return
        self.target = (bot, bot.cli, bot.cli.sock, scope)
        self.schedule = RefreshSchedule()
        self.active_worker = None
        self._has_catalog_snapshot = False
        self.window.dash.lb_activity_watch.setText(
            "自动发现：等待首次查询" if self.window.dash.chk_auto_activities.isChecked()
            else "自动发现已关闭")

    def enabled_changed(self, enabled):
        self.schedule.paused = not enabled
        if not enabled and self.prefetch_worker is not None:
            self.prefetch_worker.stop()
        if enabled:
            self.schedule.due = 0
        self.window.dash.lb_activity_watch.setText(
            "自动发现：等待空闲查询" if enabled else "自动发现已关闭")

    def stop(self):
        self.schedule.paused = True
        self._pending_foreground = None
        if self.prefetch_worker is not None:
            self.prefetch_worker.stop()
        if self.window.dash.chk_auto_activities.isChecked():
            self.window.dash.lb_activity_watch.setText("自动发现已暂停，重新勾选或手动刷新可恢复")

    def current(self):
        w = self.window
        if self.target is None or w._closing:
            return False
        bot, client, sock, scope = self.target
        try:
            return (w.bot is bot and bot.cli is client and client.sock is sock
                    and session_is_live(bot)
                    and scope_for(bot, w._cur_channel()) == scope
                    and w._connected_account == (w.ed_account.text().strip(), w._cur_channel()))
        except (ValueError, AttributeError):
            return False

    def overview_refresh_due(self):
        """Whether returning to the overview needs another catalog query."""
        if not self.current() or not self._has_catalog_snapshot:
            return True
        client = self.target[1]
        epoch = getattr(client, "_activity_catalog_epoch", 0)
        server_now = client.now()
        return (epoch != self.schedule.push_epoch
                or time.monotonic() >= self.schedule.due
                or self.schedule.boundary is not None
                and server_now >= self.schedule.boundary)

    def eligible(self):
        w = self.window
        if (not self.current() or not w.dash.chk_auto_activities.isChecked()
                or w._operation_active() or w._other_window_active()
                or getattr(getattr(w, "_desktop", None), "paused", False)
                or getattr(w, "_batch_queue", None) is not None
                or getattr(w, "_pending_batch_run", False)):
            return False
        # Also leave the socket to a visible modal dialog.
        from PyQt5.QtWidgets import QApplication
        return QApplication.activeModalWidget() is None

    def tick(self):
        if self.active_worker is not None or not self.eligible():
            return
        client = self.target[1]
        epoch = getattr(client, "_activity_catalog_epoch", 0)
        if not self.schedule.ready(time.monotonic(), epoch, client.now()):
            if not self.schedule.paused:
                self.prefetch_next()
            return
        self.schedule.started(epoch)
        if self.window.refresh_dashboard():
            self.active_worker = self.window.worker
        else:
            self.schedule.finished(False, time.monotonic())

    def detail_key(self, event):
        client = self.target[1]
        end = event.get("end_time", 0)
        return (tuple(event.get(key) for key in ("bid", "camp_id", "panel_type", "cli_type")),
                end, getattr(client, "_activity_catalog_epoch", 0),
                int(client.now() + 28800) // 86400)

    def cached_detail(self, event):
        if not self.current():
            return None
        entry = self.detail_cache.get(event["bid"])
        if (entry is None or entry[0] != self.detail_key(event)
                or time.monotonic() >= entry[1]
                or event.get("end_time", 0) and self.target[1].now() >= event["end_time"]):
            return None
        return deepcopy(entry[2])

    def remember_detail(self, event, snapshot):
        if not self.current() or not isinstance(snapshot, dict) or snapshot.get("bid") != event["bid"]:
            return
        self.detail_cache[event["bid"]] = (self.detail_key(event), time.monotonic() + 300,
                                           deepcopy(snapshot))
        self.detail_errors.pop(event["bid"], None)

    def defer(self, callback):
        if self.prefetch_worker is None:
            return False
        if not self.window._closing:
            self._pending_foreground = (self.target, callback)
        self.prefetch_worker.stop()
        return True

    def prefetch_next(self):
        if (not self._has_catalog_snapshot or self.prefetch_worker is not None
                or time.monotonic() < self._prefetch_due):
            return
        events = list(self.window.activity_center.events.values())
        events.sort(key=lambda row: row["bid"] not in self.window.activity_center._claimable)
        for event in events:
            if self.cached_detail(event) is not None:
                continue
            failed = self.detail_errors.get(event["bid"])
            if failed and failed[0] == self.detail_key(event) and time.monotonic() < failed[1]:
                continue
            from gui_bridge import GuiDetailWorker
            worker = GuiDetailWorker(self.target[0], "activity_aims", {"bid": event["bid"]}, self)
            worker.cache_event, worker.cache_target = deepcopy(event), self.target
            worker.cache_key = self.detail_key(event)
            self.prefetch_worker = worker
            worker.finished.connect(self.prefetch_finished)
            worker.start()
            break

    def prefetch_finished(self):
        worker = self.sender()
        if worker is not self.prefetch_worker:
            return
        self.prefetch_worker = None
        current = (self.current() and worker.cache_target == self.target
                   and self.window.bot is worker.bot and worker.source_current())
        same_batch = current and worker.cache_key == self.detail_key(worker.cache_event)
        if same_batch and not worker._stop:
            if worker.snapshot is not None:
                self.remember_detail(worker.cache_event, worker.snapshot)
                self.window.activity_center.detail_available(worker.cache_event)
            else:
                self.detail_errors[worker.cache_event["bid"]] = (
                    self.detail_key(worker.cache_event), time.monotonic() + 300)
        worker.deleteLater()
        pending, self._pending_foreground = self._pending_foreground, None
        self._prefetch_due = time.monotonic() + .5
        if (pending is not None and pending[0] == self.target and self.current()
                and not self.window._closing):
            QtCore.QTimer.singleShot(0, pending[1])
        if self.window._closing:
            QtCore.QTimer.singleShot(0, self.window.close)
        elif current and not self.schedule.paused:
            QtCore.QTimer.singleShot(650, self.tick)

    def query_started(self):
        """Manual and automatic refreshes share the same observation window."""
        if self.current():
            self.schedule.started(getattr(self.target[1], "_activity_catalog_epoch", 0))

    @QtCore.pyqtSlot(str, dict)
    def finished(self, mode, results):
        if mode in ("run", "simple_daily", "schedule"):
            self.detail_cache.clear()
            self.detail_errors.clear()
        if mode != "dashboard":
            return
        w = self.window
        automatic = self.active_worker is w.worker
        self.active_worker = None
        if not self.current():
            return
        result, snapshot = results.get("dashboard"), w.worker.snapshot
        if not result or not result.ok or snapshot is None:
            self.schedule.finished(False, time.monotonic())
            if automatic:
                w.dash.lb_activity_watch.setText("自动发现：查询未完成，稍后重试")
            return
        from activity_discovery import _catalog, next_check
        captured = self.target[1].now()
        try:
            catalog = _catalog(snapshot)
        except ValueError as error:
            self.schedule.finished(False, time.monotonic())
            w.dash.lb_activity_watch.setText("自动发现：目录未完整确认，稍后重试")
            w.log("[活动发现] " + str(error))
            return
        self._has_catalog_snapshot = True
        for event in w.activity_center.events.values():
            event["end_time"] = catalog[str(event["bid"])]["end_time"]
        detail = w.activity_center.detail
        if detail is not None:
            event = w.activity_center.events.get(detail.act["bid"])
            if event is not None:
                if detail.act.get("end_time", event["end_time"]) != event["end_time"]:
                    w.activity_center._discard_detail()
                else:
                    detail.act = deepcopy(event)
        valid_bids = {event["bid"] for event in snapshot["activities"]}
        self.detail_cache = {bid: entry for bid, entry in self.detail_cache.items() if bid in valid_bids}
        self.detail_errors = {bid: entry for bid, entry in self.detail_errors.items() if bid in valid_bids}
        delay = next_check(catalog, captured)
        boundary = min((row["end_time"] + 2 for row in catalog.values()
                        if row["end_time"] > captured), default=None)
        self.schedule.finished(True, time.monotonic(), delay, boundary)
        # Manual refresh resumes after an explicit stop, but never enables a disabled box.
        if w.dash.chk_auto_activities.isChecked() and not w.worker._stop:
            self.schedule.paused = False
        stamp = time.strftime("%H:%M:%S")
        prefix = "自动发现" if w.dash.chk_auto_activities.isChecked() else "手动刷新"
        text = f"{prefix}：{stamp} 已更新 {len(catalog)} 个活动"
        try:
            report = record_snapshot(self.target[0], snapshot, self.target[3]["channel"], now=captured)
            if report["first"]:
                w.log(f"[活动发现] 首次记录当前 {report['count']} 个活动")
            elif any(report[key] for key in ("added", "removed", "changed")):
                names = [catalog[key]["title"] for key in report["added"] + report["changed"]]
                w.log(f"[活动发现] 新增 {len(report['added'])}，结束 {len(report['removed'])}，"
                      f"换批/变更 {len(report['changed'])}；" + "、".join(names))
            gaps = panel_gaps(snapshot["activities"])
            if gaps:
                text += f"；{len(gaps)} 项面板映射未收录"
            w.dash.lb_activity_watch.setToolTip(
                "下次定时检查约 " + str(int(delay)) + " 秒后；服务器更新推送会提前触发。\n"
                "未收录的是客户端面板映射；领奖仍由已有通用或专用流程判断。\n"
                + "\n".join(f"{row['title']}：面板 {row['panel_type']}，批次 {row['camp_id']}"
                            for row in gaps))
        except (OSError, ValueError) as error:
            text += "；缓存未保存"
            w.log("[活动发现] " + str(error))
        w.dash.lb_activity_watch.setText(text)
