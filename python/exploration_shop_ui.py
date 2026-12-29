"""Native-name merchant view hosted by the existing modal settings owner."""

from copy import deepcopy
from PyQt5 import QtCore, QtWidgets


class MerchantWorker(QtCore.QThread):
    failed = QtCore.pyqtSignal(str)

    def __init__(self, bot, parent, snapshot=None, target=None):
        super().__init__(parent)
        self.bot, self.client = bot, bot.cli
        self.role = deepcopy(bot.role)
        self.snapshot, self.target = deepcopy(snapshot), deepcopy(target)
        self.output = None

    def run(self):
        from task_feature import make_r
        from exploration_shop import ShopSession, buy
        try:
            if self.bot.cli is not self.client or self.bot.role != self.role:
                raise ValueError("当前角色或连接已变化，请重新查看商店")
            reader = make_r(self.bot)
            if self.target is None:
                self.output = ShopSession(reader, self.isInterruptionRequested).snapshot()
            else:
                self.output = buy(reader, self.snapshot, self.target, self.isInterruptionRequested)
            if self.bot.cli is not self.client or self.bot.role != self.role:
                self.output = None
                raise ValueError("当前角色或连接已变化，未应用商店结果")
        except Exception as error:
            self.failed.emit(str(error) if isinstance(error, (RuntimeError, ValueError)) else type(error).__name__)


class LabyrinthMerchant(QtWidgets.QWidget):
    def __init__(self, text, parent):
        super().__init__(parent)
        self.host, self.original, self.snapshot = parent, str(text or ""), None
        layout = QtWidgets.QVBoxLayout(self)
        layout.setContentsMargins(0, 0, 0, 0)
        self.table = QtWidgets.QTableWidget(0, 4)
        self.table.setHorizontalHeaderLabels(["道具", "数量", "消耗", "状态"])
        self.table.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        self.table.setSelectionMode(QtWidgets.QAbstractItemView.SingleSelection)
        self.table.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        self.table.verticalHeader().hide()
        self.table.horizontalHeader().setSectionResizeMode(QtWidgets.QHeaderView.ResizeToContents)
        self.table.horizontalHeader().setSectionResizeMode(0, QtWidgets.QHeaderView.Stretch)
        self.table.setMinimumHeight(160)
        layout.addWidget(self.table)
        line = QtWidgets.QHBoxLayout()
        self.query_button = QtWidgets.QPushButton("查看神秘商店")
        self.query_button.clicked.connect(lambda: self.host.start_merchant(self))
        line.addWidget(self.query_button)
        self.buy_button = QtWidgets.QPushButton("购买选中商品")
        self.buy_button.clicked.connect(self.purchase)
        line.addWidget(self.buy_button)
        layout.addLayout(line)
        self.error = QtWidgets.QLabel()
        self.error.setWordWrap(True)
        layout.addWidget(self.error)
        self.table.itemSelectionChanged.connect(self.selection_changed)
        self.selection_changed()

    def text(self):
        return self.original

    def setText(self, value):
        self.original = str(value or "")

    def apply_catalog(self, value):
        from frontend_config import item_amount
        from game_data import item_name
        self.snapshot = deepcopy(value)
        self.table.setRowCount(len(value["rows"]))
        for index, row in enumerate(value["rows"]):
            values = (item_name(row["bid"]), format(row["num"], ","),
                      item_amount(row["pay_type"], row["pay_val"]),
                      "已售完" if row["is_buy"] else "可购买" if row["id"] <= 255 else "暂不支持")
            for column, text in enumerate(values):
                item = QtWidgets.QTableWidgetItem(text)
                if column == 0:
                    item.setData(QtCore.Qt.UserRole, deepcopy(row))
                self.table.setItem(index, column, item)
        self.table.resizeRowsToContents()
        self.error.setText("暂无已遇到的商品" if not value["rows"] else "")
        self.selection_changed()

    def selection_changed(self):
        index = self.table.currentRow()
        target = self.table.item(index, 0) if index >= 0 else None
        row = target.data(QtCore.Qt.UserRole) if target is not None else None
        self.buy_button.setEnabled(bool(row and not row["is_buy"] and row["id"] <= 255))

    def purchase(self):
        from frontend_config import item_amount
        if getattr(self.host, "_catalog_worker", None) is not None:
            return
        index = self.table.currentRow()
        item = self.table.item(index, 0) if index >= 0 else None
        target = item.data(QtCore.Qt.UserRole) if item is not None else None
        if not target or target["is_buy"] or self.snapshot is None:
            return
        owner = self.host._owner()
        role = getattr(getattr(owner, "bot", None), "role", {}) or {}
        text = "%s\n获得：%s\n消耗：%s" % (
            role.get("name", "当前角色"), item_amount(target["bid"], target["num"]),
            item_amount(target["pay_type"], target["pay_val"]))
        if QtWidgets.QMessageBox.question(self, "确认购买", text,
                QtWidgets.QMessageBox.Yes | QtWidgets.QMessageBox.No,
                QtWidgets.QMessageBox.No) == QtWidgets.QMessageBox.Yes:
            self.host.start_merchant(self, deepcopy(self.snapshot), deepcopy(target))
