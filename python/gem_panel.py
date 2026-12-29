"""Saved-main automatic occupation with ordinary root reservation and true finish."""

from copy import deepcopy

from PyQt5 import QtCore, QtWidgets

OCCUPY_HOURS = 8
TIMER_MS = (OCCUPY_HOURS * 3600 + 300) * 1000


def _identity(row):
    return row["channel"], row["account"]


class _Worker(QtCore.QThread):
    line = QtCore.pyqtSignal(str)
    done = QtCore.pyqtSignal(list)

    def __init__(self, accounts, vip_gate=5, dry=False, parent=None, claims=None, *,
                 buy=False, max_buy=0, shared_sessions=None):
        super().__init__(parent)
        self.accounts = deepcopy(accounts)
        self.vip_gate, self.dry = vip_gate, dry
        self.buy, self.max_buy, self.claims = buy, max_buy, claims
        self.shared_sessions = dict(shared_sessions or {})
        self._stop = False

    def stop(self):
        self._stop = True

    def run(self):
        try:
            import gem_occupy as GO
        except Exception as error:
            self.done.emit([{"name": row["primary_role"]["name"], "channel": row["channel"],
                             "ok": False, "msg": "执行器导入失败：" + type(error).__name__}
                            for row in self.accounts])
            return
        results = []
        for index, row in enumerate(self.accounts):
            name = row["primary_role"]["name"]
            if self._stop or self.isInterruptionRequested():
                results.append({"name": name, "channel": row["channel"], "ok": False,
                                "msg": "已停止，未执行该角色", "unexecuted": True})
                continue
            self.line.emit(f"[{index + 1}/{len(self.accounts)}] {name}")
            try:
                value = GO.run_account(
                    row["account"], row["password"], row["channel"], row["srv"],
                    log=self.line.emit, vip_gate=self.vip_gate, dry=self.dry,
                    claims=self.claims, seq=index, role_binding=row["primary_role"],
                    borrowed_bot=self.shared_sessions.get(_identity(row)),
                    buy=self.buy, max_buy=self.max_buy,
                    stop=lambda: self._stop or self.isInterruptionRequested())
                if not isinstance(value, dict) or type(value.get("ok")) is not bool:
                    raise RuntimeError("执行器未返回有效结果")
                value["name"], value["channel"] = name, row["channel"]
                results.append(value)
            except Exception as error:
                results.append({"name": name, "channel": row["channel"], "ok": False,
                                "msg": "执行异常：" + type(error).__name__})
        self.done.emit(results)


