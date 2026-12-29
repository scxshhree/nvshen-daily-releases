"""Read-only per-account batch results, separate from execution and retry paths."""

from copy import deepcopy
from PyQt5 import QtCore, QtWidgets
from session_log import redact


def step_rows(result):
    rows = []
    daily = result.get("daily") or {}
    records = daily.get("tasks") if daily else None
    if records is None:
        records = [dict(row, key=key) for key, row in result.get("taskResults", {}).items()]
    for record in records:
        if not isinstance(record, dict):
            continue
        if "finalization" in record:
            final = record["finalization"]
            if isinstance(final, dict):
                errors = final.get("errors") or []
                rows.append({"name": "日常提交与活跃宝箱", "status": "失败" if errors else "已核对",
                             "issue": bool(errors), "detail": "\n".join(map(str, errors)) or
                             "已领取宝箱：" + "、".join(map(str, final.get("chests", [])))})
            continue
        if not record.get("key") and record.get("phase") != "daily_finalization":
            continue
        name = record.get("name") or ("日常收尾" if record.get("phase") == "daily_finalization" else "")
        if not name:
            from frontend_config import spec_for
            name = spec_for(record.get("key")).get("title", "未识别步骤")
        if record.get("manual"):
            status = "待手动"
        elif record.get("skipped"):
            status = "未执行" if not record.get("ok") else "已跳过"
        elif record.get("ok") is False:
            status = "失败"
        elif record.get("remainingRewards", 0) or record.get("deferred"):
            status = "待领取"
        else:
            status = record.get("status") or ("暂无操作" if record.get("idle") else "已完成")
        detail = str(record.get("detail") or "未提供步骤说明")
        if record.get("remainingRewards", 0):
            detail += "\n仍有 %s 项奖励待领取" % record["remainingRewards"]
        rows.append({"name": name, "status": status, "detail": detail,
                     "issue": status in ("失败", "未执行", "待手动", "待领取")})
    for pending in daily.get("pending") or []:
        progress = "、".join("%s/%s" % (item.get("value", "?"), item.get("target", "?"))
                            for item in pending.get("progress", []))
        detail = progress or ("待领取 %s 项" % pending["remaining"] if pending.get("remaining")
                              else "尚未达成或提交")
        rows.append({"name": pending.get("name") or "日常待办", "status": "待办",
                     "detail": detail, "issue": True})
    # Errors can exist without a per-task reply, for example a failed final read.
    represented = {row["detail"] for row in rows}
    for error in daily.get("errors") or []:
        if str(error) not in represented:
            rows.append({"name": "日常收尾", "status": "失败", "detail": str(error), "issue": True})
    if not rows:
        state = str(result.get("state") or "等待")
        rows.append({"name": "登录与执行状态", "status": state,
                     "detail": str(result.get("detail") or "尚无步骤结果"),
                     "issue": state.startswith("❌")})
    return rows


class MultiResultDialog(QtWidgets.QDialog):
    def __init__(self, parent, label, result, logs=(), secrets=()):
        super().__init__(parent)
        self.setAttribute(QtCore.Qt.WA_DeleteOnClose)
        self.setWindowTitle(label + " · 执行详情")
        self.resize(850, 620)
        self.setMinimumSize(540, 420)
        self.secrets = tuple(secrets)
        self.result = {}
        self.rows = []
        self._logs = []
        layout = QtWidgets.QVBoxLayout(self)
        self.summary = QtWidgets.QLabel()
        self.summary.setTextFormat(QtCore.Qt.PlainText)
        self.summary.setWordWrap(True)
        self.summary.setTextInteractionFlags(QtCore.Qt.TextSelectableByMouse)
        layout.addWidget(self.summary)
        self.tabs = QtWidgets.QTabWidget()
        layout.addWidget(self.tabs, 1)
        page = QtWidgets.QWidget()
        form = QtWidgets.QVBoxLayout(page)
        self.filter = QtWidgets.QComboBox()
        self.filter.addItem("异常与待办", True)
        self.filter.addItem("全部步骤", False)
        self.filter.currentIndexChanged.connect(self._fill)
        form.addWidget(self.filter)
        split = QtWidgets.QSplitter(QtCore.Qt.Vertical)
        self.table = QtWidgets.QTableWidget(0, 3)
        self.table.setHorizontalHeaderLabels(["步骤", "状态", "原因与结果"])
        self.table.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        self.table.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        self.table.setSelectionMode(QtWidgets.QAbstractItemView.SingleSelection)
        self.table.verticalHeader().hide()
        self.table.setColumnWidth(0, 190)
        self.table.setColumnWidth(1, 95)
        self.table.horizontalHeader().setStretchLastSection(True)
        self.table.itemSelectionChanged.connect(self._select)
        split.addWidget(self.table)
        self.detail = QtWidgets.QPlainTextEdit()
        self.detail.setReadOnly(True)
        split.addWidget(self.detail)
        split.setSizes([300, 120])
        form.addWidget(split, 1)
        self.tabs.addTab(page, "步骤明细")
        self.log_view = QtWidgets.QPlainTextEdit()
        self.log_view.setReadOnly(True)
        self.log_view.document().setMaximumBlockCount(2000)
        self.tabs.addTab(self.log_view, "账号日志")
        buttons = QtWidgets.QDialogButtonBox(QtWidgets.QDialogButtonBox.Close)
        copy = buttons.addButton("复制详情", QtWidgets.QDialogButtonBox.ActionRole)
        copy.clicked.connect(lambda: QtWidgets.QApplication.clipboard().setText(self.report_text()))
        buttons.rejected.connect(self.close)
        layout.addWidget(buttons)
        self.set_result(result)
        if not any(row["issue"] for row in self.rows):
            self.filter.setCurrentIndex(1)
        self.set_logs(logs)

    def clean(self, value):
        return redact(value, self.secrets)

    def set_result(self, result):
        self.result = deepcopy(result)
        self.rows = [{key: self.clean(value) if isinstance(value, str) else value
                      for key, value in row.items()} for row in step_rows(self.result)]
        state, detail = self.result.get("state", "等待"), self.result.get("detail", "")
        self.summary.setText(self.clean(str(state) + ("\n" + str(detail) if detail else "")))
        self._fill()

    def _fill(self):
        self.table.setRowCount(0)
        for row in self.rows:
            if self.filter.currentData() and not row["issue"]:
                continue
            index = self.table.rowCount()
            self.table.insertRow(index)
            for column, key in enumerate(("name", "status", "detail")):
                item = QtWidgets.QTableWidgetItem(row[key])
                item.setToolTip(row[key])
                self.table.setItem(index, column, item)
        if self.table.rowCount():
            self.table.selectRow(0)
        else:
            self.detail.setPlainText("暂无异常或待办")

    def _select(self):
        row = self.table.currentRow()
        if row >= 0 and self.table.item(row, 2):
            self.detail.setPlainText("%s\n%s\n\n%s" % tuple(
                self.table.item(row, col).text() for col in range(3)))

    def set_logs(self, logs):
        self._logs = [self.clean(line) for line in logs]
        self.log_view.setPlainText("\n".join(self._logs))

    def append_log(self, line):
        line = self.clean(line)
        self._logs = (self._logs + [line])[-2000:]
        self.log_view.appendPlainText(line)

    def report_text(self):
        return self.clean(self.windowTitle() + "\n" + self.summary.text() + "\n\n" + "\n\n".join(
            "%s · %s\n%s" % (row["name"], row["status"], row["detail"]) for row in self.rows)
            + "\n\n账号日志\n" + "\n".join(self._logs))
