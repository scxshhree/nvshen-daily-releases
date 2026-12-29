"""Compact navigation and a session-bound, inline activity workspace."""
import re
import time

from PyQt5 import QtCore, QtGui, QtWidgets
import theme as TH


HIDDEN_TASKS = frozenset({
    "reset_daily", "reset_2day", "reset_3day", "reset_weekly",
    "reset_biweekly", "reset_season", "act_weekly", "act_biweekly",
    "act_daily", "act_perm", "act_other",
})
EXPLORATION = frozenset({
    "interstellar", "labyrinth", "element", "bossrealm", "heaven",
    "heavenruins", "trial", "stonedun",
})


def task_group(key, task):
    return "探索" if key in EXPLORATION else task.category


def task_groups(tasks):
    groups = {}
    for key, task in tasks.items():
        if key not in HIDDEN_TASKS:
            groups.setdefault(task_group(key, task), []).append(key)
    return groups


def plain(text):
    return re.sub(r"[\U00010000-\U0010ffff\u2300-\u27ff\u2b00-\u2bff\ufe0f★☆]",
                  "", str(text)).strip()


def scroll_page(widget):
    scroll = QtWidgets.QScrollArea()
    scroll.setWidgetResizable(True)
    scroll.setFrameShape(QtWidgets.QFrame.NoFrame)
    scroll.setWidget(widget)
    return scroll


def polish_tree(widget):
    """Remove obsolete decorative glyphs, retaining all commands and bindings."""
    for item in [widget] + widget.findChildren(QtWidgets.QWidget):
        if isinstance(item, (QtWidgets.QAbstractButton, QtWidgets.QLabel)):
            item.setText(plain(item.text()))
        if isinstance(item, QtWidgets.QToolButton) and not item.icon().isNull():
            text = item.toolTip() + item.text()
            name = ("close" if any(word in text for word in ("停止", "关闭", "取消"))
                    else "check" if any(word in text for word in ("保存", "绑定", "领取"))
                    else "help" if any(word in text for word in ("设置", "状态", "信息"))
                    else "search")
            item.setIcon(TH.icon(name))
        elif isinstance(item, QtWidgets.QGroupBox):
            item.setTitle(plain(item.title()))
        elif isinstance(item, QtWidgets.QTabWidget):
            for index in range(item.count()):
                item.setTabText(index, plain(item.tabText(index)))
        if isinstance(item, QtWidgets.QTableView):
            item.setShowGrid(False)
        if type(item) is QtWidgets.QFrame:
            item.setStyleSheet("")
            item.setProperty("workspaceSection", True)
        if isinstance(item, QtWidgets.QGroupBox):
            item.setStyleSheet("")
        if isinstance(item, QtWidgets.QPushButton) and not item.icon().isNull():
            text = item.text()
            icon = ("help" if "设置" in text else "check" if any(
                word in text for word in ("保存", "领取", "绑定")) else None)
            if icon:
                item.setIcon(TH.icon(icon))
        if isinstance(item, QtWidgets.QFrame) and item.frameShape() in (
                QtWidgets.QFrame.HLine, QtWidgets.QFrame.VLine):
            item.hide()
    for action in widget.findChildren(QtWidgets.QAction):
        action.setText(plain(action.text()))


class Navigation(QtWidgets.QWidget):
    advanced_requested = QtCore.pyqtSignal()

    def __init__(self, tabs, parent=None):
        super().__init__(parent)
        layout = QtWidgets.QHBoxLayout(self)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.setSpacing(6)
        self.buttons = []
        self._overview_clicks, self._last_overview_click = 0, 0
        group = QtWidgets.QButtonGroup(self)
        group.setExclusive(True)
        assets = ("overview", "check", "event", "ship", "report")
        for index in range(tabs.count()):
            button = QtWidgets.QPushButton(tabs.tabText(index))
            button.setObjectName("workspaceNavigation")
            button.setCheckable(True)
            button.setFixedHeight(40)
            button.setMinimumWidth(96)
            rel = TH.ASSETS.get(assets[index % len(assets)])
            pm = TH.load_asset(rel, (20, 20)) if rel else None
            button.setIcon(QtGui.QIcon(pm) if pm is not None else QtGui.QIcon())
            button.setIconSize(QtCore.QSize(20, 20))
            button.clicked.connect(lambda checked=False, i=index: tabs.setCurrentIndex(i))
            button.clicked.connect(lambda checked=False, i=index: self._count_overview(i))
            group.addButton(button, index)
            layout.addWidget(button)
            self.buttons.append(button)
        layout.addStretch(1)
        tabs.currentChanged.connect(self.select)
        self.select(tabs.currentIndex())

    def _count_overview(self, index):
        if index != 0:
            self._overview_clicks = 0
            return
        now = time.monotonic()
        self._overview_clicks = self._overview_clicks + 1 if now - self._last_overview_click < 2 else 1
        self._last_overview_click = now
        if self._overview_clicks == 10:
            self._overview_clicks = 0
            self.advanced_requested.emit()

    def select(self, index):
        if 0 <= index < len(self.buttons):
            self.buttons[index].setChecked(True)


