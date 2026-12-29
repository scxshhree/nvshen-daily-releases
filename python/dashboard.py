#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★ 首页仪表盘 —— 集成重点内容的一屏总览。

## 为什么

用户原话：
> 「再到**首页**的那里，加一个**布阵一键保存**，这个应该不难吧，
>   然后**首页换成仪表盘**，**集成一些重点内容**」

原来的首页是「登录框 + 任务表 + 日志」三栏，信息散、不直观。
这里做成 **ClickGUI 风格仪表盘**：一屏看清「账号/角色/资源/活动/周期/任务」。

## 布局

```
┌──────────────────────────────────────────────────────────────┐
│  ● 角色卡        资源总览（大数字）        今日重点            │
│  头像+名字       钻石/金币/体力/活跃      · 可领活动 N 个      │
│  等级/战力       ────────────────        · 每周活动 N 个      │
│  ─────────       ★ 布阵一键保存           · 双周活动 N 个      │
│  服务器/渠道      [查阵容][一键布阵][保存] · 重置: 每日/每周   │
├──────────────────────────────────────────────────────────────┤
│  活动概览（按周期）        │  任务进度（分类统计）             │
│  每周 28 / 双周 3 / ...    │  资源 10/10  日常 19/19 ...       │
├──────────────────────────────────────────────────────────────┤
│  运行日志（最近 N 行）                                        │
└──────────────────────────────────────────────────────────────┘
```

## ★ 布阵一键保存

用户点名要的。直接调 `probe_formation`：
```
查：11211 {type}
存：11212 {type, formation_type, pos_info, hallows_id}
```
`一键布阵` 用游戏的排序算法（见 `formation_data.auto_lineup`）。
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
from channels import display_name

try:
    import theme as TH
except Exception:
    TH = None


def _c(k, d="#e6edf3"):
    return (TH.C.get(k, d) if TH else d)


def _card_qss(extra=""):
    """★ 卡片样式（有游戏面板素材时用它做底，否则纯样式表）。

    `panel_dark` = 深色切角面板（agent 从 common 图集切出）。
    """
    if TH and getattr(TH, "has_assets", lambda: False)():
        pm = TH.load_asset(TH.ASSETS.get("panel_dark"))
        if pm and not pm.isNull():
            # 九宫格拉伸：边框 10px，中间平铺
            return (f"QFrame{{border-image:url({TH.ASSET_DIR}/"
                    f"_sliced/common/common_common_1027.png) 10 10 10 10 "
                    f"stretch stretch;{extra}}}")
    return (f"QFrame{{background:{_c('card', '#1a2029')};"
            f"border:1px solid {_c('border', '#30363d')};"
            f"border-radius:10px;{extra}}}")


# ======================================================================
class StatCard(QtWidgets.QFrame):
    """大数字卡片（仪表盘用）—— **可点击下钻**（二级界面）。"""

    clicked = QtCore.pyqtSignal(str)      # 发 key

    def __init__(self, caption, value="—", color=None, key=None, parent=None):
        super().__init__(parent)
        self.key = key
        self._caption = caption
        self.setStyleSheet(
            f"QFrame{{background:{_c('card', '#1a2029')};"
            f"border:1px solid {_c('border', '#30363d')};border-radius:10px;}}")
        v = QtWidgets.QVBoxLayout(self)
        v.setContentsMargins(10, 7, 10, 7)
        v.setSpacing(0)
        self.lb_v = QtWidgets.QLabel(str(value))
        f = self.lb_v.font()
        f.setPointSize(18)
        f.setBold(True)
        self.lb_v.setFont(f)
        self.lb_v.setStyleSheet(
            f"color:{color or _c('accent', '#58a6ff')};"
            f"background:transparent;border:none;")
        self.lb_v.setAlignment(QtCore.Qt.AlignCenter)
        self.lb_c = QtWidgets.QLabel(caption)
        self.lb_c.setStyleSheet(
            f"color:{_c('text_dim', '#8b949e')};background:transparent;"
            f"border:none;font-size:11px;")
        self.lb_c.setAlignment(QtCore.Qt.AlignCenter)
        v.addWidget(self.lb_v)
        v.addWidget(self.lb_c)
        if key:
            self.setCursor(QtCore.Qt.PointingHandCursor)
            self.setToolTip(f"点开「{caption}」详情")

    def mousePressEvent(self, e):
        if self.key:
            self.clicked.emit(self.key)

    def set_value(self, v):
        self.lb_v.setText(str(v))