class GemOccupyPanel(QtWidgets.QWidget):
    results_ready = QtCore.pyqtSignal(list)

    def __init__(self, bot_getter=None, parent=None, log=None):
        super().__init__(parent)
        self._bot_getter, self._log = bot_getter, log
        self._worker = None
        self._running = self._closing = False
        self._pending_results = None
        self._last_results = []
        self._accounts = []
        self._controls = []
        self._operation_host = None
        self._auto_armed = False
        self._build()
        self._tmr = QtCore.QTimer(self)
        self._tmr.setSingleShot(True)
        self._tmr.timeout.connect(self._on_timer)
        self._close_timer = QtCore.QTimer(self)
        self._close_timer.setSingleShot(True)
        self._close_timer.timeout.connect(self.close)
        self.chk_auto.toggled.connect(self._on_auto)
        self.chk_buy.toggled.connect(self.sp_buy.setEnabled)
        self.sp_buy.setEnabled(False)
        self._load_accounts()
        self._update_next()

    def _build(self):
        layout = QtWidgets.QVBoxLayout(self)
        heading = QtWidgets.QLabel("自動上寶石")
        heading.setStyleSheet("font-weight:bold;")
        layout.addWidget(heading)
        bar = QtWidgets.QHBoxLayout()
        self.chk_all = QtWidgets.QCheckBox("全选")
        self.chk_all.setChecked(True)
        self.chk_all.toggled.connect(self._toggle_all)
        bar.addWidget(self.chk_all)
        self.btn_run = QtWidgets.QPushButton("运行选中")
        self.btn_run.clicked.connect(self.on_run)
        bar.addWidget(self.btn_run)
        self.btn_stop = QtWidgets.QPushButton("停止")
        self.btn_stop.clicked.connect(self.on_stop)
        self.btn_stop.setEnabled(False)
        bar.addWidget(self.btn_stop)
        self.chk_dry = QtWidgets.QCheckBox("仅查看")
        bar.addWidget(self.chk_dry)
        bar.addWidget(QtWidgets.QLabel("高V分界线"))
        self.sp_gate = QtWidgets.QSpinBox()
        self.sp_gate.setRange(1, 15)
        self.sp_gate.setValue(5)
        bar.addWidget(self.sp_gate)
        self.chk_buy = QtWidgets.QCheckBox("次数不足购买")
        bar.addWidget(self.chk_buy)
        bar.addWidget(QtWidgets.QLabel("每号最多购买"))
        self.sp_buy = QtWidgets.QSpinBox()
        self.sp_buy.setRange(0, 4)
        self.sp_buy.setValue(0)
        bar.addWidget(self.sp_buy)
        self.chk_auto = QtWidgets.QCheckBox("8小时自动")
        bar.addWidget(self.chk_auto)
        bar.addStretch()
        layout.addLayout(bar)
        self.lb_next = QtWidgets.QLabel()
        layout.addWidget(self.lb_next)
        self.tbl = QtWidgets.QTableWidget(0, 8)
        self.tbl.setHorizontalHeaderLabels(["选择", "角色", "渠道", "VIP", "坑位", "房间", "位置", "结果"])
        self.tbl.setEditTriggers(QtWidgets.QTableWidget.NoEditTriggers)
        self.tbl.horizontalHeader().setStretchLastSection(True)
        self.tbl.setColumnWidth(0, 46)
        layout.addWidget(self.tbl, 1)
        self.lb_guard = QtWidgets.QLabel("仅占空闲守卫坑；已有占领保持不动")
        layout.addWidget(self.lb_guard)
        self.txt = QtWidgets.QPlainTextEdit()
        self.txt.setReadOnly(True)
        self.txt.setMaximumHeight(180)
        layout.addWidget(self.txt)

    def log(self, text):
        text = str(text)
        self.txt.appendPlainText(text)
        if callable(self._log):
            self._log(text)

    def _toggle_all(self, checked):
        if self._running:
            return
        for index in range(self.tbl.rowCount()):
            item = self.tbl.item(index, 0)
            if item is not None:
                item.setCheckState(QtCore.Qt.Checked if checked else QtCore.Qt.Unchecked)

    def _load_accounts(self):
        import gem_occupy as GO
        import channels as CH
        selected = {_identity(row) for index, row in enumerate(self._accounts)
                    if self.tbl.item(index, 0).checkState() == QtCore.Qt.Checked}
        had_rows = bool(self._accounts)
        try:
            accounts = GO.bound_accounts()
        except Exception as error:
            self._accounts = []
            self.tbl.setRowCount(0)
            self.log("保存的大号名单未确认：" + type(error).__name__)
            return False
        self._accounts = accounts
        self.tbl.setRowCount(len(accounts))
        for index, row in enumerate(accounts):
            item = QtWidgets.QTableWidgetItem()
            item.setFlags(QtCore.Qt.ItemIsEnabled | QtCore.Qt.ItemIsUserCheckable)
            item.setCheckState(QtCore.Qt.Checked if not had_rows or _identity(row) in selected
                               else QtCore.Qt.Unchecked)
            self.tbl.setItem(index, 0, item)
            values = [row["primary_role"]["name"], CH.get_channel(row["channel"]).name_cn,
                      "", "", "", "", ""]
            for column, text in enumerate(values, 1):
                self.tbl.setItem(index, column, QtWidgets.QTableWidgetItem(text))
        self.log(f"已保存绑定大号 {len(accounts)} 个")
        return True

    def _selected_accounts(self):
        return [row for index, row in enumerate(self._accounts)
                if self.tbl.item(index, 0).checkState() == QtCore.Qt.Checked]

    def _shared_sessions(self, accounts):
        from saved_role_account import shared_login_session
        host = self.window()
        parent_bot = self._bot_getter() if callable(self._bot_getter) else None
        getter = getattr(host, "known_shared_sessions", None)
        known = getter() if callable(getter) else [parent_bot]
        result = {}
        for row in accounts:
            bot = shared_login_session(known, row["account"], row["channel"], row["primary_role"])
            if bot is not None and bot is not parent_bot:
                raise RuntimeError("选中账号已在其他子面板连接，请先在那里断开")
            if bot is not None:
                result[_identity(row)] = bot
        return result

    def has_active_work(self):
        return self._running or (self._worker is not None and self._worker.isRunning())

    def _reserve(self):
        host = self.window()
        acquire = getattr(host, "acquire_panel_operation", None)
        if callable(acquire):
            if not acquire(self):
                return False
            self._operation_host = host
        controls = [self.tbl, self.chk_all, self.btn_run, self.chk_dry, self.sp_gate,
                    self.chk_buy, self.sp_buy, self.chk_auto]
        self._controls = [(control, control.isEnabled()) for control in controls]
        for control in controls:
            control.setEnabled(False)
        self.btn_stop.setEnabled(True)
        return True

    def on_run(self):
        if self._closing or getattr(self, "_host_closing", False) or not self.isEnabled() or self.has_active_work():
            return False
        if not self._load_accounts():
            return False
        accounts = self._selected_accounts()
        if not accounts:
            self.log("没有选中的绑定大号，未运行")
            return False
        try:
            shared = self._shared_sessions(accounts)
            import gem_guard as GG
            claims = GG.ClaimTable()
        except Exception as error:
            self.log("未启动：" + str(error))
            return False
        if not self._reserve():
            self.log("数据窗口已有操作，未启动")
            return False
        self._tmr.stop()
        self._running = True
        self._pending_results = None
        self._run_accounts = deepcopy(accounts)
        self._worker = None
        try:
            worker = _Worker(
                accounts, self.sp_gate.value(), self.chk_dry.isChecked(), self, claims,
                buy=self.chk_buy.isChecked(), max_buy=self.sp_buy.value(), shared_sessions=shared)
            self._worker = worker
            worker.line.connect(self.log)
            worker.done.connect(self._on_done)
            worker.finished.connect(self._finish_worker)
            worker.start()
        except Exception as error:
            self.log("执行器启动失败：" + type(error).__name__)
            self._finish_worker()
            return False
        return True

    def _on_done(self, results):
        self._pending_results = results

    def _finish_worker(self):
        if not self._running or (self._worker is not None and self._worker.isRunning()):
            return
        raw = self._pending_results if isinstance(self._pending_results, list) else []
        results = []
        for index, row in enumerate(self._run_accounts):
            value = raw[index] if index < len(raw) else None
            if (not isinstance(value, dict) or type(value.get("ok")) is not bool
                    or value.get("name") != row["primary_role"]["name"]
                    or value.get("channel") != row["channel"]):
                value = {"name": row["primary_role"]["name"], "channel": row["channel"],
                         "ok": False, "msg": "线程未返回有效结果"}
            results.append(value)
            table_index = next(i for i, entry in enumerate(self._accounts) if _identity(entry) == _identity(row))
            cells = [value.get("vip"), value.get("tier"), value.get("page"), value.get("hole"),
                     value.get("msg") or value.get("err") or ""]
            for column, text in enumerate(cells, 3):
                self.tbl.setItem(table_index, column, QtWidgets.QTableWidgetItem(
                    "" if text is None else str(text)))
            self.tbl.scrollToItem(self.tbl.item(table_index, 1), QtWidgets.QAbstractItemView.EnsureVisible)
        self._last_results = results
        self._running = False
        self._pending_results = None
        worker, self._worker = self._worker, None
        for control, enabled in self._controls:
            control.setEnabled(enabled)
        self._controls = []
        self.btn_stop.setEnabled(False)
        host, self._operation_host = self._operation_host, None
        if host is not None:
            host.release_panel_operation(self)
        if worker is not None:
            worker.deleteLater()
        self.log(f"已确认 {sum(value['ok'] for value in results)}/{len(results)} 个角色")
        if self.chk_auto.isChecked() and not self._closing and not getattr(self, "_host_closing", False):
            self._auto_armed = True
            self._tmr.start(TIMER_MS)
        self._update_next()
        self.results_ready.emit(results)
        if self._closing:
            self._close_timer.start(0)

    def on_stop(self):
        self._auto_armed = False
        self.chk_auto.setChecked(False)
        self._tmr.stop()
        if self._worker is not None:
            self._worker.stop()
            self._worker.requestInterruption()
        self.log("已请求停止，等待当前收发结束")

    def _on_auto(self, checked):
        self._auto_armed = checked
        if checked and not self.has_active_work() and not self._closing:
            self._tmr.start(TIMER_MS)
        elif not checked:
            self._tmr.stop()
        self._update_next()

    def _on_timer(self):
        if self._closing or getattr(self, "_host_closing", False) or not self.chk_auto.isChecked():
            return
        if not self.on_run() and self._auto_armed:
            self._tmr.start(60000)
        self._update_next()

    def _update_next(self):
        if self._tmr.isActive():
            minutes = max(0, self._tmr.remainingTime()) // 60000
            self.lb_next.setText(f"下次自动：{minutes // 60}小时{minutes % 60}分后")
        else:
            self.lb_next.setText("自动：关闭" if not self.chk_auto.isChecked() else "自动：等待收尾")

    def closeEvent(self, event):
        self._closing = True
        self.on_stop()
        if self.has_active_work():
            self._close_timer.start(100)
            event.ignore()
            return
        self._close_timer.stop()
        super().closeEvent(event)


if __name__ == "__main__":
    import sys
    app = QtWidgets.QApplication(sys.argv)
    panel = GemOccupyPanel()
    panel.resize(1100, 640)
    panel.setWindowTitle("自動上寶石")
    panel.show()
    sys.exit(app.exec_())
