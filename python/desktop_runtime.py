"""Tray lifetime, current-thread power requests and suspend-safe caretaker pause."""

import ctypes
from ctypes import wintypes
import json
import os
from pathlib import Path
import time

from PyQt5 import QtCore, QtGui, QtWidgets
from paths import APP_DIR
from unattended_runtime import atomic_json

SETTINGS_PATH = Path(APP_DIR) / "desktop_settings.json"


def defaults():
    return {"schema": 1, "close_to_tray": True, "prevent_sleep": False}


def validate(value):
    if (not isinstance(value, dict) or set(value) != set(defaults())
            or type(value["schema"]) is not int or value["schema"] != 1
            or any(type(value[key]) is not bool for key in ("close_to_tray", "prevent_sleep"))):
        raise ValueError("桌面常驻设置无效")
    return value


def load():
    return validate(json.loads(SETTINGS_PATH.read_text(encoding="utf-8"))) if SETTINGS_PATH.exists() else defaults()


def execution_state(required):
    if os.name != "nt":
        return False
    function = ctypes.WinDLL("kernel32", use_last_error=True).SetThreadExecutionState
    function.argtypes, function.restype = [wintypes.DWORD], wintypes.DWORD
    return bool(function(0x80000000 | (1 if required else 0)))


class PowerEvents(QtCore.QAbstractNativeEventFilter):
    def __init__(self, desktop):
        super().__init__()
        self.desktop = desktop

    def nativeEventFilter(self, event_type, message):
        if os.name == "nt" and bytes(event_type) in (b"windows_generic_MSG", b"windows_dispatcher_MSG"):
            event = wintypes.MSG.from_address(int(message))
            if event.message == 0x218:
                if event.wParam == 4:
                    self.desktop.suspend()
                elif event.wParam in (7, 18):
                    self.desktop.resume()
        return False, 0