# ======================================================================
class RoleCard(QtWidgets.QFrame):
    """角色卡（头像 + 名字 + 等级/战力 + 服务器/渠道）—— **可点击下钻**。"""

    clicked = QtCore.pyqtSignal()

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setCursor(QtCore.Qt.PointingHandCursor)
        self.setToolTip("点开角色详情")
        self.setStyleSheet(
            f"QFrame{{background:{_c('card', '#1a2029')};"
            f"border:1px solid {_c('border', '#30363d')};border-radius:10px;}}")
        h = QtWidgets.QHBoxLayout(self)
        h.setContentsMargins(11, 9, 11, 9)
        h.setSpacing(11)
        self.lb_ava = QtWidgets.QLabel()
        self.lb_ava.setFixedSize(64, 64)
        self.lb_ava.setStyleSheet(
            f"border:2px solid {_c('accent', '#58a6ff')};"
            f"border-radius:8px;background:{_c('bg2', '#11161d')};")
        self.lb_ava.setAlignment(QtCore.Qt.AlignCenter)
        h.addWidget(self.lb_ava)

        v = QtWidgets.QVBoxLayout()
        v.setSpacing(2)
        self.lb_name = QtWidgets.QLabel("未登录")
        f = self.lb_name.font()
        f.setPointSize(13)
        f.setBold(True)
        self.lb_name.setFont(f)
        self.lb_name.setStyleSheet(
            f"color:{_c('text', '#e6edf3')};background:transparent;"
            f"border:none;")
        v.addWidget(self.lb_name)
        self.lb_sub = QtWidgets.QLabel("点「登录」进服")
        self.lb_sub.setStyleSheet(
            f"color:{_c('text_dim', '#8b949e')};background:transparent;"
            f"border:none;")
        v.addWidget(self.lb_sub)
        self.lb_pow = QtWidgets.QLabel("")
        self.lb_pow.setStyleSheet(
            f"color:{_c('gold', '#e3b341')};background:transparent;"
            f"border:none;font-weight:bold;")
        v.addWidget(self.lb_pow)
        v.addStretch(1)
        h.addLayout(v, 1)

    def mousePressEvent(self, e):
        self.clicked.emit()

    def set_role(self, role, channel="", srv=""):
        self._role = role or {}
        self.role = role or {}
        self._channel = channel or ""
        if not role:
            self.lb_ava.clear()
            self.lb_name.setText("未登录")
            self.lb_sub.setText("点「登录」进服")
            self.lb_pow.setText("")
            return
        name = role.get("name") or role.get("role_name") or "?"
        lev = role.get("lev") or role.get("level") or "?"
        self.lb_name.setText(str(name))
        self.lb_sub.setText(f"等级 {lev}　{srv or role.get('srv_id', '')}"
                            f"{'　' + display_name(channel) if channel else ''}")
        pw = role.get("power") or role.get("fight_power")
        self.lb_pow.setText(f"战力 {int(pw):,}" if pw else "")
        # 头像：用角色形象 bid（没有就留空）
        bid = role.get("bid") or role.get("head") or role.get("icon")
        pm = None
        if bid:
            try:
                import content_view as CV
                pm = CV.avatar_pixmap(bid, 60)
            except Exception:
                pm = None
        if pm and not pm.isNull():
            self.lb_ava.setPixmap(pm)
        else:
            self.lb_ava.setText(str(bid or "?"))
            self.lb_ava.setStyleSheet(
                f"border:2px solid {_c('accent', '#58a6ff')};"
                f"border-radius:8px;background:{_c('bg2', '#11161d')};"
                f"color:{_c('text_dim', '#8b949e')};")


