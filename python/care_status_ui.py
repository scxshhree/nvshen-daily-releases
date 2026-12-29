"""Read-only caretaker status and persisted execution history."""

from datetime import datetime
from PyQt5 import QtCore, QtWidgets

from multi_result_dialog import MultiResultDialog
import run_history as H
from unattended_runtime import account_key
import care_settings as CS
from care_observation import status

KINDS = {"daily": "日常", "maintenance": "挂机与派遣", "goldtouch": "免费点金", "gem": "宝石秘境",
         "interstellar": "星際開拓", "labyrinth": "隕落迷宮"}
STATES = {"done": "等待下轮", "reserved": "执行中或中断待核实",
          "blocked": "暂停待核实", "": "尚未执行"}


def clock(value):
    return datetime.fromtimestamp(value).strftime("%m-%d %H:%M") if value else "-"


class CareStatusDialog(QtWidgets.QDialog):
    def __init__(self, parent):
        super().__init__(parent)
        self.setAttribute(QtCore.Qt.WA_DeleteOnClose)
        self.setWindowTitle("托管状态与执行历史")
        self.resize(1020, 650)
        self.setMinimumSize(540, 420)
        self.details = []
        self.history_worker = None
        self.history_pending = False
        self.archive_pending = False
        self.closing = False
        layout = QtWidgets.QVBoxLayout(self)
        self.tabs = QtWidgets.QTabWidget()
        layout.addWidget(self.tabs)
        self.status = self.table(["账号", "项目", "状态", "上次成功", "下次检查", "原因与资源"])
        self.history = self.table(["时间", "账号", "执行类型", "结果", "详情"])
        self.tabs.addTab(self.status, "托管状态")
        self.tabs.addTab(self.history, "执行历史")
        filters = QtWidgets.QHBoxLayout()
        self.search = QtWidgets.QLineEdit()
        self.search.setPlaceholderText("账号")
        self.date_from = QtWidgets.QLineEdit()
        self.date_from.setPlaceholderText("开始日期 YYYY-MM-DD")
        self.date_to = QtWidgets.QLineEdit()
        self.date_to.setPlaceholderText("结束日期 YYYY-MM-DD")
        self.issues = QtWidgets.QCheckBox("仅异常")
        self.previous = QtWidgets.QToolButton()
        self.previous.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_ArrowBack))
        self.previous.setToolTip("上一页")
        self.next_page = QtWidgets.QToolButton()
        self.next_page.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_ArrowForward))
        self.next_page.setToolTip("下一页")
        self.page_number = QtWidgets.QLabel()
        self.offset = 0
        for widget in (self.search, self.date_from, self.date_to, self.issues,
                       self.previous, self.page_number, self.next_page):
            filters.addWidget(widget)
        layout.addLayout(filters)
        self.search.returnPressed.connect(self.reset_filter)
        self.date_from.returnPressed.connect(self.reset_filter)
        self.date_to.returnPressed.connect(self.reset_filter)
        self.issues.toggled.connect(self.reset_filter)
        self.previous.clicked.connect(lambda: self.change_page(-1))
        self.next_page.clicked.connect(lambda: self.change_page(1))
        self.history.cellDoubleClicked.connect(self.open_history)
        self.status.cellDoubleClicked.connect(self.show_status)
        buttons = QtWidgets.QDialogButtonBox(QtWidgets.QDialogButtonBox.Close)
        refresh = buttons.addButton("刷新", QtWidgets.QDialogButtonBox.ActionRole)
        refresh.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_BrowserReload))
        refresh.clicked.connect(self.refresh)
        self.query_button = buttons.addButton("查询选中项", QtWidgets.QDialogButtonBox.ActionRole)
        self.query_button.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_FileDialogContentsView))
        self.query_button.clicked.connect(self.query_selected)
        self.archive_button = buttons.addButton("归档30天前历史", QtWidgets.QDialogButtonBox.ActionRole)
        self.archive_button.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_DriveHDIcon))
        self.archive_button.clicked.connect(self.archive)
        buttons.rejected.connect(self.close)
        layout.addWidget(buttons)
        self.refresh()

    def reset_filter(self):
        self.offset = 0
        self.refresh()

    def change_page(self, delta):
        self.offset = max(0, self.offset + delta * 50)
        self.refresh()

    def archive(self):
        self.archive_pending = True
        self.refresh()

    def query_selected(self):
        item = self.status.item(self.status.currentRow(), 0)
        if item is not None:
            data = item.data(QtCore.Qt.UserRole)
            self.parent()._reconcile_care(data["account"], data["kind"])

    def table(self, titles):
        table = QtWidgets.QTableWidget(0, len(titles))
        table.setHorizontalHeaderLabels(titles)
        table.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        table.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        table.verticalHeader().hide()
        table.horizontalHeader().setStretchLastSection(True)
        return table

    def add(self, table, cells, data=None):
        row = table.rowCount()
        table.insertRow(row)
        for column, value in enumerate(cells):
            item = QtWidgets.QTableWidgetItem(str(value))
            item.setToolTip(str(value))
            if column == 0:
                item.setData(QtCore.Qt.UserRole, data)
            table.setItem(row, column, item)

    def refresh(self):
        from account_dialog import load_accounts
        self.status.setRowCount(0)
        state = getattr(self.parent(), "_care_state", None)
        value = state.value if state is not None else {"roles": {}}
        try:
            settings = CS.load_settings(getattr(self.parent(), "params", {}))
        except (ValueError, OSError):
            settings = CS.defaults()
        try:
            accounts = load_accounts()
        except Exception:
            accounts = []
        for account in accounts:
            try:
                row = value["roles"].get(account_key(account), {})
            except ValueError:
                continue
            label = (account.get("primary_role") or {}).get("name") or account["account"]
            profile = CS.for_account(settings, account)
            for kind, title in KINDS.items():
                reason = row.get(kind + "_reason", "")
                if kind == "daily":
                    if row.get("daily_retry"):
                        reason += "\n等待分项补做：" + "、".join(self.task_name(key) for key in row["daily_retry"])
                    reason += "".join("\n%s：%s" % (self.task_name(key), text)
                                      for key, text in row.get("daily_blocked", {}).items())
                    if row.get("daily_finalization_blocked"):
                        reason += "\n日常收尾待核实，未重复提交"
                if kind == "maintenance":
                    if (row.get("maintenance_state") in ("blocked", "reserved")
                            and not row.get("maintenance_reason") and row.get("daily_reason")):
                        reason += "\n关联日常记录：" + row["daily_reason"]
                    reason += "\n情报：%s；已记录钻刷：%s钻（%s）" % (
                        row.get("energy", "未查询"), row.get("spent", 0), row.get("spend_day", "-"))
                    reason += "\n钻刷：%s；%s，保留%s钻" % (
                        "开启" if profile["dispatch"]["diamond_refresh"] else "关闭",
                        "消费不限额" if profile["dispatch"]["unlimited"] else
                        "每轮上限%s钻，每日上限%s钻" % (
                            profile["dispatch"]["cycle_gold"], profile["dispatch"]["day_gold"]),
                        profile["spending"]["reserve"])
                    try:
                        import time
                        from spending import BudgetGate
                        gate = BudgetGate(account["account"], account["channel"], account["primary_role"],
                                          lambda: int(time.time()))
                        if gate.path.exists():
                            totals = gate.dispatch_summary()
                            reason += ("\n派遣统计（新记录起）：确认领取%s单，配置钻石奖励%s，"
                                       "确认刷单支出%s；待核实奖励%s笔、保守计费%s钻、待核实扣款%s笔"
                                       % (totals["orders"], totals["reward"], totals["spent"],
                                          totals["uncertain"], totals["accounted"], totals["pending"]))
                            reason += ("\n预计奖励%s钻（含进行中%s单）- 已确认支出%s钻 - 保守记账%s钻"
                                       " = 预计净收益%+d钻；历史可能不完整" % (
                                           totals["expected"], totals["assigned"], totals["spent"],
                                           totals["accounted"],
                                           totals["expected"] - totals["spent"] - totals["accounted"]))
                    except Exception:
                        reason += "\n派遣统计读取失败"
                    snapshot = row.get("maintenance_snapshot") or {}
                    reason += "\n待领情报：%s；最早订单完成：%s" % (
                        snapshot.get("pending_energy", "未查询"), clock(snapshot.get("next_order_at")))
                if kind == "gem":
                    snapshot = row.get("gem_snapshot") or {}
                    hole = snapshot.get("occupy_hole_id", 0)
                    tier = "高级" if hole == 1 else "中级" if 2 <= hole <= 4 else "低级" if hole else "未占领"
                    reason += "\n占领：%s；到期：%s；剩余次数：%s" % (
                        tier if snapshot else "未查询", clock(snapshot.get("end_time")),
                        snapshot.get("rob_cnt", 0) + snapshot.get("rob_free_cnt", 0) if snapshot else "未查询")
                reason += "\n数据查询于：" + clock(row.get(kind + "_observed_at"))
                if row.get("reconcile_reason"):
                    reason += "\n上次核查：" + row["reconcile_reason"]
                next_at = row.get("next_at" if kind == "maintenance" else kind + "_next_at", 0)
                plan = getattr(self.parent(), "_care_plan", None)
                active = (plan is not None and plan["kind"] == kind and
                          any(account_key(item) == account_key(account) for item in plan["accounts"]))
                shown = status(row, kind, profile, account.get("enabled") is True,
                               value.get("enabled", False), active)
                self.add(self.status, [label, title, shown, clock(row.get(kind + "_success_at")),
                                      clock(next_at) if shown != "已关闭" else "-", reason],
                         {"account": account, "kind": kind, "reason": reason})
        self.load_history()

    def load_history(self):
        if self.history_worker is not None:
            self.history_pending = True
            return
        if self.closing:
            return
        options = dict(limit=51, offset=self.offset, label=self.search.text().strip(),
                       date_from=self.date_from.text().strip(), date_to=self.date_to.text().strip(),
                       issues_only=self.issues.isChecked())
        for date in (options["date_from"], options["date_to"]):
            if date:
                try:
                    if datetime.strptime(date, "%Y-%m-%d").strftime("%Y-%m-%d") != date:
                        raise ValueError()
                except ValueError:
                    self.page_number.setText("日期无效")
                    return
        self.history_worker = H.HistoryWorker(options, self.archive_pending, self)
        self.archive_pending = False
        self.archive_button.setEnabled(False)
        self.history_worker.finished.connect(self.history_finished)
        self.history_worker.start()

    def history_finished(self):
        worker, self.history_worker = self.history_worker, None
        if self.closing:
            worker.deleteLater()
            self.close()
            return
        if worker.archive:
            self.parent().log("[历史] 已压缩归档%s条，完整明细仍保留" % worker.count)
        self.archive_button.setEnabled(True)
        if worker.error:
            self.page_number.setText("历史读取失败")
            worker.deleteLater()
            return
        if self.history_pending:
            self.history_pending = False
            worker.deleteLater()
            self.load_history()
            return
        records = worker.rows
        self.history.setRowCount(0)
        self.previous.setEnabled(self.offset > 0)
        self.next_page.setEnabled(len(records) > 50)
        self.page_number.setText(str(self.offset // 50 + 1))
        for path, record in records[:50]:
            try:
                timestamp = datetime.fromisoformat(record["at"]).strftime("%m-%d %H:%M:%S")
            except ValueError:
                timestamp = record["at"]
            self.add(self.history, [timestamp, record["label"], KINDS.get(record["kind"], record["kind"]),
                                   record["result"].get("state", ""), record["result"].get("detail", "")],
                     str(path))
        for table in (self.status, self.history):
            for col in range(table.columnCount() - 1):
                table.setColumnWidth(col, 130 if col else 150)
        worker.deleteLater()

    def closeEvent(self, event):
        self.closing = True
        if self.history_worker is not None:
            self.history_worker.requestInterruption()
            event.ignore()
            return
        super().closeEvent(event)

    def task_name(self, key):
        from frontend_config import spec_for
        return spec_for(key).get("title", "未识别项目")

    def show_status(self, row, column):
        item = self.status.item(row, 0)
        if item is not None:
            dialog = MultiResultDialog(self, item.text(), {
                "state": self.status.item(row, 2).text(), "detail": item.data(QtCore.Qt.UserRole)["reason"]})
            self.details.append(dialog)
            dialog.finished.connect(lambda _: self.details.remove(dialog) if dialog in self.details else None)
            dialog.show()

    def open_history(self, row, column):
        try:
            record = H.read_record(self.history.item(row, 0).data(QtCore.Qt.UserRole))
            dialog = MultiResultDialog(self, record["label"], record["result"], record["logs"])
            self.details.append(dialog)
            dialog.finished.connect(lambda _: self.details.remove(dialog) if dialog in self.details else None)
            dialog.show()
        except (OSError, ValueError) as error:
            QtWidgets.QMessageBox.warning(self, "历史记录", str(error))
