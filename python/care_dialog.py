"""Transactional native caretaker editor with explicit mining and player policies."""

from copy import deepcopy
import re
from PyQt5 import QtCore, QtWidgets
import care_settings as CS


class CareSettingsDialog(QtWidgets.QDialog):
    def __init__(self, value, parent=None, accounts=None, allow_profiles=True):
        super().__init__(parent)
        self.value = CS.validate(value)
        self.widgets = {}
        self.setWindowTitle("全天托管设置")
        self.resize(680, 650)
        self.setMinimumSize(530, 500)
        layout = QtWidgets.QVBoxLayout(self)
        self.tabs = QtWidgets.QTabWidget()
        layout.addWidget(self.tabs, 1)
        self.accounts = accounts or []
        if allow_profiles:
            profile = self.page("单号方案")
            self.account_choice = QtWidgets.QComboBox()
            from unattended_runtime import account_key
            for account in self.accounts:
                try:
                    key = account_key(account)
                except ValueError:
                    continue
                role = account["primary_role"]
                self.account_choice.addItem(role["name"] + " · " + role["srv_id"], key)
            profile.addRow("账号", self.account_choice)
            edit = QtWidgets.QPushButton("编辑独立方案")
            edit.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_FileDialogDetailedView))
            edit.clicked.connect(self.edit_profile)
            profile.addRow(edit)
            inherit = QtWidgets.QPushButton("恢复跟随全局")
            inherit.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_BrowserReload))
            inherit.clicked.connect(self.inherit_profile)
            profile.addRow(inherit)
            self.profile_state = QtWidgets.QLabel()
            profile.addRow(self.profile_state)
            self.account_choice.currentIndexChanged.connect(self.update_profile_state)
            self.update_profile_state()
        modules = self.page("托管模块")
        self.boolean(modules, "daily.enabled", "每日执行日常")
        self.boolean(modules, "dispatch.idle_enabled", "自动领取挂机奖励")
        self.boolean(modules, "dispatch.enabled", "自动派遣")
        self.boolean(modules, "dispatch.diamond_refresh", "派遣允许钻石刷新")
        self.boolean(modules, "goldtouch.enabled", "自动免费点金")
        self.boolean(modules, "gem.enabled", "宝石秘境")
        self.boolean(modules, "exploration.enabled", "探索")
        daily = self.page("运行计划")
        time = QtWidgets.QTimeEdit(QtCore.QTime.fromString(self.value["daily"]["time"], "HH:mm"))
        time.setDisplayFormat("HH:mm")
        self.widgets["daily.time"] = time
        daily.addRow("日常开始时间", time)
        self.boolean(daily, "daily.catch_up", "错过时间后补跑")
        self.number(daily, "daily.retry_min", "失败补做间隔（分钟）", 1, 1440)
        self.number(daily, "daily.max_retries", "每天最多补做轮数", 0, 10)
        self.number(daily, "concurrency", "账号并发数", 1, 12)
        self.boolean(daily, "monitor.adaptive", "按订单与坑位到期时间安排检查")
        self.number(daily, "monitor.max_interval_min", "最长状态检查间隔（分钟）", 1, 1440)
        spending = self.page("钻石预算")
        self.number(spending, "spending.day_limit", "每号每日总支出上限", 0, 10000000)
        self.number(spending, "spending.reserve", "最低保留钻石", 0, 10000000)
        from spending import CATEGORIES
        for key, label in CATEGORIES.items():
            self.number(spending, "spending.categories." + key, label + "每日上限", 0, 10000000)
        exploration = self.page("探索")
        clock = QtWidgets.QTimeEdit(QtCore.QTime.fromString(self.value["exploration"]["time"], "HH:mm"))
        clock.setDisplayFormat("HH:mm")
        self.widgets["exploration.time"] = clock
        exploration.addRow("探索开始时间", clock)
        self.boolean(exploration, "exploration.interstellar", "星際開拓")
        self.boolean(exploration, "exploration.labyrinth", "隕落迷宮")
        self.number(exploration, "exploration.interval_min", "未发送失败重查间隔（分钟）", 1, 1440)
        self.number(exploration, "exploration.max_rooms", "迷宫每轮房间上限", 1, 5000)
        dispatch = self.page("派遣")
        self.number(dispatch, "dispatch.interval_min", "轮巡间隔（分钟）", 1, 1440)
        self.number(dispatch, "goldtouch.interval_min", "点金检查间隔（分钟）", 1, 1440)
        self.boolean(dispatch, "dispatch.unlimited", "派遣钻刷消费不限额")
        self.widgets["dispatch.unlimited"].setToolTip(
            "开启后派遣刷单不受单轮、每日及总支出上限限制，仍保留最低钻石余额")
        self.number(dispatch, "dispatch.cycle_gold", "每号每轮钻刷上限", 0, 100000)
        self.number(dispatch, "dispatch.day_gold", "每号每日钻刷上限", 0, 100000)
        self.number(dispatch, "dispatch.max_orders", "每号每轮最多派单", 0, 100)
        self.number(dispatch, "dispatch.max_refresh", "每号每轮最多刷新", 0, 1000)
        self.number(dispatch, "dispatch.idle_headroom", "领取挂机后的情报预留空间", 0, 100000)
        gem = self.page("宝石秘境")
        self.number(gem, "gem.interval_min", "轮巡间隔（分钟）", 1, 1440)
        tiers = QtWidgets.QWidget()
        row = QtWidgets.QHBoxLayout(tiers)
        row.setContentsMargins(0, 0, 0, 0)
        self.tiers = {}
        for key, label in ((3, "高级"), (2, "中级"), (1, "低级")):
            check = QtWidgets.QCheckBox(label)
            check.setChecked(key in self.value["gem"]["tiers"])
            self.tiers[key] = check
            row.addWidget(check)
        row.addStretch()
        gem.addRow("补位等级", tiers)
        self.boolean(gem, "gem.allow_players", "允许抢占其他玩家")
        self.boolean(gem, "gem.empty_first", "同等级空位优先")
        self.boolean(gem, "gem.players_first", "同等级优先抢占玩家")
        self.boolean(gem, "gem.optimize_team", "开战前补齐最强六人阵容")
        self.choice(gem, "gem.policy", "掠夺规范", (
            ("normal", "普通目标"), ("prefer_blacklist", "黑名单优先"),
            ("only_blacklist", "仅掠夺黑名单")))
        self.choice(gem, "gem.sort_by", "同等级目标顺序", (
            ("income", "实际累计收益从高到低"), ("power", "战力从高到低")))
        self.number(gem, "gem.power_percent", "目标战力 / 自身战力上限（%）", 0, 1000)
        self.widgets["gem.power_percent"].setToolTip("0为不限制；默认只选择战力不高于自己的目标")
        self.number(gem, "gem.max_power", "目标战力绝对上限", 0, 0xffffffff)
        self.widgets["gem.max_power"].setToolTip("0为不限制；与相对上限同时生效")
        self.number(gem, "gem.min_left_min", "玩家剩余时间下限（分钟）", 0, 480)
        self.number(gem, "gem.max_left_min", "玩家剩余时间上限（分钟）", 0, 480)
        lists = self.page("名单与专杀")
        for field, label in (
                ("white_names", "白名单角色名（禁止攻击）"), ("white_rids", "白名单玩家ID"),
                ("black_names", "黑名单角色名（优先攻击）"), ("black_rids", "黑名单玩家ID")):
            widget = QtWidgets.QPlainTextEdit()
            widget.setMaximumHeight(70)
            widget.setPlainText("\n".join(map(str, self.value["gem"][field])))
            widget.setToolTip("每行一个完整角色名" if field.endswith("names") else "每行一个玩家ID")
            self.widgets["gem." + field] = widget
            lists.addRow(label, widget)
        self.boolean(lists, "gem.assassinate", "专杀模式")
        self.text(lists, "gem.target_name", "专杀目标名字")
        self.text(lists, "gem.target_rid", "专杀目标玩家ID")
        self.widgets["gem.target_rid"].setToolTip("可留空；填写时同时核对名字和ID")
        cutoff = QtWidgets.QDoubleSpinBox()
        cutoff.setRange(.1, 24)
        cutoff.setDecimals(1)
        cutoff.setValue(self.value["gem"]["cutoff_hours"])
        self.widgets["gem.cutoff_hours"] = cutoff
        lists.addRow("普通模式保留的历史截止设置", cutoff)
        self.error = QtWidgets.QLabel("")
        self.error.setWordWrap(True)
        self.error.setStyleSheet("color:#ba3232")
        layout.addWidget(self.error)
        buttons = QtWidgets.QDialogButtonBox(QtWidgets.QDialogButtonBox.Save | QtWidgets.QDialogButtonBox.Cancel)
        buttons.accepted.connect(self.accept)
        buttons.rejected.connect(self.reject)
        layout.addWidget(buttons)

    def update_profile_state(self):
        key = self.account_choice.currentData()
        self.profile_state.setText("使用独立方案" if key in self.value["roles"] else "跟随全局设置")

    def inherit_profile(self):
        self.value["roles"].pop(self.account_choice.currentData(), None)
        self.update_profile_state()

    def edit_profile(self):
        key = self.account_choice.currentData()
        if not key:
            return
        try:
            current = self.result_settings()
            draft = dict(current["roles"].get(key) or {field: item for field, item in current.items()
                                                      if field != "roles"}, roles={})
            dialog = CareSettingsDialog(draft, self, allow_profiles=False)
            self._profile_dialog = dialog
            dialog.setWindowTitle("单号方案 · " + self.account_choice.currentText())
            if dialog.exec_() == QtWidgets.QDialog.Accepted:
                self.value["roles"][key] = {field: item for field, item in dialog.result_settings().items()
                                            if field != "roles"}
            dialog.deleteLater()
            self._profile_dialog = None
            self.update_profile_state()
        except ValueError as error:
            self.error.setText(str(error))

    def page(self, name):
        area = QtWidgets.QScrollArea()
        area.setWidgetResizable(True)
        area.setFrameShape(QtWidgets.QFrame.NoFrame)
        widget = QtWidgets.QWidget()
        form = QtWidgets.QFormLayout(widget)
        form.setRowWrapPolicy(QtWidgets.QFormLayout.WrapLongRows)
        form.setFieldGrowthPolicy(QtWidgets.QFormLayout.AllNonFixedFieldsGrow)
        form.setVerticalSpacing(12)
        area.setWidget(widget)
        self.tabs.addTab(area, name)
        return form

    def get(self, path):
        value = self.value
        for key in path.split("."):
            value = value[key]
        return value

    def boolean(self, form, key, label):
        widget = QtWidgets.QCheckBox()
        widget.setChecked(self.get(key))
        self.widgets[key] = widget
        form.addRow(label, widget)

    def number(self, form, key, label, low, high):
        widget = QtWidgets.QDoubleSpinBox() if high > 2147483647 else QtWidgets.QSpinBox()
        if isinstance(widget, QtWidgets.QDoubleSpinBox):
            widget.setDecimals(0)
        widget.setRange(low, high)
        widget.setValue(self.get(key))
        self.widgets[key] = widget
        form.addRow(label, widget)

    def choice(self, form, key, label, values):
        widget = QtWidgets.QComboBox()
        for value, text in values:
            widget.addItem(text, value)
        widget.setCurrentIndex(widget.findData(self.get(key)))
        self.widgets[key] = widget
        form.addRow(label, widget)

    def text(self, form, key, label):
        widget = QtWidgets.QLineEdit(str(self.get(key) or ""))
        self.widgets[key] = widget
        form.addRow(label, widget)

    def result_settings(self):
        value = deepcopy(self.value)
        for path, widget in self.widgets.items():
            if isinstance(widget, QtWidgets.QCheckBox):
                item = widget.isChecked()
            elif isinstance(widget, QtWidgets.QTimeEdit):
                item = widget.time().toString("HH:mm")
            elif isinstance(widget, QtWidgets.QComboBox):
                item = widget.currentData()
            elif isinstance(widget, (QtWidgets.QSpinBox, QtWidgets.QDoubleSpinBox)):
                item = widget.value()
                if path != "gem.cutoff_hours":
                    item = int(item)
            elif isinstance(widget, QtWidgets.QPlainTextEdit):
                lines = [line.strip() for line in widget.toPlainText().splitlines() if line.strip()]
                if path.endswith("rids"):
                    lines = [int(item) if re.fullmatch(r"[0-9]+", item) else -1 for item in lines]
                item = lines
            else:
                item = widget.text().strip()
                if path == "gem.target_rid":
                    if item and not re.fullmatch(r"[0-9]+", item):
                        raise ValueError("专杀目标ID须为正整数或留空")
                    item = int(item or 0)
            parts = path.split(".")
            parent = value
            for key in parts[:-1]:
                parent = parent[key]
            parent[parts[-1]] = item
        value["gem"]["tiers"] = [key for key, check in self.tiers.items() if check.isChecked()]
        return CS.validate(value)

    def accept(self):
        try:
            self.result_settings()
        except ValueError as error:
            self.error.setText(str(error))
            return
        super().accept()

    def reject(self):
        child = getattr(self, "_profile_dialog", None)
        if child is not None:
            child.reject()
        super().reject()
