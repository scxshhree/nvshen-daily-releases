"""★ 派遣订单选择对话框 —— 让用户自定义「接什么 / 不接什么」。

用户需求（原话）：
> 「派遣里面的自动接任务，改成用户可选项，让用户自定义接什么任务，
>   什么接什么不接，再加一个自动刷新的按钮，和指定任务联动一下，
>   自动刷新至派遣的体力值清空（或需要花费钻石）就不刷新了」
"""
import os
import sys

sys.stdout.reconfigure(encoding="utf-8") if sys.stdout else None

from PyQt5 import QtCore, QtGui, QtWidgets  # noqa: E402

import dispatch_pick as DP  # noqa: E402
from frontend_config import item_amount


class DispatchPickDialog(QtWidgets.QDialog):
    """勾选要接的派遣订单。

    ★ 三种模式：
        · 全部接（不限制）
        · 只接勾选的（白名单）
        · 勾选的不接（黑名单）
    """

    def __init__(self, parent=None, want=None, block=None, mode="white"):
        super().__init__(parent)
        self.setWindowTitle("派遣订单选择 —— 接什么 / 不接什么")
        self.resize(880, 640)
        self.want = set(int(x) for x in (want or []) if str(x).strip())
        self.block = set(int(x) for x in (block or []) if str(x).strip())
        self.mode = mode or "white"
        self._build()
        self._fill()

    # ------------------------------------------------------------------
    def _build(self):
        v = QtWidgets.QVBoxLayout(self)

        # ---- 顶部：模式 ----
        top = QtWidgets.QHBoxLayout()
        top.addWidget(QtWidgets.QLabel("模式："))
        self.cb_mode = QtWidgets.QComboBox()
        self.cb_mode.addItem("只接勾选的（白名单）", "white")
        self.cb_mode.addItem("勾选的不接（黑名单）", "black")
        self.cb_mode.addItem("全都接（不限制）", "all")
        idx = {"white": 0, "black": 1, "all": 2}.get(self.mode, 0)
        self.cb_mode.setCurrentIndex(idx)
        self.cb_mode.currentIndexChanged.connect(self._on_mode)
        top.addWidget(self.cb_mode)
        top.addStretch(1)

        self.cb_quality = QtWidgets.QComboBox()
        self.cb_quality.addItem("不限品质", 0)
        for q in range(6):
            self.cb_quality.addItem(f"≥ {DP.QUALITY_NAME.get(q, q)}", q)
        top.addWidget(QtWidgets.QLabel("品质："))
        top.addWidget(self.cb_quality)
        v.addLayout(top)

        # ---- 提示 ----
        self.lb_tip = QtWidgets.QLabel("")
        self.lb_tip.setStyleSheet(
            "color:#8b949e;padding:6px;background:#161b22;"
            "border:1px solid #30363d;border-radius:4px;")
        self.lb_tip.setWordWrap(True)
        v.addWidget(self.lb_tip)

        # ---- 搜索 + 快捷按钮 ----
        h = QtWidgets.QHBoxLayout()
        self.ed_search = QtWidgets.QLineEdit()
        self.ed_search.setPlaceholderText("搜索订单名称或品质")
        self.ed_search.textChanged.connect(self._fill)
        h.addWidget(self.ed_search, 2)
        for txt, fn in (("全选", lambda: self._set_all(True)),
                        ("全不选", lambda: self._set_all(False)),
                        ("只选最高品质", self._pick_top),
                        ("反选", self._invert)):
            b = QtWidgets.QPushButton(txt)
            b.clicked.connect(fn)
            h.addWidget(b)
        v.addLayout(h)

        # ---- 表格 ----
        self.tb = QtWidgets.QTableWidget(0, 7)
        self.tb.setHorizontalHeaderLabels(
            ["选", "订单ID", "品质", "名称", "时长", "奖励", "消耗"])
        self.tb.hideColumn(1)
        self.tb.verticalHeader().setVisible(False)
        self.tb.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        self.tb.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        hh = self.tb.horizontalHeader()
        hh.setSectionResizeMode(0, QtWidgets.QHeaderView.Fixed)
        self.tb.setColumnWidth(0, 40)
        self.tb.setColumnWidth(1, 74)
        self.tb.setColumnWidth(2, 60)
        self.tb.setColumnWidth(3, 220)
        self.tb.setColumnWidth(4, 70)
        hh.setStretchLastSection(True)
        v.addWidget(self.tb, 1)

        # ---- 底部 ----
        self.lb_sel = QtWidgets.QLabel("")
        self.lb_sel.setStyleSheet("color:#58a6ff;")
        v.addWidget(self.lb_sel)

        bot = QtWidgets.QHBoxLayout()
        bot.addStretch(1)
        b_ok = QtWidgets.QPushButton("确定")
        b_ok.setProperty("accent", True)
        b_ok.clicked.connect(self.accept)
        b_cancel = QtWidgets.QPushButton("取消")
        b_cancel.clicked.connect(self.reject)
        bot.addWidget(b_ok)
        bot.addWidget(b_cancel)
        v.addLayout(bot)

        self._on_mode()

    # ------------------------------------------------------------------
    def _on_mode(self):
        m = self.cb_mode.currentData()
        if m == "all":
            self.lb_tip.setText(
                "★ 全都接：不看勾选，只按「品质」过滤。"
                "适合「无所谓，刷出什么接什么」。")
            self.tb.setEnabled(False)
        elif m == "white":
            self.lb_tip.setText(
                "★ 白名单：**只接勾选的订单**。"
                "自动刷新会一直刷到出现勾选的订单为止 —— "
                "但情报不足或刷新要花钻石时会自动停。")
            self.tb.setEnabled(True)
        else:
            self.lb_tip.setText(
                "★ 黑名单：勾选的**不接**，其余都接。"
                "适合「不要那几个低级的」。")
            self.tb.setEnabled(True)
        self._update_sel()

    def _fill(self):
        rows = DP.order_rows()
        kw = (self.ed_search.text() or "").strip().lower()
        if kw:
            rows = [r for r in rows
                    if kw in str(r["bid"])
                    or kw in (r["name"] or "").lower()
                    or kw in DP.QUALITY_NAME.get(r["quality"], "")]
        self.tb.setRowCount(0)
        for r in rows:
            i = self.tb.rowCount()
            self.tb.insertRow(i)
            chk = QtWidgets.QTableWidgetItem()
            chk.setFlags(QtCore.Qt.ItemIsUserCheckable
                         | QtCore.Qt.ItemIsEnabled)
            on = (r["bid"] in self.want) or (r["bid"] in self.block)
            chk.setCheckState(QtCore.Qt.Checked if on
                              else QtCore.Qt.Unchecked)
            chk.setData(QtCore.Qt.UserRole, r["bid"])
            self.tb.setItem(i, 0, chk)
            self.tb.setItem(i, 1,
                            QtWidgets.QTableWidgetItem(str(r["bid"])))
            q_it = QtWidgets.QTableWidgetItem(
                DP.QUALITY_NAME.get(r["quality"], str(r["quality"])))
            q_it.setForeground(QtGui.QColor(
                {0: "#888888", 1: "#1e8e3e", 2: "#1a73e8",
                 3: "#a142f4", 4: "#e8710a", 5: "#d93025"}
                .get(r["quality"], "#e6edf3")))
            self.tb.setItem(i, 2, q_it)
            self.tb.setItem(i, 3,
                            QtWidgets.QTableWidgetItem(r["name"]))
            self.tb.setItem(i, 4, QtWidgets.QTableWidgetItem(
                f"{DP.hours_of(r['need_time']):.0f}h"))
            self.tb.setItem(i, 5, QtWidgets.QTableWidgetItem(
                "、".join(item_amount(*pair) for pair in r["award"])))
            self.tb.setItem(i, 6, QtWidgets.QTableWidgetItem(
                "、".join(item_amount(*pair) for pair in r["expend"])))
        self.tb.itemChanged.connect(self._update_sel)
        self._update_sel()

    def _set_all(self, on):
        for i in range(self.tb.rowCount()):
            it = self.tb.item(i, 0)
            if it:
                it.setCheckState(QtCore.Qt.Checked if on
                                 else QtCore.Qt.Unchecked)
        self._update_sel()

    def _invert(self):
        for i in range(self.tb.rowCount()):
            it = self.tb.item(i, 0)
            if it:
                it.setCheckState(
                    QtCore.Qt.Unchecked
                    if it.checkState() == QtCore.Qt.Checked
                    else QtCore.Qt.Checked)
        self._update_sel()

    def _pick_top(self):
        """只勾最高品质那批。"""
        best = -1
        for i in range(self.tb.rowCount()):
            bid = self.tb.item(i, 0).data(QtCore.Qt.UserRole)
            q = (DP.order_table().get(bid) or {}).get("quality", -1)
            best = max(best, q)
        for i in range(self.tb.rowCount()):
            bid = self.tb.item(i, 0).data(QtCore.Qt.UserRole)
            q = (DP.order_table().get(bid) or {}).get("quality", -1)
            self.tb.item(i, 0).setCheckState(
                QtCore.Qt.Checked if q == best else QtCore.Qt.Unchecked)
        self._update_sel()

    def _update_sel(self):
        n = 0
        for i in range(self.tb.rowCount()):
            it = self.tb.item(i, 0)
            if it and it.checkState() == QtCore.Qt.Checked:
                n += 1
        m = self.cb_mode.currentData()
        self.lb_sel.setText(f"已勾选 {n} 个订单（当前模式："
                            f"{self.cb_mode.currentText()}）")

    # ------------------------------------------------------------------
    def result_spec(self):
        """返回 (mode, want_ids, block_ids, quality_min)。"""
        m = self.cb_mode.currentData()
        picked = []
        for i in range(self.tb.rowCount()):
            it = self.tb.item(i, 0)
            if it and it.checkState() == QtCore.Qt.Checked:
                picked.append(it.data(QtCore.Qt.UserRole))
        if m == "all":
            return "all", [], [], self.cb_quality.currentData()
        if m == "white":
            return "white", picked, [], self.cb_quality.currentData()
        return "black", [], picked, self.cb_quality.currentData()