class DesktopController(QtCore.QObject):
    def __init__(self, window):
        super().__init__(window)
        self.window, self.exit_requested, self.sleep_held = window, False, False
        self.paused, self.resume_pending = False, False
        self.last_tick, self.closed = time.monotonic(), False
        try:
            self.settings = load()
        except Exception as error:
            self.settings = dict(defaults(), close_to_tray=False)
            window.log("[桌面设置] 读取失败，使用本次默认值；原文件保留：" + type(error).__name__)
        self.tray = None
        self.available = QtWidgets.QSystemTrayIcon.isSystemTrayAvailable()
        if self.available:
            icon = window.windowIcon()
            if icon.isNull():
                icon = window.style().standardIcon(QtWidgets.QStyle.SP_ComputerIcon)
            self.tray = QtWidgets.QSystemTrayIcon(icon, self)
            self.tray.setToolTip(window.windowTitle())
            menu = QtWidgets.QMenu(window)
            menu.addAction(icon, "打开主窗口", self.show)
            self.care_action = menu.addAction("全天托管")
            self.care_action.setCheckable(True)
            self.care_action.setChecked(window.chk_care.isChecked())
            self.care_action.triggered.connect(window.chk_care.setChecked)
            window.chk_care.toggled.connect(self.care_action.setChecked)
            menu.addSeparator()
            menu.addAction(window.style().standardIcon(QtWidgets.QStyle.SP_DialogCloseButton),
                           "退出", self.request_exit)
            self.tray.setContextMenu(menu)
            self.tray.activated.connect(self.activated)
            self.tray.show()
        settings_menu = window.menuBar().addMenu("设置与维护")
        self.close_action = settings_menu.addAction("关闭到托盘")
        self.close_action.setCheckable(True)
        self.close_action.setChecked(self.settings["close_to_tray"])
        self.close_action.setEnabled(self.available)
        self.close_action.toggled.connect(lambda state: self.set_option("close_to_tray", state))
        self.sleep_action = settings_menu.addAction("托管时阻止自动休眠")
        self.sleep_action.setCheckable(True)
        self.sleep_action.setChecked(self.settings["prevent_sleep"])
        self.sleep_action.toggled.connect(lambda state: self.set_option("prevent_sleep", state))
        settings_menu.addSeparator()
        settings_menu.addAction("钻石预算与托管设置", window._edit_care)
        settings_menu.addAction("今日钻石账本", self.show_spending)
        self.maintenance_menu = settings_menu
        settings_menu.addSeparator()
        settings_menu.addAction("退出", self.request_exit)
        self.filter = PowerEvents(self)
        QtWidgets.QApplication.instance().installNativeEventFilter(self.filter)
        QtWidgets.QApplication.instance().aboutToQuit.connect(self.close)
        self.timer = QtCore.QTimer(self)
        self.timer.setInterval(5000)
        self.timer.timeout.connect(self.tick)
        self.timer.start()
        window.chk_care.toggled.connect(self.update_power)
        self.update_power()

    def set_option(self, key, state):
        value = dict(self.settings, **{key: bool(state)})
        try:
            atomic_json(SETTINGS_PATH, validate(value))
            self.settings = value
        except Exception as error:
            action = self.close_action if key == "close_to_tray" else self.sleep_action
            action.blockSignals(True)
            action.setChecked(self.settings[key])
            action.blockSignals(False)
            self.window.log("[桌面设置] 未保存：" + type(error).__name__)
        self.update_power()

    def update_power(self, *_):
        required = (not self.closed and not self.paused and not self.window._closing
                    and self.settings["prevent_sleep"] and self.window.chk_care.isChecked())
        if required != self.sleep_held:
            if execution_state(required):
                self.sleep_held = required
            elif required:
                self.window.log("[托管] 阻止自动休眠请求失败，请检查 Windows 电源设置")

    def show(self):
        self.window.showNormal()
        self.window.raise_()
        self.window.activateWindow()

    def activated(self, reason):
        if reason in (QtWidgets.QSystemTrayIcon.Trigger, QtWidgets.QSystemTrayIcon.DoubleClick):
            self.show()

    def hide_on_close(self):
        if (not self.exit_requested and not self.window._closing and self.tray is not None
                and self.tray.isVisible() and self.available and self.settings["close_to_tray"]
                and QtWidgets.QApplication.activeModalWidget() is None):
            self.window.hide()
            return True
        return False

    def request_exit(self):
        self.exit_requested = True
        self.window.close()

    def suspend(self):
        if self.closed or self.window._closing or self.paused:
            return
        self.paused = True
        self.window._batch_stop = True
        self.window._pending_batch_run = False
        self.window.log("[电源] 系统暂停，已请求停止本轮；保留结果不明记录")
        # Do not toggle caretaker off: its durable enabled intent survives sleep.
        worker = getattr(self.window, "multi_worker", None)
        if worker is not None:
            worker.stop()
        worker = getattr(self.window, "worker", None)
        if worker is not None:
            worker.stop()
        worker = getattr(self.window, "lw", None)
        if worker is not None:
            self.window._stop_login = True
            worker.requestInterruption()
        reconciler = getattr(self.window, "_care_reconciler", None)
        if reconciler is not None:
            reconciler.cancel()
        for name in ("_account_dialog", "_panel_win", "content_win"):
            window = getattr(self.window, name, None)
            stop = getattr(window, "request_stop_work", None)
            if callable(stop):
                stop()
        self.update_power()

    def resume(self):
        if self.closed or self.window._closing:
            return
        if not self.paused:
            self.suspend()
        self.resume_pending = True

    def tick(self):
        now = time.monotonic()
        # Long event-loop gaps also cover missed OS resume notifications.
        if now - self.last_tick > 180:
            self.resume()
        self.last_tick = now
        if self.resume_pending:
            window = self.window
            if window._operation_active() or window._other_window_active():
                return
            data_window = getattr(window, "_panel_win", None)
            if data_window is not None and not getattr(data_window, "_closed", False):
                if not data_window.do_logout():
                    return
            if window.bot is not None:
                window.bot.close()
                window.bot = None
            pending = getattr(window.login_obj, "_pending_cli", None)
            if pending is not None:
                pending.close()
            window.login_obj = None
            window.roles = []
            window.lst_roles.clear()
            window._connected_account = None
            window._reset_session_display()
            self.resume_pending, self.paused = False, False
            window.log("[电源] 已恢复，旧连接已释放；托管按当前状态重新查询，不重放未知操作")
            QtCore.QTimer.singleShot(5000, window._care_tick)
        self.update_power()

    def show_spending(self):
        try:
            from spending import BudgetGate, CATEGORIES
            from account_dialog import load_accounts
            dialog = QtWidgets.QDialog(self.window)
            dialog.setWindowTitle("今日钻石账本")
            dialog.resize(800, 420)
            layout = QtWidgets.QVBoxLayout(dialog)
            table = QtWidgets.QTableWidget(0, 5)
            table.setHorizontalHeaderLabels(["账号", "确认支出", "关联操作奖励", "待核实额度", "分项支出"])
            table.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
            table.horizontalHeader().setStretchLastSection(True)
            layout.addWidget(table)
            for account in load_accounts():
                role = account.get("primary_role")
                if not role:
                    continue
                gate = BudgetGate(account["account"], account.get("channel") or "gjx",
                                  role, lambda: int(time.time()))
                if not gate.path.exists():
                    continue
                row = gate.summary()
                index = table.rowCount()
                table.insertRow(index)
                values = [role["name"], row["spent"], row["income"], row["pending"],
                          "、".join("%s %s" % (CATEGORIES[key], count)
                                   for key, count in row["categories"].items() if count) or "无"]
                for column, value in enumerate(values):
                    table.setItem(index, column, QtWidgets.QTableWidgetItem(str(value)))
            dialog.exec_()
        except Exception as error:
            self.window.log("[钻石账本] 读取失败：" + type(error).__name__)

    def close(self):
        if self.closed:
            return
        self.closed = True
        self.timer.stop()
        QtWidgets.QApplication.instance().removeNativeEventFilter(self.filter)
        if self.sleep_held:
            execution_state(False)
            self.sleep_held = False
        if self.tray is not None:
            self.tray.hide()