def remaining(seconds):
    if seconds <= 0:
        return "常驻"
    days, rest = divmod(seconds, 86400)
    hours, rest = divmod(rest, 3600)
    return f"{days}天 {hours}时" if days else f"{hours}时 {rest // 60}分"


class ActivityCenter(QtWidgets.QWidget):
    def __init__(self, owner):
        super().__init__(owner)
        self.owner = owner
        self.events = {}
        self.detail = None
        self._claimable = {}
        layout = QtWidgets.QVBoxLayout(self)
        layout.setContentsMargins(8, 8, 8, 8)
        header = QtWidgets.QHBoxLayout()
        self.search = QtWidgets.QLineEdit()
        self.search.setPlaceholderText("搜索当前活动")
        self.search.setClearButtonEnabled(True)
        self.search.textChanged.connect(self.filter_rows)
        header.addWidget(self.search, 1)
        self.count = QtWidgets.QLabel("尚未查询")
        header.addWidget(self.count)
        self.refresh_button = TH.styled_button(
            "刷新", "search", owner.refresh_dashboard, kind="")
        header.addWidget(self.refresh_button)
        self.claim_button = TH.styled_button(
            "领取可用奖励", "check",
            lambda: owner._start_worker(["actclaim"], action="run"))
        header.addWidget(self.claim_button)
        layout.addLayout(header)
        actions = QtWidgets.QHBoxLayout()
        actions.addWidget(QtWidgets.QLabel("玩法"))
        self.tasks = QtWidgets.QComboBox()
        self.tasks.setSizeAdjustPolicy(QtWidgets.QComboBox.AdjustToMinimumContentsLengthWithIcon)
        self.tasks.setMinimumContentsLength(10)
        for key, task in owner.tasks.items():
            if key not in HIDDEN_TASKS and (task.category == "活动" or key in EXPLORATION):
                self.tasks.addItem(plain(task.name), key)
        actions.addWidget(self.tasks, 1)
        self.settings_button = TH.styled_button(
            "设置", "help", lambda: owner.on_task_config_single(self.tasks.currentData()), kind="")
        actions.addWidget(self.settings_button)
        self.run_button = TH.styled_button("运行此项", "play", self.run_task, kind="")
        actions.addWidget(self.run_button)
        layout.addLayout(actions)
        split = QtWidgets.QSplitter(QtCore.Qt.Horizontal)
        self.table = QtWidgets.QTableWidget(0, 3)
        self.table.setHorizontalHeaderLabels(["当前活动", "剩余", "奖励"])
        self.table.horizontalHeader().setSectionResizeMode(0, QtWidgets.QHeaderView.Stretch)
        self.table.setColumnWidth(1, 100)
        self.table.setColumnWidth(2, 76)
        self.table.verticalHeader().hide()
        self.table.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        self.table.setSelectionMode(QtWidgets.QAbstractItemView.SingleSelection)
        self.table.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        self.table.setShowGrid(False)
        self.table.itemSelectionChanged.connect(self.open_selected)
        split.addWidget(self.table)
        self.detail_host = QtWidgets.QWidget()
        self.detail_layout = QtWidgets.QVBoxLayout(self.detail_host)
        self.detail_layout.setContentsMargins(0, 0, 0, 0)
        self.empty = QtWidgets.QLabel("选择活动")
        self.empty.setAlignment(QtCore.Qt.AlignCenter)
        self.detail_layout.addWidget(self.empty)
        split.addWidget(self.detail_host)
        split.setSizes([380, 600])
        split.setStretchFactor(1, 1)
        layout.addWidget(split, 1)

    def controls(self):
        return [self.table, self.search, self.refresh_button, self.claim_button,
                self.tasks, self.settings_button, self.run_button]

    def run_task(self):
        monitor = getattr(self.owner, "_activity_discovery", None)
        if monitor is not None and monitor.defer(self.run_task):
            return True
        key = self.tasks.currentData()
        if key in self.owner.tasks and self.owner._confirm_spend([key]):
            return self.owner._start_worker([key], action="run")
        return False

    def clear(self):
        if self.detail is not None and self.detail.has_active_work():
            return False
        self._discard_detail()
        self.events = {}
        self.table.setRowCount(0)
        self.count.setText("尚未查询")
        return True

    def _discard_detail(self):
        if self.detail is not None:
            self.detail_layout.removeWidget(self.detail)
            self.detail.hide()
            self.detail.deleteLater()
            self.detail = None
        self.empty.show()

    def set_catalog(self, groups, claimable):
        selected = self.detail.act["bid"] if self.detail is not None else None
        previous = self.events
        self.events = {event["bid"]: dict(event)
                       for entries in (groups or {}).values() for event in entries}
        for bid, event in self.events.items():
            old = previous.get(bid, {})
            if ("end_time" in old and all(event.get(key) == old.get(key)
                    for key in ("camp_id", "panel_type", "cli_type"))):
                event.setdefault("end_time", old["end_time"])
        self._claimable = claimable or {}
        blocked = self.table.blockSignals(True)
        try:
            self.table.setRowCount(0)
            for event in self.events.values():
                row = self.table.rowCount()
                self.table.insertRow(row)
                for col, value in enumerate((
                        event.get("title") or "未命名活动",
                        remaining(event.get("remain_sec", 0)),
                        "可领取" if event["bid"] in self._claimable else "查看")):
                    item = QtWidgets.QTableWidgetItem(str(value))
                    item.setData(QtCore.Qt.UserRole, event["bid"])
                    item.setToolTip(str(value))
                    self.table.setItem(row, col, item)
                if selected == event["bid"]:
                    self.table.selectRow(row)
        finally:
            self.table.blockSignals(blocked)
        if selected is not None:
            current = self.events.get(selected)
            # An expired/replaced batch invalidates the old reward selection.
            if current is None or any(current.get(k) != self.detail.act.get(k)
                                      for k in ("camp_id", "panel_type", "cli_type")):
                self._discard_detail()
        self.count.setText(f"{len(self.events)} 个活动")
        self.filter_rows()

    def filter_rows(self):
        text = self.search.text().strip().casefold()
        for row in range(self.table.rowCount()):
            self.table.setRowHidden(row, text not in self.table.item(row, 0).text().casefold())

    def select(self, bid):
        for row in range(self.table.rowCount()):
            if self.table.item(row, 0).data(QtCore.Qt.UserRole) == bid:
                self.search.clear()
                blocked = self.table.blockSignals(True)
                try:
                    self.table.selectRow(row)
                finally:
                    self.table.blockSignals(blocked)
                return bool(self.open_selected())
        return False

    def open_selected(self):
        monitor = getattr(self.owner, "_activity_discovery", None)
        background = monitor is not None and monitor.prefetch_worker is not None
        if (self.owner._operation_active() and not background) or self.owner._other_window_active():
            return False
        row = self.table.currentRow()
        if row < 0:
            return False
        bid = self.table.item(row, 0).data(QtCore.Qt.UserRole)
        event = self.events.get(bid)
        if event is None:
            return False
        cached = monitor.cached_detail(event) if monitor is not None else None
        if cached is None and background:
            monitor.defer(self.open_selected)
            return True
        if self.detail is not None and self.detail.act == event:
            return True if cached is not None else self.detail.refresh()
        self._discard_detail()
        from detail_views import ActivityOneDetail
        detail = ActivityOneDetail(self.detail_host, event, self.owner)
        detail.setWindowFlags(QtCore.Qt.Widget)
        detail.setMinimumSize(0, 0)
        detail.btn_close.hide()
        detail.lb_title.setText(event.get("title") or "活动")
        detail.lb_title.setWordWrap(True)
        detail.lb_sub.hide()
        detail.crumb_header.hide()
        detail.btn_refresh.setIcon(TH.icon("search"))
        detail.btn_claim.setIcon(TH.icon("check"))
        detail.btn_stop.setIcon(TH.icon("close"))
        detail.tb.horizontalHeader().setSectionResizeMode(1, QtWidgets.QHeaderView.Stretch)
        detail.tb.horizontalHeader().setSectionResizeMode(3, QtWidgets.QHeaderView.Stretch)
        detail.tb.setColumnWidth(0, 48)
        detail.tb.setColumnWidth(2, 70)
        detail.tb.horizontalHeader().setMinimumSectionSize(48)
        detail.tb.setColumnWidth(1, 200)
        detail.tb.setColumnWidth(3, 200)
        detail.tb.setShowGrid(False)
        self.empty.hide()
        self.detail_layout.addWidget(detail)
        self.detail = detail
        detail.show()
        if cached is not None:
            detail.apply_snapshot(cached)
            return True
        return detail.refresh()

    def detail_available(self, event):
        if self.detail is not None and self.detail.act == event and not self.detail.has_active_work():
            cached = self.owner._activity_discovery.cached_detail(event)
            if cached is not None:
                self.detail.apply_snapshot(cached)