# ======================================================================
class Dashboard(QtWidgets.QWidget):
    """★ 首页仪表盘。"""

    # 请求主窗口做事
    request_formation = QtCore.pyqtSignal(str)     # "query"/"auto"/"save"
    on_task_toggle = None      # callable(key, on) —— 二级界面勾选回写

    def __init__(self, owner):
        super().__init__()
        self.owner = owner
        # ★ 下钻用的状态快照
        self.res = {}              # 资源字段
        self._act_groups = {}      # {kind: [活动]}
        self._claimable = {}       # {bid: 可领数}
        self._tasks = {}           # {key: Task}
        self._checked = set()
        self._role = {}
        self._channel = ""
        self._detail = None        # 保持二级界面引用
        self._build()

    # ------------------------------------------------------------
    def _build(self):
        root = QtWidgets.QVBoxLayout(self)
        root.setContentsMargins(8, 8, 8, 8)
        root.setSpacing(8)

        # ===== 第一行：角色卡 + 资源 + 今日重点 =====
        row1 = QtWidgets.QHBoxLayout()
        row1.setSpacing(8)

        # ① 角色卡
        self.role_card = RoleCard()
        self.role_card.setMinimumWidth(210)
        # ★ 点角色卡 → 二级界面「角色详情」
        self.role_card.clicked.connect(self._open_role_detail)
        row1.addWidget(self.role_card, 0)

        # ② 资源大数字
        res_box = QtWidgets.QFrame()
        res_box.setStyleSheet(
            f"QFrame{{background:{_c('card', '#1a2029')};"
            f"border:1px solid {_c('border', '#30363d')};"
            f"border-radius:10px;}}")
        rv = QtWidgets.QVBoxLayout(res_box)
        rv.setContentsMargins(9, 7, 9, 7)
        rv.setSpacing(6)
        rv.addWidget(TH.title_label("资源总览") if TH
                      else QtWidgets.QLabel("资源总览"))
        grid = QtWidgets.QGridLayout()
        grid.setSpacing(6)
        self.cards = {}
        SPEC = [
            ("gold", "钻石", "accent"), ("coin", "金币", "gold"),
            ("energy", "派遣情報", "ok"), ("activity", "活跃度", "purple"),
            ("hero_soul", "伙伴精魄", "accent"), ("star_hun", "星魂", "warn"),
            ("friend_point", "友情点", "ok"), ("guild", "公会贡献", "gold"),
        ]
        for i, (key, cap, col) in enumerate(SPEC):
            cd = StatCard(cap, "—", _c(col), key=key)
            # ★ 点卡片 → 二级界面「资源详情」
            cd.clicked.connect(self._open_resource_detail)
            self.cards[key] = cd
            grid.addWidget(cd, i // 4, i % 4)
        rv.addLayout(grid)
        row1.addWidget(res_box, 1)

        # ③ 今日重点 + ★ 布阵一键保存
        key_box = QtWidgets.QFrame()
        key_box.setStyleSheet(
            f"QFrame{{background:{_c('card', '#1a2029')};"
            f"border:1px solid {_c('border', '#30363d')};"
            f"border-radius:10px;}}")
        kv = QtWidgets.QVBoxLayout(key_box)
        kv.setContentsMargins(9, 7, 9, 7)
        kv.setSpacing(5)
        kv.addWidget(TH.title_label("今日重点") if TH
                      else QtWidgets.QLabel("今日重点"))
        self.lb_key = QtWidgets.QLabel("活动尚未查询")
        self.lb_key.setWordWrap(True)
        self.lb_key.setStyleSheet(
            f"color:{_c('text_dim', '#8b949e')};background:transparent;")
        kv.addWidget(self.lb_key)
        kv.addWidget(TH.hline() if TH else QtWidgets.QFrame())

        # ★★ 布阵一键保存（用户点名要的）
        kv.addWidget(TH.title_label("★ 布阵一键保存", 11,
                                    _c("ok", "#3fb950")) if TH
                     else QtWidgets.QLabel("★ 布阵一键保存"))
        fh = QtWidgets.QHBoxLayout()
        fh.setSpacing(5)
        self.cb_mode = QtWidgets.QComboBox()
        self.cb_mode.setToolTip("要布阵的玩法（46 个）")
        self._load_modes()
        fh.addWidget(self.cb_mode, 1)
        kv.addLayout(fh)
        fh2 = QtWidgets.QHBoxLayout()
        fh2.setSpacing(5)
        b1 = QtWidgets.QPushButton("查阵容")
        if TH and hasattr(TH, "icon"):
            ic = TH.icon("search", (14, 14))
            if not ic.isNull():
                b1.setIcon(ic)
        b1.clicked.connect(lambda: self.request_formation.emit("query"))
        self.btn_form_query = b1
        fh2.addWidget(b1)
        b2 = QtWidgets.QPushButton("★ 一键布阵")
        b2.setProperty("accent", True)
        b2.setToolTip("按 星级→战力→等级 降序填满（照搬游戏算法）")
        if TH and hasattr(TH, "icon"):
            ic = TH.icon("play", (14, 14))
            if not ic.isNull():
                b2.setIcon(ic)
        b2.clicked.connect(lambda: self.request_formation.emit("auto"))
        self.btn_form_auto = b2
        fh2.addWidget(b2)
        b3 = QtWidgets.QPushButton("保存")
        b3.setProperty("ok", True)
        b3.setToolTip("把阵容写回游戏（会真的改）")
        if TH and hasattr(TH, "icon"):
            ic = TH.icon("check", (14, 14))
            if not ic.isNull():
                b3.setIcon(ic)
        b3.clicked.connect(lambda: self.request_formation.emit("save"))
        self.btn_form_save = b3
        b3.setEnabled(False)
        fh2.addWidget(b3)
        kv.addLayout(fh2)
        self.lb_form = QtWidgets.QLabel("未查")
        self.lb_form.setStyleSheet(
            f"color:{_c('text_mute', '#6e7681')};background:transparent;"
            f"font-size:11px;")
        self.lb_form.setWordWrap(True)
        kv.addWidget(self.lb_form)
        kv.addStretch(1)
        key_box.setMinimumWidth(250)
        row1.addWidget(key_box, 0)
        root.addLayout(row1)

        # ===== 第二行：活动概览 + 任务进度 =====
        row2 = QtWidgets.QHBoxLayout()
        row2.setSpacing(8)

        act_box = QtWidgets.QFrame()
        act_box.setStyleSheet(
            f"QFrame{{background:{_c('card', '#1a2029')};"
            f"border:1px solid {_c('border', '#30363d')};"
            f"border-radius:10px;}}")
        av = QtWidgets.QVBoxLayout(act_box)
        av.setContentsMargins(9, 7, 9, 7)
        av.setSpacing(5)
        activity_header = QtWidgets.QHBoxLayout()
        activity_header.addWidget(TH.title_label("当前活动") if TH
                                  else QtWidgets.QLabel("活动概览"))
        activity_header.addStretch(1)
        self.chk_auto_activities = QtWidgets.QCheckBox("自动发现活动")
        self.chk_auto_activities.setChecked(True)
        activity_header.addWidget(self.chk_auto_activities)
        self.btn_refresh_activities = QtWidgets.QToolButton()
        self.btn_refresh_activities.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_BrowserReload))
        self.btn_refresh_activities.setToolTip("刷新活动")
        self.btn_refresh_activities.clicked.connect(
            lambda: getattr(self.owner, "refresh_dashboard", lambda: None)())
        activity_header.addWidget(self.btn_refresh_activities)
        av.addLayout(activity_header)
        self.lb_activity_watch = QtWidgets.QLabel("自动发现：进服后开始")
        self.lb_activity_watch.setWordWrap(True)
        av.addWidget(self.lb_activity_watch)
        self.tb_act = QtWidgets.QTableWidget(0, 3)
        self.tb_act.setHorizontalHeaderLabels(["活动", "剩余", "奖励"])
        self.tb_act.horizontalHeader().setStretchLastSection(True)
        self.tb_act.setColumnWidth(0, 116)
        self.tb_act.verticalHeader().setVisible(False)
        self.tb_act.setEditTriggers(
            QtWidgets.QAbstractItemView.NoEditTriggers)
        self.tb_act.setMaximumHeight(160)
        # ★ 点行 → 二级界面「该周期的活动列表」
        self.tb_act.cellDoubleClicked.connect(self._open_activity_detail)
        self.tb_act.setToolTip("双击查看活动")
        av.addWidget(self.tb_act)
        row2.addWidget(act_box, 1)

        task_box = QtWidgets.QFrame()
        task_box.setStyleSheet(
            f"QFrame{{background:{_c('card', '#1a2029')};"
            f"border:1px solid {_c('border', '#30363d')};"
            f"border-radius:10px;}}")
        tv = QtWidgets.QVBoxLayout(task_box)
        tv.setContentsMargins(9, 7, 9, 7)
        tv.setSpacing(5)
        tv.addWidget(TH.title_label("任务选择") if TH
                      else QtWidgets.QLabel("任务选择"))
        self.tb_task = QtWidgets.QTableWidget(0, 3)
        self.tb_task.setHorizontalHeaderLabels(["分类", "任务", "已选"])
        self.tb_task.horizontalHeader().setStretchLastSection(True)
        self.tb_task.setColumnWidth(0, 116)
        self.tb_task.verticalHeader().setVisible(False)
        self.tb_task.setEditTriggers(
            QtWidgets.QAbstractItemView.NoEditTriggers)
        self.tb_task.setMaximumHeight(160)
        # ★ 点行 → 二级界面「该分类的任务列表」
        self.tb_task.cellDoubleClicked.connect(self._open_task_detail)
        self.tb_task.setToolTip("双击某行看该分类的全部任务（可勾选）")
        tv.addWidget(self.tb_task)
        row2.addWidget(task_box, 1)
        root.addLayout(row2)

        # ===== 第三行：日志 =====
        log_box = QtWidgets.QFrame()
        log_box.setStyleSheet(
            f"QFrame{{background:{_c('card', '#1a2029')};"
            f"border:1px solid {_c('border', '#30363d')};"
            f"border-radius:10px;}}")
        lv = QtWidgets.QVBoxLayout(log_box)
        lv.setContentsMargins(9, 7, 9, 7)
        lv.setSpacing(4)
        lh = QtWidgets.QHBoxLayout()
        lh.addWidget(TH.title_label("运行日志") if TH
                     else QtWidgets.QLabel("运行日志"))
        lh.addStretch(1)
        self.lb_logstat = QtWidgets.QLabel("")
        self.lb_logstat.setStyleSheet(
            f"color:{_c('text_dim', '#8b949e')};background:transparent;")
        lh.addWidget(self.lb_logstat)
        lv.addLayout(lh)
        self.txt_log = QtWidgets.QPlainTextEdit()
        self.txt_log.setReadOnly(True)
        self.txt_log.setFont(QtGui.QFont("Consolas", 9))
        self.txt_log.setMinimumHeight(90)
        lv.addWidget(self.txt_log, 1)
        root.addWidget(log_box, 1)

    # ------------------------------------------------------------
    def _load_modes(self):
        self.cb_mode.clear()
        try:
            import probe_formation as PF
            ms = getattr(PF, "MODES", {}) or {}
            for key, info in ms.items():
                nm = (info or {}).get("label") or (info or {}).get("name") or "未命名玩法"
                self.cb_mode.addItem(f"{nm}", key)
            if not ms:
                raise RuntimeError("Formation catalog is empty")
        except Exception:
            for key, label in (
                    ("arena", "競技場"), ("elitematch", "段位賽"),
                    ("ladder", "跨服天梯"), ("guildwar", "公會戰"),
                    ("practise", "試煉之塔"), ("startower", "通天塔"),
                    ("endless", "神將試煉")):
                self.cb_mode.addItem(label, key)

    def cur_mode(self):
        return self.cb_mode.currentData()

    # ---------- ★★ 二级界面（下钻）----------
    def _open_resource_detail(self, key=None):
        """点资源卡片 → 资源详情（二级）。"""
        try:
            import detail_views as DV
            d = DV.ResourceDetail(self.window(), self.res, self.owner)
            d.show()
            d.raise_()
            self._detail = d
        except Exception as e:
            self.lb_key.setText(f"❌ 打不开资源详情：{e}")

    def _open_activity_detail(self, row, _col=0):
        """点活动周期行 → 该周期的活动列表（二级）。"""
        try:
            import detail_views as DV
            it = self.tb_act.item(row, 0)
            if not it:
                return
            kind = it.data(QtCore.Qt.UserRole)
            if getattr(self.owner, "activity_center", None) is not None:
                self.owner.main_tabs.setCurrentIndex(2)
                self.owner.activity_center.select(kind)
                return
            if not kind:
                return
            cn = it.text()
            d = DV.ActivityDetail(
                self.window(), kind, cn,
                self._act_groups.get(kind) or [],
                self._claimable, self.owner)
            d.show()
            d.raise_()
            self._detail = d
        except Exception as e:
            self.lb_key.setText(f"❌ 打不开活动详情：{e}")

    def _open_task_detail(self, row, _col=0):
        """点任务分类行 → 该分类的任务列表（二级）。"""
        try:
            import detail_views as DV
            it = self.tb_task.item(row, 0)
            if not it:
                return
            cat = it.text()
            if getattr(self.owner, "tables", None) is not None and cat in self.owner.tables:
                self.owner.main_tabs.setCurrentIndex(1)
                self.owner.tabs.setCurrentWidget(self.owner.tables[cat])
                return
            d = DV.TaskCategoryDetail(
                self.window(), cat, self._tasks, self._checked,
                self.owner, on_toggle=self._on_task_toggle)
            d.show()
            d.raise_()
            self._detail = d
        except Exception as e:
            self.lb_key.setText(f"❌ 打不开任务详情：{e}")

    def _on_task_toggle(self, key, on):
        """二级界面里勾选 → 回写主界面任务表。"""
        if self.on_task_toggle:
            try:
                self.on_task_toggle(key, on)
            except Exception:
                pass

    def _open_role_detail(self):
        """点角色卡 → 角色详情（二级）。"""
        try:
            import detail_views as DV
            d = DV.RoleDetail(self.window(), self._role, self._channel,
                              self.res, self.owner)
            d.show()
            d.raise_()
            self._detail = d
        except Exception as e:
            self.lb_key.setText(f"❌ 打不开角色详情：{e}")

    # ------------------------------------------------------------
    def set_role(self, role, channel="", srv=""):
        previous = (self._role.get("rid"), self._role.get("srv_id"))
        self._role = dict(role or {})
        if srv and self._role:
            self._role["srv_id"] = srv
        self._channel = channel or ""
        current = (self._role.get("rid"), self._role.get("srv_id"))
        if previous != current or not self._role:
            self.res = {}
            for card in self.cards.values():
                card.set_value("—")
            self.set_activities({})
            self.lb_key.setText("活动尚未查询")
            self.lb_activity_watch.setText(
                "自动发现：进服后开始" if self.chk_auto_activities.isChecked() else "自动发现已关闭")
            self.lb_activity_watch.setToolTip("")
        self.role_card.set_role(role, channel, srv)

    def set_resources(self, d):
        """资源面板（10302 的字段）。"""
        if not d:
            return
        self.res = d          # ★ 存下来供二级界面「资源详情」用
        for key, card in self.cards.items():
            v = d.get(key)
            if v is None:
                continue
            try:
                n = int(v)
                # 大数字加千分位；钻石/金币这种大数用「万/亿」
                if abs(n) >= 100000000:
                    card.set_value(f"{n/100000000:.2f}亿")
                elif abs(n) >= 10000:
                    card.set_value(f"{n/10000:.1f}万")
                else:
                    card.set_value(f"{n:,}")
            except (TypeError, ValueError):
                card.set_value(v)

    def set_activities(self, groups, claimable=None):
        """活动按周期分组的统计。`groups = {kind: [活动]}`。"""
        self._act_groups = groups or {}
        self._claimable = claimable or {}
        self.tb_act.setRowCount(0)
        from workspace_ui import remaining
        cl = claimable or {}
        n_cl = 0
        seen = set()
        for lst in (groups or {}).values():
            for a in lst:
                if a["bid"] in seen:
                    continue
                seen.add(a["bid"])
                c = a["bid"] in cl
                n_cl += c
                r = self.tb_act.rowCount()
                self.tb_act.insertRow(r)
                it0 = QtWidgets.QTableWidgetItem(a.get("title") or "活动")
                it0.setData(QtCore.Qt.UserRole, a["bid"])
                self.tb_act.setItem(r, 0, it0)
                self.tb_act.setItem(r, 1, QtWidgets.QTableWidgetItem(
                    remaining(a.get("remain_sec", 0))))
                self.tb_act.setItem(r, 2, QtWidgets.QTableWidgetItem("可领" if c else "查看"))
        center = getattr(self.owner, "activity_center", None)
        if center is not None:
            center.set_catalog(groups, cl)
        self.lb_key.setText(
            f"当前活动 {len(seen)} 个，{n_cl} 个可领")

    def set_task_stats(self, tasks, checked=None):
        """任务分类统计。"""
        self._tasks = tasks or {}
        self._checked = set(checked or [])
        self.tb_task.setRowCount(0)
        from collections import Counter, OrderedDict
        cnt = OrderedDict()
        from workspace_ui import HIDDEN_TASKS, task_group
        for k, t in (tasks or {}).items():
            if k in HIDDEN_TASKS:
                continue
            category = task_group(k, t)
            cnt.setdefault(category, [0, 0])
            cnt[category][0] += 1
            if checked and k in checked:
                cnt[category][1] += 1
        for cat, (n, c) in cnt.items():
            r = self.tb_task.rowCount()
            self.tb_task.insertRow(r)
            self.tb_task.setItem(r, 0, QtWidgets.QTableWidgetItem(cat))
            self.tb_task.setItem(r, 1, QtWidgets.QTableWidgetItem(str(n)))
            it = QtWidgets.QTableWidgetItem(f"{c}/{n}")
            if TH and c == n and n:
                it.setForeground(QtGui.QColor(TH.C["ok"]))
            self.tb_task.setItem(r, 2, it)

    def set_formation_status(self, text, color=None):
        self.lb_form.setText(text)
        if color and TH:
            self.lb_form.setStyleSheet(
                f"color:{color};background:transparent;font-size:11px;")

    def append_log(self, s, max_lines=300):
        self.txt_log.appendPlainText(s)
        doc = self.txt_log.document()
        if doc.blockCount() > max_lines:
            cur = self.txt_log.textCursor()
            cur.movePosition(QtGui.QTextCursor.Start)
            cur.select(QtGui.QTextCursor.BlockUnderCursor)
            cur.removeSelectedText()
            cur.deleteChar()
        self.lb_logstat.setText(f"{doc.blockCount()} 行")
