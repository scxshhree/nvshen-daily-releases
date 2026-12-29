"""Manual battle-body refinement dialog."""

from copy import deepcopy
from PyQt5 import QtCore, QtWidgets

from config_dialog import SettingsDialog
import holy_refine as H
from holy_refine_policy import item_state


class RefineWorker(QtCore.QThread):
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
                raise RuntimeError("角色或连接已变化")
            session = H.RefineSession(make_r(self.bot), self.stopped, self.progress.emit)
            if self.action == "partners":
                self.output = session.partners()
            elif self.action == "items":
                self.output = session.equipment(self.argument)
            else:
                self.output = session.execute(**self.argument)
            if self.stopped():
                self.output = None
        except Exception as error:
            self.error = str(error) if isinstance(error, (RuntimeError, ValueError)) else type(error).__name__


class HolyRefineDialog(SettingsDialog):
    def __init__(self, parent):
        super().__init__(parent)
        self.bot, self.client, self.socket = parent.bot, parent.bot.cli, parent.bot.cli.sock
        self.role = deepcopy(parent.bot.role)
        self.native = H.rules()
        self.items, self._catalog_worker, self._cancelled = [], None, False
        self.setWindowTitle("戰體洗練")
        self.resize(640, 500)
        self.setMinimumSize(500, 440)
        root = QtWidgets.QVBoxLayout(self)
        form = QtWidgets.QFormLayout()
        self.partner = QtWidgets.QComboBox()
        self.item = QtWidgets.QComboBox()
        self.targets = [QtWidgets.QComboBox(), QtWidgets.QComboBox()]
        self.limit, self.diamonds = QtWidgets.QSpinBox(), QtWidgets.QSpinBox()
        self.limit.setRange(1, 500)
        self.limit.setValue(36)
        self.limit.setSuffix(" 次")
        self.diamonds.setRange(0, 1000000)
        self.diamonds.setSuffix(" 鑽石")
        self.unlimited = QtWidgets.QCheckBox("鑽石消耗无上限")
        self.unlimited.setToolTip("本次洗練不受鑽石上限和每日鑽石预算限制，仍受洗練次数上限限制")
        self.unlimited.toggled.connect(lambda _: self.controls())
        form.addRow("伙伴", self.partner)
        form.addRow("戰體", self.item)
        form.addRow("目标属性 1", self.targets[0])
        form.addRow("目标属性 2", self.targets[1])
        form.addRow("本次洗練上限", self.limit)
        form.addRow("本次鑽石上限", self.diamonds)
        form.addRow("", self.unlimited)
        root.addLayout(form)
        self.current = QtWidgets.QLabel()
        self.current.setWordWrap(True)
        self.current.setTextInteractionFlags(QtCore.Qt.TextSelectableByMouse)
        root.addWidget(self.current)
        self.cost = QtWidgets.QLabel()
        self.cost.setWordWrap(True)
        root.addWidget(self.cost)
        root.addStretch()
        self.status = QtWidgets.QLabel("正在读取伙伴")
        self.status.setWordWrap(True)
        root.addWidget(self.status)
        buttons = QtWidgets.QHBoxLayout()
        self.read_button = QtWidgets.QPushButton("重新读取")
        self.read_button.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_BrowserReload))
        self.read_button.clicked.connect(self.read_items)
        self.run_button = QtWidgets.QPushButton("开始洗練")
        self.run_button.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_MediaPlay))
        self.run_button.clicked.connect(self.confirm)
        self.stop_button = QtWidgets.QPushButton("停止")
        self.stop_button.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_MediaStop))
        self.stop_button.clicked.connect(self.stop)
        close = QtWidgets.QPushButton("关闭")
        close.clicked.connect(self.reject)
        for button in (self.read_button, self.run_button, self.stop_button, close):
            buttons.addWidget(button)
        root.addLayout(buttons)
        self.partner.currentIndexChanged.connect(self.read_items)
        self.item.currentIndexChanged.connect(self.show_item)
        self.controls()
        QtCore.QTimer.singleShot(0, lambda: self.start("partners"))

    def live(self):
        return (not self._cancelled and self.bot.cli is self.client
                and self.client.sock is self.socket and self.bot.role == self.role)

    def controls(self):
        busy = self._catalog_worker is not None
        for widget in (self.partner, self.item, *self.targets, self.limit, self.diamonds,
                       self.unlimited, self.read_button):
            widget.setEnabled(not busy)
        self.diamonds.setEnabled(not busy and not self.unlimited.isChecked())
        row = self.item.currentData()
        if row:
            self.targets[1].setEnabled(not busy and self.native["items"][str(row["base_id"])]["slots"] > 1)
        self.run_button.setEnabled(not busy and bool(self.item.currentData()) and self.live())
        self.stop_button.setEnabled(busy)

    def start(self, action, argument=None):
        if self._catalog_worker is not None or not self.live():
            return
        owner = self._owner()
        if owner is None or getattr(owner, "_settings_dialog", None) is not self:
            return
        worker = RefineWorker(self.bot, action, argument, self)
        self._catalog_worker = worker
        worker.progress.connect(self.status.setText)
        worker.finished.connect(self.finished_operation)
        self.controls()
        worker.start()

    def stop(self):
        if self._catalog_worker:
            self._catalog_worker.stop()
            self.status.setText("正在停止，等待当前请求结束")

    def read_items(self, *_):
        pid = self.partner.currentData()
        if pid and self._catalog_worker is None:
            self.items = []
            self.item.clear()
            self.status.setText("正在读取戰體")
            self.start("items", pid)

    def show_item(self, *_):
        row = self.item.currentData()
        for box in self.targets:
            box.clear()
        if not row:
            self.current.clear()
            self.cost.clear()
            self.controls()
            return
        info = self.native["items"][str(row["base_id"])]
        state = item_state(row)
        names = self.native["names"]
        maximums = self.native["maximums"][str(info["group"])]
        self.targets[1].addItem("不选择", None)
        for key in maximums:
            for box in self.targets:
                box.addItem(names.get(key, key), int(key))
        self.targets[1].setEnabled(info["slots"] > 1)

        def describe(attributes):
            return "、".join(f"{names.get(str(ident), str(ident))} {value}"
                             for _, (ident, value) in sorted(attributes.items())) or "无"
        self.current.setText(f"已洗練 {state['count']} 次\n已保存：{describe(state['saved'])}"
                             f"\n待保存：{describe(state['pending'])}")
        cost = "、".join(f"{number:,} {'金幣' if ident == 1 else '原力石'}"
                         for ident, number in info["cost"])
        self.cost.setText(f"每次：{cost}；单锁 50 鑽石，双锁 200 鑽石。"
                          "未勾选无上限时，锁定消耗受每日“其他付费操作”预算限制。")
        self.controls()
        self.targets[1].setEnabled(info["slots"] > 1 and self._catalog_worker is None)

    def confirm(self):
        row = self.item.currentData()
        if not row or self._catalog_worker is not None:
            return
        desired = [box.currentData() for box in self.targets if box.currentData() is not None]
        if not desired:
            self.status.setText("请选择目标属性")
            return
        budget = ("鑽石消耗无上限，不受每日鑽石预算限制"
                  if self.unlimited.isChecked() else f"最多消耗 {self.diamonds.value()} 鑽石")
        text = (f"{self.partner.currentText()}\n{self.item.currentText()}\n"
                f"目标：{'、'.join(box.currentText() for box in self.targets if box.currentData() is not None)}\n"
                f"最多洗練 {self.limit.value()} 次；{budget}。")
        answer = QtWidgets.QMessageBox.question(self, "确认戰體洗練", text,
                 QtWidgets.QMessageBox.Yes | QtWidgets.QMessageBox.No, QtWidgets.QMessageBox.No)
        if answer == QtWidgets.QMessageBox.Yes and self.live():
            self.start("execute", {"partner": self.partner.currentData(), "ident": row["id"],
                                   "desired": desired, "original": row, "limit": self.limit.value(),
                                   "diamonds": self.diamonds.value(), "unlimited": self.unlimited.isChecked()})

    def finished_operation(self):
        worker = self.sender()
        if worker is not self._catalog_worker:
            return
        self._catalog_worker = None
        if self.live() and not worker.cancelled:
            if worker.error:
                self.status.setText(worker.error)
            elif worker.action == "partners":
                self.partner.blockSignals(True)
                self.partner.clear()
                for row in worker.output:
                    self.partner.addItem(f"{row['name']}  {row['star']}星", row["partner_id"])
                self.partner.blockSignals(False)
                self.read_items()
            elif worker.action == "items":
                self.items = worker.output
                self.item.blockSignals(True)
                self.item.clear()
                for row in self.items:
                    info = self.native["items"][str(row["base_id"])]
                    if info["slots"] in (1, 2):
                        self.item.addItem(f"{info['name']}  #{row['id']}", row)
                self.item.blockSignals(False)
                self.show_item()
                self.status.setText("已读取戰體" if self.item.count() else "该伙伴没有可洗練的戰體")
            else:
                self.status.setText(worker.output["detail"])
                row = worker.output["item"]
                self.item.setItemData(self.item.currentIndex(), row)
                self.show_item()
        elif not self._cancelled:
            self.status.setText("已停止；请重新读取戰體")
        worker.deleteLater()
        self.controls()
        if self._cancelled:
            super().reject()

    def reject(self):
        self.stop()
        super().reject()

    def result_params(self):
        return {}
