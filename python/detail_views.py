#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★ 二级界面（下钻详情）—— 从仪表盘点进去看细节。

## 为什么

用户原话：
> 「你可以深度抄袭雷小伊，我见他那个挺完善了，**二级界面之类的**，多学习一下前辈好吧」

参考工具（雷小伊）的二级界面：
- 主界面 → 点「账号管理」→ **账号管理对话框**（列表 + 增删改 + 批量）
- 主界面 → 点「日常设置」→ **设置对话框**（左侧任务列表 + 右侧参数）
- 主界面 → 点「配置对战方案」→ **阵容对话框**
- 主界面 → 点「精灵背包」→ **背包列表**

⇒ **共性**：一级界面给「概览」，二级界面给「完整列表 + 操作」。

## 我做的下钻

| 一级（仪表盘） | 二级（点进去） |
|---|---|
| 资源卡片 | **资源详情**（全部 42 个字段 + 搜索 + 复制）|
| 活动周期行 | **该周期的活动列表**（含剩余时间 / 可领标记 / 一键领）|
| 任务分类行 | **该分类的任务列表**（勾选 / 说明 / 双击改参数）|
| 角色卡 | **角色详情**（等级/战力/服务器/渠道/资源快照）|
| 布阵状态 | **战前布阵**（已有大窗口，9 宫格）|

## 设计

统一的 `DetailDialog` 基类：
- 标题 + 副标题（面包屑式：`首页 › 资源 › 钻石`）
- 工具栏（搜索框 + 操作按钮）
- 内容区（表格/列表/自定义 widget）
- 底部状态栏
- **支持再下钻**（三级）—— `DetailDialog.push()` 打开新的

