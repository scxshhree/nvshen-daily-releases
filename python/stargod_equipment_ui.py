"""A native equipment dialog sharing the main window's modal operation owner."""

from copy import deepcopy
from PyQt5 import QtCore, QtWidgets

from config_dialog import SettingsDialog
import stargod_equipment as E


class EquipmentWorker(QtCore.QThread):
    progress = QtCore.pyqtSignal(str)

    def __init__(self, bot, action, argument, parent):
        super().__init__(parent)
        self.bot, self.client, self.socket = bot, bot.cli, bot.cli.sock
        self.role = deepcopy(bot.role)
        self.action, self.argument = action, deepcopy(argument)
        self.output, self.error, self.cancelled = None, "", False

    def stop(self):
        self.cancelled = True
        self.requestInterruption()

    def stopped(self):
        return (self.cancelled or self.isInterruptionRequested()
                or self.bot.cli is not self.client or self.client.sock is not self.socket
                or self.bot.role != self.role)

    def run(self):
        from task_feature import make_r
        try:
            if self.stopped():
                raise RuntimeError("当前角色或连接已变化")
            session = E.EquipmentSession(make_r(self.bot), self.stopped, self.progress.emit)
            if self.action == "read":
                self.output = {"snapshot": session.snapshot(), "detail": "当前穿戴已读取"}
            elif self.action == "apply":
                self.output = session.execute(self.argument)
            elif self.action == "restore":
                self.output = session.restore(self.argument)
            else:
                raise ValueError("未知星神穿戴操作")
            if self.stopped():
                self.output = None
        except Exception as error:
            self.error = str(error) if isinstance(error, (RuntimeError, ValueError)) else type(error).__name__


class StarGodEquipmentDialog(SettingsDialog):
    def __init__(self, parent):
        super().__init__(parent)
        self.bot, self.client, self.socket = parent.bot, parent.bot.cli, parent.bot.cli.sock
        self.role = deepcopy(parent.bot.role)
        self.native, self.snapshot, self.plan = E.rules(), None, None
        self._catalog_worker, self._cancelled = None, False
        self.setWindowTitle("星神穿戴")
        self.setMinimumSize(520, 540)
        self.resize(760, 650)
        root = QtWidgets.QVBoxLayout(self)
        title = QtWidgets.QHBoxLayout()
        heading = QtWidgets.QLabel("星神穿戴")
        font = heading.font()
        font.setPointSize(16)
        font.setBold(True)
        heading.setFont(font)
        title.addWidget(heading)
        title.addStretch()
        title.addWidget(QtWidgets.QLabel(self.role.get("name", "")))
        self.read_button = QtWidgets.QToolButton()
        self.read_button.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_BrowserReload))
        self.read_button.setToolTip("重新读取当前角色")
        self.read_button.clicked.connect(lambda: self.start("read"))
        title.addWidget(self.read_button)
        root.addLayout(title)
        form = QtWidgets.QFormLayout()
        form.setRowWrapPolicy(QtWidgets.QFormLayout.WrapLongRows)
        self.partner_box = QtWidgets.QComboBox()
        self.partner_box.setSizeAdjustPolicy(QtWidgets.QComboBox.AdjustToMinimumContentsLengthWithIcon)
        self.partner_box.setMinimumContentsLength(12)
        form.addRow("伙伴", self.partner_box)
        self.combination_rows = []
        for index in range(4):
            row = QtWidgets.QHBoxLayout()
            target, count = QtWidgets.QComboBox(), QtWidgets.QSpinBox()
            target.setSizeAdjustPolicy(QtWidgets.QComboBox.AdjustToMinimumContentsLengthWithIcon)
            target.setMinimumContentsLength(12)
            count.setRange(0 if index else 1, 8)
            count.setValue(0 if index else 8)
            count.setSuffix(" 份")
            row.addWidget(target, 1)
            row.addWidget(count)
            form.addRow(f"组合 {index + 1}", row)
            self.combination_rows.append((target, count))
        self.target_box, self.copies = self.combination_rows[0]
        self.quota = QtWidgets.QLabel()
        self.quota.setWordWrap(True)
        form.addRow("穿戴额度", self.quota)
        self.release = QtWidgets.QCheckBox("允许从其他伙伴腾出所选星神的穿戴额度")
        form.addRow(self.release)
        root.addLayout(form)
        self.table = QtWidgets.QTableWidget(8, 3)
        self.table.setHorizontalHeaderLabels(["槽位", "当前穿戴", "预览方案"])
        self.table.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        self.table.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        self.table.verticalHeader().hide()
        self.table.horizontalHeader().setSectionResizeMode(0, QtWidgets.QHeaderView.ResizeToContents)
        self.table.horizontalHeader().setSectionResizeMode(1, QtWidgets.QHeaderView.Stretch)
        self.table.horizontalHeader().setSectionResizeMode(2, QtWidgets.QHeaderView.Stretch)
        self.table.setMinimumHeight(220)
        root.addWidget(self.table, 1)
        self.affected = QtWidgets.QLabel()
        self.affected.setWordWrap(True)
        root.addWidget(self.affected)
        self.status = QtWidgets.QLabel("正在读取当前角色")
        self.status.setWordWrap(True)
        root.addWidget(self.status)
        restore_line = QtWidgets.QHBoxLayout()
        self.receipt_box = QtWidgets.QComboBox()
        self.receipt_box.setSizeAdjustPolicy(QtWidgets.QComboBox.AdjustToMinimumContentsLengthWithIcon)
        self.receipt_box.setMinimumContentsLength(12)
        restore_line.addWidget(self.receipt_box, 1)
        self.restore_button = QtWidgets.QPushButton("恢复原方案")
        self.restore_button.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_ArrowBack))
        self.restore_button.clicked.connect(self.restore_selected)
        restore_line.addWidget(self.restore_button)
        root.addLayout(restore_line)
        actions = QtWidgets.QHBoxLayout()
        self.preview_button = QtWidgets.QPushButton("预览")
        self.preview_button.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_FileDialogContentsView))
        self.preview_button.clicked.connect(self.preview)
        actions.addWidget(self.preview_button)
        self.apply_button = QtWidgets.QPushButton("执行穿戴")
        self.apply_button.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_DialogApplyButton))
        self.apply_button.clicked.connect(self.apply_plan)
        actions.addWidget(self.apply_button)
        actions.addStretch()
        self.close_button = QtWidgets.QPushButton("关闭")
        self.close_button.clicked.connect(self.reject)
        actions.addWidget(self.close_button)
        root.addLayout(actions)
        self.partner_box.currentIndexChanged.connect(self.changed)
        for target, count in self.combination_rows:
            target.currentIndexChanged.connect(self.target_changed)
            count.valueChanged.connect(self.target_changed)
        self.release.toggled.connect(self.changed)
        self.receipt_box.currentIndexChanged.connect(self.controls)
        self.controls()
        QtCore.QTimer.singleShot(0, lambda: self.start("read"))

    def live(self):
        return (not self._cancelled and self.bot.cli is self.client
                and self.client.sock is self.socket and self.bot.role == self.role)

    def controls(self, *_):
        busy = self._catalog_worker is not None
        controls = [self.partner_box, self.release, self.receipt_box, self.read_button]
        controls += [control for row in self.combination_rows for control in row]
        for control in controls:
            control.setEnabled(not busy)
        self.preview_button.setEnabled(not busy and self.snapshot is not None and self.live())
        self.apply_button.setEnabled(not busy and self.plan is not None and self.live())
        self.restore_button.setEnabled(not busy and bool(self.receipt_box.currentData()) and self.live())

    def fish_name(self, fish):
        return self.native["fish"].get(str(fish), {}).get("name", "未穿戴" if not fish else "未知星神")

    def target_changed(self, *_):
        if self.snapshot:
            labels = []
            for target, count in self.combination_rows:
                if not count.value():
                    continue
                ident = target.currentData()
                row = next((row for row in self.snapshot["library"]["list"] if row["fish_id"] == ident), None)
                if row:
                    capacity = self.native["stars"][str(ident)][str(row["star"])]["capacity"]
                    labels.append(f"{self.fish_name(ident)} {row['wear_num']}/{capacity if capacity else '不限'}人")
            self.quota.setText("；".join(labels))
        self.changed()

    def changed(self, *_):
        self.plan = None
        self.affected.clear()
        if self.snapshot:
            current = E.equipment(self.snapshot["equipment"], self.client.codec)
            pid = self.partner_box.currentData()
            own = current.get(pid, {}).get("fishing_list", {})
            partner = next((row for row in self.snapshot["partners"] if row["partner_id"] == pid), None)
            for index in range(8):
                slot = index + 1
                unlocked = partner and partner["star"] >= self.native["slots"][str(slot)]
                for column, text in enumerate((str(slot), self.fish_name(own.get(slot, 0)),
                                               "" if unlocked else "未解锁")):
                    self.table.setItem(index, column, QtWidgets.QTableWidgetItem(text))
        self.controls()

    def show_snapshot(self, value):
        self.snapshot, self.plan = deepcopy(value), None
        old_partner = self.partner_box.currentData()
        old_targets = [target.currentData() for target, _ in self.combination_rows]
        self.partner_box.blockSignals(True)
        for target, _ in self.combination_rows:
            target.blockSignals(True)
        self.partner_box.clear()
        for row in value["partners"]:
            self.partner_box.addItem(f"{row['name']}  {row['star']}星  战力{row['power']:,}", row["partner_id"])
        index = self.partner_box.findData(old_partner)
        self.partner_box.setCurrentIndex(max(0, index))
        for target, old_target in zip((row[0] for row in self.combination_rows), old_targets):
            target.clear()
            for row in value["library"]["list"]:
                target.addItem(f"{self.fish_name(row['fish_id'])}  {row['star']}星", row["fish_id"])
            index = target.findData(old_target if old_target is not None else 38)
            target.setCurrentIndex(max(0, index))
        self.partner_box.blockSignals(False)
        for target, _ in self.combination_rows:
            target.blockSignals(False)
        self.receipt_box.clear()
        names = {"pending": "待恢复", "restoring": "恢复中断", "applied": "已穿戴"}
        for row in reversed(value["receipts"]):
            if row["status"] != "restored":
                summary = " + ".join(f"{self.fish_name(ident)} ×{count}"
                                     for ident, count in row["combination"])
                self.receipt_box.addItem(f"{summary}  {names.get(row['status'], row['status'])}", row["file"])
        self.target_changed()

    def preview(self):
        if self._catalog_worker is not None or not self.live() or self.snapshot is None:
            return
        try:
            combination = [[target.currentData(), count.value()] for target, count in self.combination_rows
                           if count.value()]
            self.plan = E.make_combo_plan(self.snapshot, self.partner_box.currentData(), combination,
                                          self.release.isChecked(), self.native, self.client.codec)
            layout = dict(self.plan["layout"])
            for index in range(8):
                self.table.setItem(index, 2, QtWidgets.QTableWidgetItem(self.fish_name(layout.get(index + 1, 0))))
            names = {row["partner_id"]: row["name"] for row in self.snapshot["partners"]}
            displaced = self.plan["displaced"]
            temporary = self.plan["temporary"]
            labels = []
            for pid, slot in displaced:
                suffix = "（完成后回穿）" if [pid, slot] in temporary else "（卸下）"
                labels.append(f"{names.get(pid, '伙伴')} 第{slot}格{suffix}")
            self.affected.setText("腾出额度：" + "、".join(labels)
                                  if labels else "其他伙伴穿戴不变")
            self.status.setText("预览：" + " + ".join(
                f"{self.fish_name(ident)} ×{count}" for ident, count in combination))
        except Exception as error:
            self.plan = None
            self.status.setText(str(error))
        self.controls()

    def apply_plan(self):
        if self.plan is None or self._catalog_worker is not None or not self.live():
            return
        plan = deepcopy(self.plan)
        text = (self.partner_box.currentText() + "\n" + " + ".join(
                f"{self.fish_name(ident)} ×{count}" for ident, count in plan["combination"])
                + "\n" + self.affected.text())
        answer = QtWidgets.QMessageBox.question(self, "确认星神穿戴", text,
                 QtWidgets.QMessageBox.Yes | QtWidgets.QMessageBox.No, QtWidgets.QMessageBox.No)
        if answer == QtWidgets.QMessageBox.Yes and self.plan == plan and self.live():
            self.start("apply", plan)

    def restore_selected(self):
        filename = self.receipt_box.currentData()
        if not filename or self._catalog_worker is not None:
            return
        answer = QtWidgets.QMessageBox.question(self, "确认恢复原方案",
                 self.receipt_box.currentText()
                 + "\n将恢复该记录涉及的槽位；如果你曾在其他地方修改这些槽位，请先取消。",
                 QtWidgets.QMessageBox.Yes | QtWidgets.QMessageBox.No,
                 QtWidgets.QMessageBox.No)
        if answer == QtWidgets.QMessageBox.Yes and filename == self.receipt_box.currentData() and self.live():
            self.start("restore", filename)

    def start(self, action, argument=None):
        if self._catalog_worker is not None or not self.live():
            return
        owner = self._owner()
        if owner is None or getattr(owner, "_settings_dialog", None) is not self:
            return
        worker = EquipmentWorker(self.bot, action, argument, self)
        self._catalog_worker = worker
        self.plan = None
        worker.finished.connect(self.finished_operation)
        worker.progress.connect(self.progress_operation)
        self.status.setText({"read": "正在读取当前穿戴", "apply": "正在穿戴并复查", "restore": "正在恢复原方案"}[action])
        self.controls()
        worker.start()

    def progress_operation(self, message):
        worker = self.sender()
        if worker is self._catalog_worker and self.live():
            prefix = "恢复原方案" if worker.action == "restore" else "穿戴"
            self.status.setText(prefix + "：" + message)

    def finished_operation(self):
        worker = self.sender()
        if worker is not self._catalog_worker:
            return
        if self.live() and not worker.cancelled:
            if worker.output is not None:
                self.show_snapshot(worker.output["snapshot"])
                self.status.setText(worker.output["detail"])
            else:
                self.snapshot, self.plan = None, None
                self.status.setText(worker.error or "操作未确认，未重发")
        self._catalog_worker = None
        worker.deleteLater()
        self.controls()
        if self._cancelled:
            super().reject()

    def reject(self):
        worker = self._catalog_worker
        if worker is not None:
            worker.stop()
        super().reject()

    def result_params(self):
        return {}