⇒ 这样「二级界面」是**可扩展的框架**，不是硬编几个窗口。
"""
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")
except Exception:
    pass

from PyQt5 import QtCore, QtGui, QtWidgets  # noqa: E402
from frontend_config import task_description

try:
    import theme as TH
except Exception:
    TH = None


def _c(k, d="#e6edf3"):
    return (TH.C.get(k, d) if TH else d)


# ======================================================================
class DetailDialog(QtWidgets.QDialog):
    """★ 二级界面基类 —— 面包屑 + 工具栏 + 内容区 + 状态栏。

    子类实现 `build_body()`（返回内容 widget）与 `refresh()`。
    """

    def __init__(self, parent, title, subtitle="", crumbs=None,
                 width=880, height=600):
        super().__init__(parent)
        self.setWindowTitle(title)
        self.resize(width, height)
        self.crumbs = list(crumbs or [])
        self._child = None
        self._detail_busy = False
        self._detail_closing = False
        self._detail_controls = []
        self.last_result = None

        root = QtWidgets.QVBoxLayout(self)
        root.setContentsMargins(10, 10, 10, 10)
        root.setSpacing(7)

        # ---- 面包屑（首页 › 资源 › 钻石）----
        self.crumb_header = QtWidgets.QWidget()
        hb = QtWidgets.QHBoxLayout(self.crumb_header)
        hb.setContentsMargins(0, 0, 0, 0)
        hb.setSpacing(4)
        if self.crumbs:
            for i, c in enumerate(self.crumbs):
                lb = QtWidgets.QLabel(str(c))
                lb.setStyleSheet(
                    f"color:{_c('text_dim', '#8b949e')};"
                    f"background:transparent;")
                hb.addWidget(lb)
                if i < len(self.crumbs) - 1:
                    sep = QtWidgets.QLabel("›")
                    sep.setStyleSheet(
                        f"color:{_c('text_mute', '#6e7681')};"
                        f"background:transparent;")
                    hb.addWidget(sep)
        hb.addStretch(1)
        self.lb_title = QtWidgets.QLabel(title)
        f = self.lb_title.font()
        f.setPointSize(12)
        f.setBold(True)
        self.lb_title.setFont(f)
        self.lb_title.setStyleSheet(
            f"color:{_c('accent', '#58a6ff')};background:transparent;")
        hb.addWidget(self.lb_title)
        root.addWidget(self.crumb_header)

        if subtitle:
            lb = QtWidgets.QLabel(subtitle)
            lb.setWordWrap(True)
            lb.setStyleSheet(
                f"color:{_c('text_dim', '#8b949e')};background:transparent;"
                f"font-size:11px;")
            root.addWidget(lb)
            self.lb_sub = lb

        # ---- 工具栏（子类往这里加）----
        self.toolbar = QtWidgets.QHBoxLayout()
        self.toolbar.setSpacing(5)
        root.addLayout(self.toolbar)

        # ---- 内容区 ----
        self.body = QtWidgets.QWidget()
        self.body_lay = QtWidgets.QVBoxLayout(self.body)
        self.body_lay.setContentsMargins(0, 0, 0, 0)
        root.addWidget(self.body, 1)

        # ---- 底部状态 ----
        hf = QtWidgets.QHBoxLayout()
        self.lb_status = QtWidgets.QLabel("")
        self.lb_status.setStyleSheet(
            f"color:{_c('text_dim', '#8b949e')};background:transparent;"
            f"font-size:11px;")
        hf.addWidget(self.lb_status, 1)
        self.btn_stop = QtWidgets.QToolButton()
        self.btn_stop.setFixedSize(26, 26)
        self.btn_stop.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_BrowserStop))
        self.btn_stop.setToolTip("停止当前操作")
        self.btn_stop.setEnabled(False)
        self.btn_stop.clicked.connect(self.request_stop_work)
        hf.addWidget(self.btn_stop)
        b = QtWidgets.QPushButton("关闭")
        self.btn_close = b
        b.clicked.connect(self.close)
        hf.addWidget(b)
        root.addLayout(hf)

    # ------------------------------------------------------------
    def add_tool(self, w):
        self.toolbar.addWidget(w)
        return w

    def add_stretch(self):
        self.toolbar.addStretch(1)

    def set_status(self, s, color=None):
        self.lb_status.setText(s)
        if color:
            self.lb_status.setStyleSheet(
                f"color:{color};background:transparent;font-size:11px;")

    def make_table(self, headers, widths=None):
        tb = QtWidgets.QTableWidget(0, len(headers))
        tb.setHorizontalHeaderLabels(headers)
        tb.horizontalHeader().setStretchLastSection(True)
        tb.verticalHeader().setVisible(False)
        tb.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        tb.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        tb.setAlternatingRowColors(True)
        if widths:
            for i, w in enumerate(widths):
                tb.setColumnWidth(i, w)
        return tb

    def push(self, dlg):
        """★ 再下钻（三级）—— 保持引用防被回收。"""
        self._child = dlg
        dlg.setWindowModality(QtCore.Qt.NonModal)
        dlg.show()
        dlg.raise_()
        return dlg

    def bind_source(self, owner):
        self.owner = owner
        getter = getattr(owner, "get_bot", None)
        self._source_bot = getter() if callable(getter) else None
        self._source_identity = tuple((getattr(self._source_bot, "role", {}) or {}).get(key)
                                      for key in ("rid", "srv_id", "name"))

    def source_current(self, bot):
        return (bot is self._source_bot
                and self._source_identity == tuple((getattr(bot, "role", {}) or {}).get(key)
                                                    for key in ("rid", "srv_id", "name")))

    def has_active_work(self):
        return self._detail_busy or bool(self._child and
            getattr(self._child, "has_active_work", lambda: False)())

    def request(self, kind, values=None):
        if self._detail_closing or self.has_active_work():
            return False
        start = getattr(getattr(self, "owner", None), "_start_detail_operation", None)
        if not callable(start):
            self.set_status("未连接到主窗口，未执行操作")
            return False
        return start(self, kind, values)

    def operation_started(self, kind=None):
        self._detail_kind = kind
        self._detail_busy = True
        self.last_result = None
        controls = [self.body]
        controls.extend(self.toolbar.itemAt(i).widget() for i in range(self.toolbar.count())
                        if self.toolbar.itemAt(i).widget() is not None)
        self._detail_controls = [(widget, widget.isEnabled()) for widget in controls]
        for widget, _ in self._detail_controls:
            widget.setEnabled(False)
        self.btn_stop.setEnabled(True)
        self.set_status("操作进行中…")

    def operation_finished(self, result, snapshot):
        self.last_result = result
        self._detail_busy = False
        self.btn_stop.setEnabled(False)
        for widget, enabled in self._detail_controls:
            widget.setEnabled(enabled)
        self._detail_controls = []
        if not self._detail_closing and not getattr(self.owner, "_closing", False):
            if result is not None and result.ok and snapshot is not None:
                self.apply_snapshot(snapshot)
            if result is None or not result.ok:
                confirmed = f"已独立确认 {result.done} 项；" if result and result.done else ""
                self.set_status(confirmed + "操作未完成：" + (result.detail if result else "线程未返回结果"))
            elif self._detail_kind in ("activity_claim", "activity_one_claim"):
                self.set_status(f"独立确认领取 {result.done} 项；" + result.detail, _c("ok"))
        if self._detail_closing:
            QtCore.QTimer.singleShot(0, self.close)

    def request_stop_work(self):
        stop = getattr(getattr(self, "owner", None), "on_stop", None)
        if self._detail_busy and callable(stop):
            stop()
        if self._child is not None:
            child_stop = getattr(self._child, "request_stop_work", None)
            if callable(child_stop):
                child_stop()

    def closeEvent(self, event):
        self._detail_closing = True
        if self.has_active_work():
            self.request_stop_work()
            event.ignore()
            QtCore.QTimer.singleShot(100, self.close)
            return
        if self._child is not None:
            self._child.close()
        super().closeEvent(event)


# ======================================================================
class ResourceDetail(DetailDialog):
    """资源详情（一级：资源卡片 → 二级：全部 42 个字段）。"""

    def __init__(self, parent, res=None, owner=None):
        super().__init__(parent, "资源详情",
                         "当前角色的资源快照",
                         crumbs=["首页", "资源"], width=560, height=620)
        self.res = res or {}
        self.bind_source(owner)

        self.ed = self.add_tool(QtWidgets.QLineEdit())
        self.ed.setPlaceholderText("搜索字段名 / 中文名")
        self.ed.textChanged.connect(self._fill)
        self.add_stretch()
        b = QtWidgets.QPushButton("复制全部")
        b.clicked.connect(self._copy)
        self.add_tool(b)
        self.btn_refresh = QtWidgets.QToolButton()
        self.btn_refresh.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_BrowserReload))
        self.btn_refresh.setToolTip("刷新资源")
        self.btn_refresh.clicked.connect(self.refresh)
        self.add_tool(self.btn_refresh)

        self.tb = self.make_table(["字段", "中文名", "数值"],
                                  [130, 130, 150])
        self.tb.hideColumn(0)
        self.body_lay.addWidget(self.tb)
        self._fill()

    def refresh(self):
        return self.request("resources")

    def apply_snapshot(self, snapshot):
        self.res = dict(snapshot["assets"])
        self._fill()
        self.owner._show_resources(self.res)
        self.set_status(f"已确认 {len(self.res)} 个资源字段", _c("ok"))

    def _fill(self):
        kw = self.ed.text().strip().lower()
        try:
            from task_registry import RESOURCE_FIELDS
            fields = list(RESOURCE_FIELDS)
        except Exception:
            fields = [(k, k) for k in self.res]
        self.tb.setRowCount(0)
        n = 0
        for key, label in fields:
            v = self.res.get(key)
            if v is None:
                continue
            txt = f"{v:,}" if isinstance(v, int) else str(v)
            if kw and kw not in key.lower() and kw not in str(label).lower() \
                    and kw not in txt.lower():
                continue
            r = self.tb.rowCount()
            self.tb.insertRow(r)
            self.tb.setItem(r, 0, QtWidgets.QTableWidgetItem(key))
            self.tb.setItem(r, 1, QtWidgets.QTableWidgetItem(str(label)))
            it = QtWidgets.QTableWidgetItem(txt)
            it.setTextAlignment(QtCore.Qt.AlignRight | QtCore.Qt.AlignVCenter)
            self.tb.setItem(r, 2, it)
            n += 1
        self.set_status(f"显示 {n} / {len(self.res)} 个字段"
                        + (f"（搜索「{kw}」）" if kw else ""))

    def _copy(self):
        try:
            from task_registry import RESOURCE_FIELDS
            lines = []
            for key, label in RESOURCE_FIELDS:
                v = self.res.get(key)
                if v is not None:
                    lines.append(f"{label} = {v}")
            QtWidgets.QApplication.clipboard().setText("\n".join(lines))
            self.set_status(f"已复制 {len(lines)} 行", _c("ok", "#3fb950"))
        except Exception as e:
            self.set_status(f"❌ {e}", _c("err"))


# ======================================================================
class ActivityDetail(DetailDialog):
    """活动详情（一级：周期行 → 二级：该周期的活动列表）。"""

    def __init__(self, parent, kind, kind_cn, acts=None, claimable=None,
                 owner=None):
        super().__init__(
            parent, f"{kind_cn}",
            f"周期分类：{kind_cn}",
            crumbs=["首页", "活动", kind_cn], width=900, height=600)
        self.kind = kind
        self.acts = acts or []
        self.claimable = claimable or {}
        self.bind_source(owner)

        self.ed = self.add_tool(QtWidgets.QLineEdit())
        self.ed.setPlaceholderText("搜索活动名称")
        self.ed.textChanged.connect(self._fill)
        self.add_stretch()
        self.btn_refresh = QtWidgets.QToolButton()
        self.btn_refresh.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_BrowserReload))
        self.btn_refresh.setToolTip("刷新活动")
        self.btn_refresh.clicked.connect(lambda: self.request("activity_group"))
        self.add_tool(self.btn_refresh)
        self.btn_claim = QtWidgets.QPushButton("一键领本组")
        self.btn_claim.setProperty("ok", True)
        self.btn_claim.clicked.connect(self._claim)
        self.add_tool(self.btn_claim)

        self.tb = self.make_table(
            ["活动名", "活动编号", "页面", "剩余", "可领"], [230, 100, 70, 120, 70])
        self.tb.hideColumn(1)
        self.tb.hideColumn(2)
        self.tb.cellDoubleClicked.connect(self._on_dbl)
        self.body_lay.addWidget(self.tb)
        self._fill()

    def _fill(self):
        import time
        kw = self.ed.text().strip().lower()
        self.tb.setRowCount(0)
        n = 0
        for a in self.acts:
            nm = str(a.get("title") or "")
            bid = a.get("bid")
            if kw and kw not in nm.lower() and kw not in str(bid):
                continue
            r = self.tb.rowCount()
            self.tb.insertRow(r)
            can = self.claimable.get(bid)
            it0 = QtWidgets.QTableWidgetItem(("● " if can else "") + nm)
            if can:
                it0.setForeground(QtGui.QColor(_c("ok", "#3fb950")))
            self.tb.setItem(r, 0, it0)
            self.tb.setItem(r, 1, QtWidgets.QTableWidgetItem(str(bid)))
            self.tb.setItem(r, 2, QtWidgets.QTableWidgetItem(
                str(a.get("panel_type") or "")))
            rs = a.get("remain_sec") or 0
            if rs:
                d, rem = divmod(rs, 86400)
                h = rem // 3600
                txt = f"{d}天{h}时" if d else f"{h}时{(rem%3600)//60}分"
            else:
                txt = "常驻" if self.kind == "permanent" else "未提供"
            self.tb.setItem(r, 3, QtWidgets.QTableWidgetItem(txt))
            it4 = QtWidgets.QTableWidgetItem(str(can) if can else "-")
            if can:
                it4.setForeground(QtGui.QColor(_c("ok", "#3fb950")))
            self.tb.setItem(r, 4, it4)
            n += 1
        self.set_status(f"{n} / {len(self.acts)} 个活动"
                        f"　（双击活动名看详情）")

    def _on_dbl(self, row, col):
        """★ 三级：单个活动详情。"""
        bid = self.tb.item(row, 1).text()
        try:
            bid = int(bid)
        except (TypeError, ValueError):
            return
        a = next((x for x in self.acts if x.get("bid") == bid), {})
        self.push(ActivityOneDetail(self, a, self.owner))

    def _claim(self):
        if self.has_active_work() or self._detail_closing:
            return False
        bids = [a.get("bid") for a in self.acts]
        if not bids:
            return
        ans = QtWidgets.QMessageBox.question(
            self, "确认", f"领取「{self.windowTitle()}」里所有可领奖励？",
            QtWidgets.QMessageBox.Yes | QtWidgets.QMessageBox.No)
        if ans != QtWidgets.QMessageBox.Yes:
            return
        return self.request("activity_claim", {"bids": bids})

    def apply_snapshot(self, snapshot):
        self.acts = snapshot["groups"].get(self.kind, [])
        self.claimable = snapshot["claimable"]
        self._fill()
        self.owner.dash.set_activities(snapshot["groups"], snapshot["claimable"])
        self.owner._show_resources(snapshot["assets"])


class ActivityOneDetail(DetailDialog):
    """★ 三级：单个活动详情。"""

    def __init__(self, parent, act, owner=None):
        nm = act.get("title") or "?"
        super().__init__(parent, f"活动详情 —— {nm}",
                         "活动进度与奖励",
                         crumbs=["首页", "活动", "详情"], width=680,
                         height=460)
        self.act = act
        self.info = None
        self.bind_source(owner)
        self.btn_refresh = QtWidgets.QToolButton()
        self.btn_refresh.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_BrowserReload))
        self.btn_refresh.setToolTip("查询档位")
        self.btn_refresh.clicked.connect(self.refresh)
        self.add_tool(self.btn_refresh)
        self.add_stretch()
        self.btn_claim = QtWidgets.QToolButton()
        self.btn_claim.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_DialogApplyButton))
        self.btn_claim.setToolTip("领取本活动可用奖励")
        self.btn_claim.setEnabled(False)
        self.btn_claim.clicked.connect(self._claim)
        self.add_tool(self.btn_claim)

        self.tb = self.make_table(["档位", "条件", "状态", "奖励"], [60, 230, 80, 200])
        self.tb.setTextElideMode(QtCore.Qt.ElideNone)
        self.body_lay.addWidget(self.tb)
        self.set_status("档位尚未查询")

    def resizeEvent(self, event):
        super().resizeEvent(event)
        if hasattr(self, "tb"):
            QtCore.QTimer.singleShot(0, self.tb.resizeRowsToContents)

    def refresh(self):
        return self.request("activity_aims", {"bid": self.act.get("bid")})

    def _can_claim(self):
        if not isinstance(self.info, dict) or self.info.get("route") == "native-readonly":
            return False
        from query_runtime import is_seven_charge
        event = self.info.get("event")
        native = (self.info.get("route") == "seven-charge" and is_seven_charge(self.act, self.info)
                  and is_seven_charge(event, self.info) and type(event.get("camp_id")) is int
                  and event["camp_id"] > 0 and event["camp_id"] == self.act.get("camp_id"))
        regular = (self.info.get("route") != "seven-charge" and self.info.get("finish", 0) > 0
                   and (self.act.get("panel_type") == 16
                        or self.act.get("bid") == 93018 and self.act.get("panel_type") == 102
                        and self.info.get("route") == "festival"))
        return (self.info.get("bid") == self.act.get("bid") and (native or regular)
                and any(row["status"] == 1 for row in self.info["aim_list"]))

    def _claim(self):
        if self.has_active_work() or self._detail_closing or not self._can_claim():
            return False
        ans = QtWidgets.QMessageBox.question(
            self, "确认", f"领取「{self.act.get('title') or '当前活动'}」的可用奖励？",
            QtWidgets.QMessageBox.Yes | QtWidgets.QMessageBox.No)
        if ans != QtWidgets.QMessageBox.Yes:
            return False
        values = {"bid": self.act.get("bid")}
        if self.info.get("route") == "festival":
            values["camp_id"] = self.info["camp_id"]
        elif self.info.get("route") == "seven-charge":
            values["camp_id"] = self.info["event"]["camp_id"]
        return self.request("activity_one_claim", values)

    def operation_started(self, kind=None):
        self.info = None
        super().operation_started(kind)

    def operation_finished(self, result, snapshot):
        super().operation_finished(result, snapshot)
        self.btn_claim.setEnabled(self._can_claim() and not self._detail_closing)

    def apply_snapshot(self, snapshot):
        if "aims" in snapshot:
            overview = snapshot["dashboard"]
            parent = self.parentWidget()
            if isinstance(parent, ActivityDetail):
                parent.apply_snapshot(overview)
            else:
                self.owner.dash.set_activities(overview["groups"], overview["claimable"])
                self.owner._show_resources(overview["assets"])
            snapshot = snapshot["aims"]
        self.info = snapshot
        monitor = getattr(self.owner, "_activity_discovery", None)
        if monitor is not None:
            monitor.remember_detail(self.act, snapshot)
        names = snapshot.get("itemNames", {})
        self.tb.setRowCount(0)
        if snapshot.get("route") == "native-readonly":
            state = snapshot["nativeState"]
            if snapshot["nativeKind"] == "elite":
                self.tb.setHorizontalHeaderLabels(["项目", "状态", "数值", "备注"])
                rows = [
                    ("招募", "当前累计", state["times"], ""),
                    ("免费招募", "可用" if state["free_time"] == 0 else "冷却中", "",
                     "待选择伙伴" if state["lucky_bid"] == 0 else ""),
                    ("星願夥伴", "未选择" if state["lucky_bid"] == 0 else "已选择",
                     state["lucky_bid"] or "", ""),
                    ("鑽石招募", "今日已用", state["gold_times"], "")]
                text = "精英招募状态已确认；" + (
                    "待选择星願夥伴" if state["lucky_bid"] == 0 else "未执行招募")
            else:
                self.tb.setHorizontalHeaderLabels(["商品", "消耗", "剩余", "获得"])
                rows = [(row["exchange_id"],
                         "%s × %s" % (names.get(row["src_bid"], "道具 %s" % row["src_bid"]),
                                      row["src_num"]),
                         row["limit"] - row["cnt"] if row["limit"] else "不限",
                         "%s × %s" % (names.get(row["target_bid"], "道具 %s" % row["target_bid"]),
                                      row["target_num"]))
                        for row in state["exchange_list"]]
                text = f"已确认 {len(rows)} 项兑换商品；未兑换"
            for values in rows:
                index = self.tb.rowCount()
                self.tb.insertRow(index)
                for column, value in enumerate(values):
                    item = QtWidgets.QTableWidgetItem(str(value))
                    item.setToolTip(str(value))
                    self.tb.setItem(index, column, item)
            self.btn_claim.setEnabled(False)
            self.set_status(text)
            return
        self.tb.setHorizontalHeaderLabels(["档位", "条件", "状态", "奖励"])
        native_charge = (self.act.get("bid") == snapshot.get("bid") == 991036
                         and self.act.get("panel_type") == 117
                         and self.act.get("cli_type") == snapshot.get("cli_type") == 15)
        for row in snapshot["aim_list"]:
            index = self.tb.rowCount()
            self.tb.insertRow(index)
            status = {0: "未达成", 1: "可领取", 2: "已领取", 3: "已过期"}[row["status"]]
            if native_charge and row["status"] == 3:
                status = "待補簽"
            if row["status"] == 1 and snapshot["finish"] == 0 and not native_charge:
                status = "未解锁"
            rewards = "、".join("%s × %s" % (names.get(item["bid"], "道具 %s" % item["bid"]),
                                            item["num"]) for item in row["item_list"])
            from activity_conditions import condition_text
            channel = getattr(self.owner, "_cur_channel", lambda: None)()
            condition = condition_text(self.act, snapshot, row, channel)
            for column, value in enumerate((row["aim"], condition, status, rewards)):
                item = QtWidgets.QTableWidgetItem(str(value))
                item.setToolTip(str(value))
                self.tb.setItem(index, column, item)
        self.tb.setWordWrap(True)
        self.tb.resizeRowsToContents()
        ready = (sum(row["status"] == 1 for row in snapshot["aim_list"])
                 if snapshot["finish"] or native_charge else 0)
        self.btn_claim.setEnabled(self._can_claim() and not self._detail_busy)
        self.set_status(f"已确认 {len(snapshot['aim_list'])} 档，可领 {ready} 档")


# ======================================================================
class TaskCategoryDetail(DetailDialog):
    """任务分类详情（一级：分类行 → 二级：该分类的任务）。"""

    def __init__(self, parent, category, tasks=None, checked=None,
                 owner=None, on_toggle=None):
        super().__init__(
            parent, f"任务分类 —— {category}",
            "勾选后回主界面「开始」执行；双击看任务说明",
            crumbs=["首页", "任务", category], width=860, height=560)
        self.category = category
        self.owner = owner
        self.on_toggle = on_toggle
        self.checked = set(checked or [])
        self.tasks = [(k, t) for k, t in (tasks or {}).items()
                      if t.category == category]

        self.ed = self.add_tool(QtWidgets.QLineEdit())
        self.ed.setPlaceholderText("搜索任务名称")
        self.ed.textChanged.connect(self._fill)
        self.add_stretch()
        b1 = QtWidgets.QPushButton("全选")
        b1.clicked.connect(lambda: self._all(True))
        self.add_tool(b1)
        b2 = QtWidgets.QPushButton("全不选")
        b2.clicked.connect(lambda: self._all(False))
        self.add_tool(b2)

        self.tb = self.make_table(["开", "任务", "key", "说明"],
                                  [36, 150, 110, 420])
        self.tb.hideColumn(2)
        self.tb.cellDoubleClicked.connect(self._on_dbl)
        self.tb.itemChanged.connect(self._on_item)
        self.body_lay.addWidget(self.tb)
        self._fill()

    def _fill(self):
        kw = self.ed.text().strip().lower()
        self.tb.blockSignals(True)
        self.tb.setRowCount(0)
        for k, t in self.tasks:
            if kw and kw not in str(t.name).lower() and kw not in k.lower():
                continue
            r = self.tb.rowCount()
            self.tb.insertRow(r)
            chk = QtWidgets.QTableWidgetItem()
            chk.setFlags(QtCore.Qt.ItemIsUserCheckable
                         | QtCore.Qt.ItemIsEnabled)
            chk.setCheckState(QtCore.Qt.Checked if k in self.checked
                              else QtCore.Qt.Unchecked)
            chk.setData(QtCore.Qt.UserRole, k)
            self.tb.setItem(r, 0, chk)
            self.tb.setItem(r, 1, QtWidgets.QTableWidgetItem(str(t.name)))
            self.tb.setItem(r, 2, QtWidgets.QTableWidgetItem(k))
            description = task_description(k, t.desc)
            it = QtWidgets.QTableWidgetItem(description[:160])
            it.setToolTip(description)
            self.tb.setItem(r, 3, it)
        self.tb.blockSignals(False)
        self.set_status(f"{self.tb.rowCount()} 个任务　"
                        f"已选 {len(self.checked)}/{len(self.tasks)}")

    def _all(self, v):
        for r in range(self.tb.rowCount()):
            it = self.tb.item(r, 0)
            if it:
                it.setCheckState(QtCore.Qt.Checked if v
                                 else QtCore.Qt.Unchecked)

    def _on_item(self, it):
        if it.column() != 0:
            return
        k = it.data(QtCore.Qt.UserRole)
        if it.checkState() == QtCore.Qt.Checked:
            self.checked.add(k)
        else:
            self.checked.discard(k)
        if self.on_toggle:
            try:
                self.on_toggle(k, k in self.checked)
            except Exception:
                pass
        self.set_status(f"{self.tb.rowCount()} 个任务　"
                        f"已选 {len(self.checked)}/{len(self.tasks)}")

    def _on_dbl(self, row, col):
        k = self.tb.item(row, 2).text()
        t = next((x for kk, x in self.tasks if kk == k), None)
        if t:
            self.push(TaskOneDetail(self, k, t, self.owner))


class TaskOneDetail(DetailDialog):
    """★ 三级：单个任务详情（说明 + 参数）。"""

    def __init__(self, parent, key, task, owner=None):
        super().__init__(parent, f"任务详情 —— {task.name}",
                         f"分类：{task.category}",
                         crumbs=["首页", "任务", "详情"],
                         width=640, height=440)
        self.key = key
        self.task = task
        self.owner = owner
        b = QtWidgets.QPushButton("打开参数设置")
        b.clicked.connect(self._config)
        self.add_tool(b)
        self.add_stretch()

        v = QtWidgets.QVBoxLayout()
        self.body_lay.addLayout(v)
        for label, val in (("任务名", task.name),
                           ("分类", task.category),
                           ("需要阵容", "是" if task.need_team else "否"),
                           ("默认勾选", "是" if task.default else "否")):
            h = QtWidgets.QHBoxLayout()
            lb = QtWidgets.QLabel(f"{label}：")
            lb.setFixedWidth(78)
            lb.setStyleSheet(f"color:{_c('text_dim')};background:transparent;")
            h.addWidget(lb)
            vl = QtWidgets.QLabel(str(val))
            vl.setStyleSheet("background:transparent;")
            vl.setTextInteractionFlags(QtCore.Qt.TextSelectableByMouse)
            h.addWidget(vl, 1)
            v.addLayout(h)
        v.addWidget(TH.hline() if TH else QtWidgets.QFrame())
        v.addWidget(QtWidgets.QLabel("说明："))
        self.txt = QtWidgets.QPlainTextEdit(task_description(key, task.desc) or "暂无说明")
        self.txt.setReadOnly(True)
        v.addWidget(self.txt, 1)
        self.set_status("")

    def _config(self):
        try:
            import config_dialog as CD
            # ★ 签名是 (parent, task_key, params) —— 传 owner 的 params
            params = getattr(self.owner, "params", None) if self.owner else None
            d = CD.TaskConfigDialog(self, self.key, params)
            self.push(d)
        except Exception as e:
            self.set_status(f"❌ 打不开设置：{e}", _c("err"))


# ======================================================================
class RoleDetail(DetailDialog):
    """角色详情（一级：角色卡 → 二级：完整信息）。"""

    def __init__(self, parent, role=None, channel="", res=None, owner=None):
        super().__init__(parent, "角色详情", "当前角色与资源快照",
                         crumbs=["首页", "角色"], width=560, height=460)
        self.role = role or {}
        self.channel = channel
        self.res = res or {}
        self.owner = owner

        self.tb = self.make_table(["项", "值"], [130, 330])
        self.body_lay.addWidget(self.tb)
        self._fill()

    def _fill(self):
        import json
        from channels import display_name
        rows = [("名字", self.role.get("name")),
                ("角色 id", self.role.get("rid")),
                ("等级", self.res.get("lev", self.role.get("lev") or self.role.get("level"))),
                ("服务器", self.role.get("srv_id")),
                ("渠道", display_name(self.channel)),
                ("战力", self.role.get("power")),
                ("钻石", self.res.get("gold")),
                ("金币", self.res.get("coin")),
                ("派遣情報", self.res.get("energy")),
                ("活跃度", self.res.get("activity"))]
        self.tb.setRowCount(0)
        for k, v in rows:
            if v is None:
                continue
            r = self.tb.rowCount()
            self.tb.insertRow(r)
            self.tb.setItem(r, 0, QtWidgets.QTableWidgetItem(str(k)))
            txt = f"{v:,}" if isinstance(v, int) else str(v)
            self.tb.setItem(r, 1, QtWidgets.QTableWidgetItem(txt))
        self.set_status(f"共 {self.tb.rowCount()} 项")
