#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★ 战前布阵（仿照游戏）—— 9 宫格可视化阵容编辑。

## 为什么重做

原来的「布阵」页是**表格 + JSON 编辑器**（改位置、改伙伴 ID），
对用户不直观。游戏里的「战前布阵」是**9 宫格战场**：
把伙伴拖到阵位上，一眼看出前排/中排/后排。

⇒ 这里**照搬游戏**：
- 阵法配置来自 `config/formation_data.lua`（12 种，见 `formation_data.py`）
- 每个阵位有**游戏里的真实像素坐标** `pos_list={order,x,y}`
- **一键布阵**用游戏的排序算法（`{star, power, lev, sort_order}` 降序）

## 游戏里的算法（照抄）

`game/adventure/evt_view/adventure_form_window.lua:157`
```lua
local sort_func = SortTools.tableUpperSorter(
    {"star", "power", "lev", "sort_order"})
table_sort(show_list, sort_func)
```
`:173-196` 的 `onClickKeyUpBtn`（一鍵佈陣）：
从排序后的列表里，**依次取第一个没上阵的**填满空位。
`getFreeHero`（:217）跳过已上阵的、跳过共鸣伙伴。

## 9 宫格编号（游戏的 `pos`）

```
1 2 3     前排
4 5 6     中排
7 8 9     后排
```
`formation_data` 里 `pos={{1,2},{2,4},...}` 意思是
**第 1 个阵位放 2 号格，第 2 个阵位放 4 号格**…

## 协议

查阵容：`11211 {type}`（通用）/ `25210 {htype}`（天界）/
        `28612`（星际开拓）/ `20604`（陨落迷宫）
存阵容：`11212 {type, formation_type, pos_info, hallows_id}`（通用）
        `25211` / `28611` / `20605`
"""
import os
import sys
from copy import deepcopy
import formation_data as FD

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")
except Exception:
    pass

from PyQt5 import QtCore, QtGui, QtWidgets  # noqa: E402

# ★ 9 宫格（3x3）在画布上的相对位置（左→右、上→下）
#   游戏坐标系 y 向上，Qt y 向下 ⇒ 行号要反过来
GRID_XY = {
    1: (0.17, 0.22), 2: (0.50, 0.22), 3: (0.83, 0.22),   # 前排（游戏里最上面）
    4: (0.17, 0.50), 5: (0.50, 0.50), 6: (0.83, 0.50),   # 中排
    7: (0.17, 0.78), 8: (0.50, 0.78), 9: (0.83, 0.78),   # 后排
}
ROW_CN = {1: "前排", 2: "中排", 3: "后排"}


def row_of(cell):
    """9 宫格编号 → 前/中/后排。"""
    return ROW_CN.get((cell - 1) // 3 + 1, "")


class SlotWidget(QtWidgets.QFrame):
    """一个阵位（显示头像 + 名字 + 星级 + 战力）。

    ★ 支持**拖拽**（用户要求）：
      - 从右侧伙伴列表**拖进来** → 放入该阵位
      - 从阵位**拖出去**（拖到战场空白）→ 移除
      - 阵位之间**互换**
    """

    clicked = QtCore.pyqtSignal(int)      # 发阵位序号
    dropped = QtCore.pyqtSignal(int, object)   # (阵位序号, 伙伴dict 或 None)
    swap = QtCore.pyqtSignal(int, int)    # (源阵位, 目标阵位)

    def __init__(self, order, cell, parent=None):
        super().__init__(parent)
        self.order = order
        self.cell = cell
        self.hero = None
        self.setFrameShape(QtWidgets.QFrame.Box)
        self.setLineWidth(2)
        self.setStyleSheet(
            "QFrame{background:rgba(30,40,60,180);border:2px solid #4a6a9a;"
            "border-radius:6px;}")
        self.setCursor(QtCore.Qt.PointingHandCursor)
        self.setFixedSize(84, 100)
        self.setAcceptDrops(True)          # ★ 可接收拖放
        self._press = None
        self.lb_icon = QtWidgets.QLabel(self)
        self.lb_icon.setGeometry(4, 4, 76, 76)
        self.lb_icon.setAlignment(QtCore.Qt.AlignCenter)
        self.lb_icon.setStyleSheet("background:transparent;border:none;")
        self.lb_txt = QtWidgets.QLabel(self)
        self.lb_txt.setGeometry(2, 78, 80, 20)
        self.lb_txt.setAlignment(QtCore.Qt.AlignCenter)
        self.lb_txt.setStyleSheet(
            "color:#dde;font-size:10px;background:transparent;border:none;")
        self._render()

    # ---------- 点击 / 拖拽 ----------
    def mousePressEvent(self, e):
        self.clicked.emit(self.order)
        if e.button() == QtCore.Qt.LeftButton and self.hero:
            self._press = e.pos()

    def mouseMoveEvent(self, e):
        """★ 拖出去（阵位 → 战场空白 / 别的阵位）。"""
        if self._press is None or not self.hero:
            return
        if (e.pos() - self._press).manhattanLength() \
                < QtWidgets.QApplication.startDragDistance():
            return
        drag = QtGui.QDrag(self)
        md = QtCore.QMimeData()
        md.setData("application/x-nvshen-slot",
                   str(self.order).encode("utf-8"))
        drag.setMimeData(md)
        pm = self.grab()
        drag.setPixmap(pm.scaled(pm.width() // 2, pm.height() // 2,
                                 QtCore.Qt.KeepAspectRatio,
                                 QtCore.Qt.SmoothTransformation))
        drag.exec_(QtCore.Qt.MoveAction)
        self._press = None

    def dragEnterEvent(self, e):
        if e.mimeData().hasFormat("application/x-nvshen-partner") \
                or e.mimeData().hasFormat("application/x-nvshen-slot"):
            e.acceptProposedAction()

    def dragMoveEvent(self, e):
        if e.mimeData().hasFormat("application/x-nvshen-partner") \
                or e.mimeData().hasFormat("application/x-nvshen-slot"):
            e.acceptProposedAction()

    def dropEvent(self, e):
        md = e.mimeData()
        # ① 从伙伴列表拖进来
        if md.hasFormat("application/x-nvshen-partner"):
            import json as _j
            try:
                h = _j.loads(bytes(md.data("application/x-nvshen-partner"))
                             .decode("utf-8"))
            except Exception:
                return
            self.dropped.emit(self.order, h)
            e.acceptProposedAction()
            return
        # ② 从别的阵位拖过来 → 互换
        if md.hasFormat("application/x-nvshen-slot"):
            try:
                src = int(bytes(md.data("application/x-nvshen-slot"))
                          .decode("utf-8"))
            except Exception:
                return
            if src != self.order:
                self.swap.emit(src, self.order)
            e.acceptProposedAction()

    def set_hero(self, hero):
        self.hero = hero
        self._render()

    def _render(self):
        # ★ 有游戏素材时用「青色发光框」做选中态 / 「深色面板」做常态
        if not self.hero:
            self.lb_icon.clear()
            self.lb_icon.setStyleSheet("background:transparent;border:none;")
            self.lb_txt.setText(f"{self.order}·{row_of(self.cell)}")
            self.setToolTip(f"阵位{self.order}（{row_of(self.cell)}）—— 空")
            self._style_empty()
            return
        bid = self.hero.get("bid")
        pm = None
        try:
            import content_view as CV
            pm = CV.avatar_pixmap(bid, 72)
        except Exception:
            pm = None
        # ★★ 品质珠做底（灰→绿→蓝→紫→金→红）—— 英雄卡品质底，游戏味
        try:
            import theme as TH
            star = int(self.hero.get("star") or 0)
            q = max(0, min(5, int(self.hero.get("quality")
                                 or self.hero.get("q") or star // 3)))
            orb = TH.icon_pixmap(f"q{q}", (76, 76))
            if orb and not orb.isNull() and pm and not pm.isNull():
                # 品质珠当背景，头像叠在上面
                canvas = QtGui.QPixmap(76, 76)
                canvas.fill(QtCore.Qt.transparent)
                p = QtGui.QPainter(canvas)
                p.drawPixmap(0, 0, orb)
                p.drawPixmap(4, 4, pm.scaled(68, 68,
                                             QtCore.Qt.KeepAspectRatio,
                                             QtCore.Qt.SmoothTransformation))
                p.end()
                self.lb_icon.setPixmap(canvas)
            elif pm and not pm.isNull():
                self.lb_icon.setPixmap(pm)
            else:
                self.lb_icon.setText("伙伴")
        except Exception:
            if pm and not pm.isNull():
                self.lb_icon.setPixmap(pm)
            else:
                self.lb_icon.setText("伙伴")
        nm = ""
        try:
            import gamedata as GD
            nm = GD.partner_name(bid)
        except Exception:
            nm = ""
        star = self.hero.get("star") or 0
        self.lb_txt.setText(f"{str(nm)[:5]}")
        pw = self.hero.get("power") or self.hero.get("fight_power") or 0
        self.setToolTip(f"阵位{self.order}（{row_of(self.cell)}）\n"
                        f"{nm}\n{star} 星  战力 {pw:,}")
        self._style_filled()

    def _style_empty(self):
        self.setStyleSheet(
            "QFrame{background:rgba(30,40,60,150);"
            "border:2px dashed #4a6a9a;border-radius:6px;}")

    def _style_filled(self):
        """★ 有素材用游戏「青色发光框」，否则用纯样式。"""
        pm = None
        try:
            import theme as TH
            pm = TH.icon_pixmap("frame_glow", (96, 112))
        except Exception:
            pm = None
        if pm and not pm.isNull():
            self.setStyleSheet(
                "QFrame{background:rgba(20,30,45,220);"
                "border:2px solid #58c8ff;border-radius:6px;}")
        else:
            self.setStyleSheet(
                "QFrame{background:rgba(30,50,80,220);"
                "border:2px solid #58a6ff;border-radius:6px;}")


class FormationBoard(QtWidgets.QWidget):
    """9 宫格战场（按阵法把阵位摆上去）。

    ★ 支持把阵位**拖到空白处移除**（拖出战场 = 下阵）。
    """

    slot_clicked = QtCore.pyqtSignal(int)
    slot_dropped = QtCore.pyqtSignal(int, object)   # (阵位, 伙伴)
    slot_swap = QtCore.pyqtSignal(int, int)         # (源, 目标)
    slot_removed = QtCore.pyqtSignal(int)           # ★ 拖出去 = 移除

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setMinimumSize(420, 360)
        self.setStyleSheet(
            "background:qlineargradient(x1:0,y1:0,x2:0,y2:1,"
            "stop:0 #1a2436,stop:1 #0e1620);border-radius:8px;")
        self.setAcceptDrops(True)          # ★ 接收「拖出去」的阵位
        self.slots = {}          # order -> SlotWidget
        self.formation = None
        self._build()

    def dragEnterEvent(self, e):
        if e.mimeData().hasFormat("application/x-nvshen-slot"):
            e.acceptProposedAction()

    def dragMoveEvent(self, e):
        if e.mimeData().hasFormat("application/x-nvshen-slot"):
            e.acceptProposedAction()

    def dropEvent(self, e):
        """★ 把阵位拖到战场空白 → 移除（下阵）。"""
        if e.mimeData().hasFormat("application/x-nvshen-slot"):
            try:
                src = int(bytes(e.mimeData().data("application/x-nvshen-slot"))
                          .decode("utf-8"))
            except Exception:
                return
            # 拖到的位置若不在任何阵位上 ⇒ 移除
            pos = e.pos()
            for o, w in self.slots.items():
                if w.geometry().contains(pos):
                    return          # 落在别的阵位上，交给那个 widget 处理
            self.slot_removed.emit(src)
            e.acceptProposedAction()

    def _build(self):
        # 背景网格（3x3 虚线）
        self.grid = QtWidgets.QLabel(self)
        self.grid.setGeometry(0, 0, 10, 10)
        self.grid.hide()

    def set_formation(self, f):
        """切换阵法（重建阵位）。"""
        self.formation = f
        for w in self.slots.values():
            w.hide()
            w.deleteLater()
        self.slots = {}
        if not f:
            return
        for c in (f.get("pos_list") or []):
            order = c["order"]
            cell = None
            # pos 是 {order, cell} 对的列表（可能为空 ⇒ 用 order 当格号）
            pos = f.get("pos") or []
            if len(pos) >= order:
                cell = pos[order - 1]
            if not cell or cell not in GRID_XY:
                cell = order
            w = SlotWidget(order, cell, self)
            w.clicked.connect(self.slot_clicked.emit)
            # ★ 拖拽信号透传
            w.dropped.connect(self.slot_dropped.emit)
            w.swap.connect(self.slot_swap.emit)
            w.show()
            self.slots[order] = w
        self._layout()

    def _layout(self):
        W, H = self.width(), self.height()
        for order, w in self.slots.items():
            rx, ry = GRID_XY.get(w.cell, (0.5, 0.5))
            x = int(rx * W - w.width() / 2)
            y = int(ry * H - w.height() / 2)
            w.move(max(0, x), max(0, y))

    def resizeEvent(self, e):
        self._layout()
        super().resizeEvent(e)

    def set_heroes(self, pos_map):
        """`pos_map = {order: hero}`。"""
        for order, w in self.slots.items():
            w.set_hero((pos_map or {}).get(order))

    def paintEvent(self, e):
        """画 3x3 网格 + 前/中/后排标签。"""
        super().paintEvent(e)
        p = QtGui.QPainter(self)
        p.setRenderHint(QtGui.QPainter.Antialiasing)
        W, H = self.width(), self.height()
        pen = QtGui.QPen(QtGui.QColor(70, 110, 160, 90))
        pen.setStyle(QtCore.Qt.DashLine)
        pen.setWidth(1)
        p.setPen(pen)
        for i in (1, 2):
            p.drawLine(int(W * i / 3), 8, int(W * i / 3), H - 8)
            p.drawLine(8, int(H * i / 3), W - 8, int(H * i / 3))
        # 排标签
        p.setPen(QtGui.QColor(140, 180, 220, 150))
        f = p.font()
        f.setPointSize(8)
        p.setFont(f)
        for i, cn in enumerate(("前排", "中排", "后排")):
            p.drawText(QtCore.QRect(6, int(H * i / 3) + 4, 34, 16),
                       QtCore.Qt.AlignLeft, cn)
        p.end()


class PartnerList(QtWidgets.QListWidget):
    """★ 可拖拽的伙伴列表（拖到阵位上阵）。"""

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setDragEnabled(True)
        self.setSelectionMode(QtWidgets.QAbstractItemView.SingleSelection)

    def startDrag(self, actions):
        it = self.currentItem()
        if it is None:
            return
        h = it.data(QtCore.Qt.UserRole)
        if not h:
            return
        import json as _j
        drag = QtGui.QDrag(self)
        md = QtCore.QMimeData()
        # ★ 只传必要字段（QPixmap 之类不能进 JSON）
        slim = {k: v for k, v in h.items()
                if isinstance(v, (str, int, float, bool, type(None)))}
        md.setData("application/x-nvshen-partner",
                   _j.dumps(slim, ensure_ascii=False).encode("utf-8"))
        drag.setMimeData(md)
        # 拖拽时显示头像
        pm = None
        try:
            import content_view as CV
            pm = CV.avatar_pixmap(h.get("bid"), 56)
        except Exception:
            pm = None
        if pm and not pm.isNull():
            drag.setPixmap(pm)
        drag.exec_(QtCore.Qt.CopyAction)


class FormationView(QtWidgets.QWidget):
    """★ 战前布阵（仿照游戏）。"""

    def __init__(self, owner):
        super().__init__()
        self.owner = owner
        self.heroes = []         # 拥有的伙伴（11000）
        self.cur = {}            # order -> hero
        self.modes = []          # 玩法列表
        self._generation = 0
        self._busy = False
        self._base = None
        self._teams = []
        self._source = None
        self._active_hallows = []
        self._team_index = 0
        self._controls = []
        self.last_result = None
        self._build()
        self.cb_mode.currentIndexChanged.connect(self._mode_changed)
        self._set_editable()

    # ------------------------------------------------------------
    def _build(self):
        v = QtWidgets.QVBoxLayout(self)
        v.setSpacing(6)

        # ---- 顶部：玩法 + 阵法 + 操作 ----
        h = QtWidgets.QHBoxLayout()
        h.addWidget(QtWidgets.QLabel("玩法"))
        self.cb_mode = QtWidgets.QComboBox()
        self.cb_mode.setMinimumWidth(180)
        self.cb_mode.setToolTip("要布阵的玩法（46 个）")
        h.addWidget(self.cb_mode, 1)
        h.addWidget(QtWidgets.QLabel("队伍"))
        self.cb_team = QtWidgets.QComboBox()
        self.cb_team.currentIndexChanged.connect(self._team_changed)
        h.addWidget(self.cb_team)
        self.btn_query = QtWidgets.QPushButton("查阵容")
        self.btn_query.clicked.connect(self.refresh)
        h.addWidget(self.btn_query)
        self.btn_stop = QtWidgets.QToolButton()
        self.btn_stop.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_BrowserStop))
        self.btn_stop.setToolTip("停止布阵操作")
        self.btn_stop.clicked.connect(self.request_stop_work)
        h.addWidget(self.btn_stop)
        v.addLayout(h)
        h = QtWidgets.QHBoxLayout()
        h.addWidget(QtWidgets.QLabel("阵法"))
        self.cb_form = QtWidgets.QComboBox()
        self.cb_form.setMinimumWidth(120)
        self.cb_form.setToolTip("12 种阵法（照搬游戏 formation_data.lua）")
        self.cb_form.currentIndexChanged.connect(self._on_form_change)
        h.addWidget(self.cb_form)

        # ★★ 星舰（圣器）选择 —— 对应游戏的
        #   `hero/view/form/form_hallows_select_panel.lua`（「星艦選擇界面」）
        #
        #   游戏里布阵面板有这个子面板，我原来**漏了** ⇒ 只能靠参数传
        #   `hallows_id`，界面上选不了。
        #
        #   数据来源（实测）：`24100 {}` → `{hallows:[{id,step,...}]}`
        #   **列表里有哪个 id 就说明哪个已激活**。
        #   实测账号：已激活 [1,2,3,4,5]，未激活 [6] 諾亞方舟。
        h.addWidget(QtWidgets.QLabel("星舰"))
        self.cb_hallows = QtWidgets.QComboBox()
        self.cb_hallows.setMinimumWidth(110)
        self.cb_hallows.setToolTip(
            "当前已激活的星舰；保存前会重新核对激活状态")
        h.addWidget(self.cb_hallows)
        b_hs = QtWidgets.QPushButton("刷星舰")
        b_hs.setToolTip("发 24100 重新查已激活的星舰")
        b_hs.clicked.connect(lambda: self.refresh_hallows(True))
        self.btn_hallows = b_hs
        h.addWidget(b_hs)

        b1 = self.btn_query
        self.btn_auto = QtWidgets.QPushButton("★ 一键布阵")
        self.btn_auto.setStyleSheet("font-weight:bold;")
        self.btn_auto.setToolTip(
            "照搬游戏的算法：按 星级→战力→等级 降序，\n"
            "依次取没上阵的填满空位（adventure_form_window.lua:157）")
        self.btn_auto.clicked.connect(self.auto_lineup)
        h.addWidget(self.btn_auto)
        b3 = QtWidgets.QPushButton("保存")
        b3.setToolTip("把阵容写回游戏（会真的改）")
        b3.clicked.connect(self.save)
        self.btn_save = b3
        h.addWidget(b3)
        b4 = QtWidgets.QPushButton("清空")
        b4.clicked.connect(self._clear)
        self.btn_clear = b4
        h.addWidget(b4)
        # ★ 给按钮配游戏图标（素材 agent 从 common 图集切出）
        try:
            import theme as TH
            for btn, ic_name in ((b1, "search"), (self.btn_auto, "play"),
                                 (b3, "check")):
                ic = TH.icon(ic_name, (14, 14))
                if not ic.isNull():
                    btn.setIcon(ic)
                    btn.setIconSize(QtCore.QSize(14, 14))
        except Exception:
            pass
        v.addLayout(h)

        # ---- 中部：战场 + 伙伴列表 ----
        mid = QtWidgets.QHBoxLayout()
        self.board = FormationBoard()
        self.board.slot_clicked.connect(self._on_slot_click)
        # ★ 拖拽三个信号
        self.board.slot_dropped.connect(self._on_drop_partner)
        self.board.slot_swap.connect(self._on_swap)
        self.board.slot_removed.connect(self._on_remove_slot)
        mid.addWidget(self.board, 3)

        # 伙伴列表（可搜索 + ★ 可拖拽）
        right = QtWidgets.QVBoxLayout()
        right.addWidget(QtWidgets.QLabel(
            "我的伙伴（★ 拖到阵位 / 或点阵位后双击）"))
        self.ed_filter = QtWidgets.QLineEdit()
        self.ed_filter.setPlaceholderText("搜索名字 / bid / 星级")
        self.ed_filter.textChanged.connect(self._fill_partners)
        right.addWidget(self.ed_filter)
        self.ls_partner = PartnerList()
        self.ls_partner.setMinimumWidth(230)
        self.ls_partner.itemDoubleClicked.connect(self._on_partner_dbl)
        right.addWidget(self.ls_partner, 1)
        mid.addLayout(right, 2)
        v.addLayout(mid, 1)

        # ---- 底部：状态 ----
        self.lb = QtWidgets.QLabel("点「查阵容」开始")
        self.lb.setStyleSheet("color:#666;")
        v.addWidget(self.lb)
        self.txt = QtWidgets.QPlainTextEdit()
        self.txt.setReadOnly(True)
        self.txt.setMaximumHeight(76)
        self.txt.setFont(QtGui.QFont("Consolas", 9))
        v.addWidget(self.txt)

        self._load_forms()
        self._load_modes()

    # ------------------------------------------------------------
    def _load_forms(self):
        """填阵法下拉（12 种）。"""
        self.cb_form.clear()
        try:
            import formation_data as FD
            for f in sorted(FD.load().values(),
                            key=lambda x: (x["slots"], x["order"])):
                self.cb_form.addItem(
                    f"{f['name']}（{f['slots']}人 需{f['need_lev']}级）",
                    f["type"])
        except Exception as e:
            self.cb_form.addItem(f"（阵法加载失败 {e}）", 0)

    def _load_modes(self):
        """填玩法下拉（46 个，从 `probe_formation.MODES` 取）。

        ★ `probe_formation.list_modes()` 是**打印**函数（返回 None），
          所以这里直接读它的 `MODES` 字典。
        """
        self.cb_mode.clear()
        try:
            import probe_formation as PF
            ms = getattr(PF, "MODES", {}) or {}
            for key, info in ms.items():
                nm = (info or {}).get("label") or (info or {}).get("name") or "未命名玩法"
                self.cb_mode.addItem(nm, key)
            if not ms:
                raise RuntimeError("MODES 为空")
        except Exception:
            for key, label in (
                    ("arena", "競技場"), ("elitematch", "段位賽"),
                    ("ladder", "跨服天梯"), ("guildwar", "公會戰"),
                    ("practise", "試煉之塔"), ("startower", "通天塔"),
                    ("endless", "無盡試煉")):
                self.cb_mode.addItem(label, key)

    def _cur_form(self):
        try:
            import formation_data as FD
            return FD.by_type(self.cb_form.currentData())
        except Exception:
            return None

    def _on_form_change(self):
        f = self._cur_form()
        self.board.set_formation(f)
        self._renumber()
        self.board.set_heroes(self.cur)
        # ★ 换阵法后**立刻刷新状态栏**（否则还显示旧阵法的 N/M）
        self._update_power()
        if self._editable():
            self._capture_team()

    def _renumber(self):
        """换阵法后，把现有阵容按顺序重排到新阵位。"""
        f = self._cur_form()
        if not f:
            return
        n = f["slots"]
        vals = [self.cur[k] for k in sorted(self.cur) if self.cur[k]]
        self.cur = {}
        for i, h in enumerate(vals[:n]):
            self.cur[i + 1] = h

    # ------------------------------------------------------------
    def _on_slot_click(self, order):
        """点阵位 → 记录为当前目标，提示去右边选伙伴。"""
        if not self._editable():
            return
        self._sel_order = order
        w = self.board.slots.get(order)
        h = (w.hero if w else None)
        nm = ""
        if h:
            try:
                import gamedata as GD
                nm = GD.partner_name(h.get("bid"))
            except Exception:
                nm = ""
        self.lb.setText(f"已选阵位 {order}（{row_of(w.cell) if w else ''}）"
                        f"{'：' + str(nm) if nm else '（空）'}"
                        f" —— 在右边双击伙伴加入 / 或再点一次移除")
        # 再点同一格 = 移除
        if getattr(self, "_last_order", None) == order and h:
            self.cur.pop(order, None)
            self.board.set_heroes(self.cur)
            self._capture_team()
            self._fill_partners()
            self.lb.setText(f"已从阵位 {order} 移除")
        self._last_order = order

    def _on_partner_dbl(self, item):
        """双击伙伴 → 加到当前阵位（原有方式，保留）。"""
        if not self._editable():
            return
        h = item.data(QtCore.Qt.UserRole)
        if not h:
            return
        order = getattr(self, "_sel_order", None)
        if order is None:
            # 没选阵位 → 找第一个空位
            f = self._cur_form()
            if not f:
                return
            for o in range(1, f["slots"] + 1):
                if not self.cur.get(o):
                    order = o
                    break
            if order is None:
                self.lb.setText("阵位已满 —— 先点一个阵位替换")
                return
        self._place(order, h)

    # ---------- ★ 拖拽三个动作 ----------
    def _place(self, order, hero):
        """把伙伴放到某阵位（**去重** —— 同一伙伴不能上两次，游戏也这么判）。"""
        if not self._editable() or order not in self.board.slots or not isinstance(hero, dict):
            return
        identity = self._identity(hero)
        hero = next((row for row in self.heroes if self._identity(row) == identity), None)
        if hero is None:
            return
        if any((row.get("flag", 0), row["id"]) == identity
               for i, team in enumerate(self._teams) if i != self._team_index for row in team["pos_info"]):
            self.lb.setText("该伙伴已在另一支队伍中，未重复上阵")
            return
        if any(h["bid"] == hero["bid"] and self._identity(h) != identity
               for o, h in self.cur.items() if o != order):
            self.lb.setText("同一队伍不能重复上阵同种伙伴")
            return
        # 若该伙伴已在别的阵位 → 先摘掉（等价于「移动」）
        for o, h in list(self.cur.items()):
            if h and self._identity(h) == identity and o != order:
                self.cur.pop(o, None)
        self.cur[order] = hero
        self.board.set_heroes(self.cur)
        self._update_power()
        self._fill_partners()
        self._capture_team()
        return True

    def _on_drop_partner(self, order, hero):
        """★ 从伙伴列表拖进阵位。"""
        if not hero:
            return
        if not self._place(order, hero):
            return
        nm = ""
        try:
            import gamedata as GD
            nm = GD.partner_name(hero.get("bid"))
        except Exception:
            nm = ""
        self.lb.setText(f"★ 已拖入阵位 {order}：{nm or hero.get('bid')}")

    def _on_swap(self, src, dst):
        """★ 阵位之间拖拽：目标是空的 ⇒ **移动**；两边都有 ⇒ **互换**。"""
        if not self._editable() or src not in self.board.slots or dst not in self.board.slots:
            return
        a, b = self.cur.get(src), self.cur.get(dst)
        if a is None and b is None:
            return
        if b is None:
            self.cur.pop(src, None)
        else:
            self.cur[src] = b
        if a is None:
            self.cur.pop(dst, None)
        else:
            self.cur[dst] = a
        self.board.set_heroes(self.cur)
        self._update_power()
        self._fill_partners()
        self._capture_team()
        # ★ 消息要区分「移动」和「互换」（之前都写「已互换」，不准确）
        if a is not None and b is not None:
            self.lb.setText(f"★ 阵位 {src} ↔ {dst} 已互换")
        else:
            frm, to = (src, dst) if a is not None else (dst, src)
            self.lb.setText(f"★ 已从阵位 {frm} 移到阵位 {to}")

    def _on_remove_slot(self, order):
        """★ 拖到战场空白 = 下阵。"""
        if not self._editable():
            return
        if self.cur.pop(order, None):
            self.board.set_heroes(self.cur)
            self._update_power()
            self._fill_partners()
            self._capture_team()
            self.lb.setText(f"★ 已从阵位 {order} 移除（拖出去了）")

    def _update_power(self):
        """显示总战力（照搬游戏 updateFightPower）。"""
        tot = 0
        n = 0
        for h in self.cur.values():
            if not h:
                continue
            n += 1
            try:
                tot += int(h.get("power") or h.get("fight_power") or 0)
            except (TypeError, ValueError):
                pass
        f = self._cur_form()
        slots = f["slots"] if f else "?"
        # ★ 按排统计（前排/中排/后排各几人）—— 游戏里也这么看
        rows = {"前排": 0, "中排": 0, "后排": 0}
        if f:
            for c in (f.get("pos_list") or []):
                w = self.board.slots.get(c["order"])
                if w and self.cur.get(c["order"]):
                    rows[row_of(w.cell)] = rows.get(row_of(w.cell), 0) + 1
        rs = " ".join(f"{k}{v}" for k, v in rows.items() if v)
        self.lb.setText(f"阵法「{f['name'] if f else '?'}」"
                        f"上阵 {n}/{slots} 人，总战力 {tot:,}"
                        + (f"　{rs}" if rs else ""))

    # ------------------------------------------------------------
    def _fill_partners(self):
        """填伙伴列表（带搜索）。"""
        kw = self.ed_filter.text().strip().lower()
        self.ls_partner.clear()
        gd = None
        try:
            import gamedata as _gd
            gd = _gd
        except Exception:
            pass
        for h in self.heroes:
            bid = h.get("bid")
            nm = ""
            if gd:
                try:
                    nm = gd.partner_name(bid)
                except Exception:
                    nm = ""
            star = h.get("star") or 0
            pw = h.get("power") or h.get("fight_power") or 0
            txt = f"{nm}（{bid}）{star}星 {pw:,}"
            if kw and kw not in txt.lower():
                continue
            it = QtWidgets.QListWidgetItem(txt)
            it.setData(QtCore.Qt.UserRole, h)
            # ★ 品质珠做图标（灰→绿→蓝→紫→金→红）—— 游戏味
            try:
                import theme as TH
                q = int(h.get("quality") or h.get("q") or star // 3 or 0)
                q = max(0, min(5, q))
                pm = TH.icon_pixmap(f"q{q}", (20, 20))
                if pm and not pm.isNull():
                    it.setIcon(QtGui.QIcon(pm))
            except Exception:
                pass
            # ★ 已在阵上的标绿
            on = any(self._identity(x) == self._identity(h)
                     for x in self.cur.values())
            if on:
                it.setForeground(QtGui.QColor("#0a7d20"))
            self.ls_partner.addItem(it)

    @staticmethod
    def _identity(hero):
        return (hero.get("flag", 0), hero.get("partner_id"))

    def source_current(self):
        bot = self.owner.get_bot()
        if bot is None or self._source is None:
            return False
        cli = getattr(bot, "cli", None)
        identity = tuple((getattr(bot, "role", {}) or {}).get(key) for key in ("rid", "srv_id", "name"))
        return (self._source[0] is bot and self._source[1] is cli
                and self._source[2] is getattr(cli, "sock", None)
                and self._source[3:] == (identity, self.cb_mode.currentData()))

    def _editable(self):
        return bool(not self._busy and self._base and self._teams and self.source_current()
                    and self._base["kind"] != "adventure")

    def _set_editable(self):
        editable = self._editable()
        for widget in (self.cb_form, self.cb_hallows, self.cb_team, self.board,
                       self.ls_partner, self.btn_auto, self.btn_clear, self.btn_save):
            widget.setEnabled(editable)
        self.btn_hallows.setEnabled(bool(self._base and self.source_current() and not self._busy))
        self.btn_stop.setEnabled(self._busy)

    def _mode_changed(self):
        self.request_stop_work()
        self._base, self._source, self._teams, self.cur, self.heroes = None, None, [], {}, []
        self.cb_team.clear()
        self._active_hallows = []
        self.cb_hallows.clear()
        self.board.set_heroes({})
        self._fill_partners()
        self._set_editable()
        self.lb.setText("玩法已切换，请查询当前阵容")

    def _capture_team(self):
        if not self._base or not self._teams or not 0 <= self._team_index < len(self._teams):
            return
        flags = self._base["kind"] == "planes"
        team = self._teams[self._team_index]
        team["formation_type"], team["hallows_id"] = self.cb_form.currentData(), self.cur_hallows()
        team["pos_info"] = [
            dict({"pos": order, "id": hero["partner_id"]},
                 **({"flag": hero["flag"]} if flags else {}))
            for order, hero in sorted(self.cur.items())]

    def _team_changed(self, index):
        if not self._editable() or not 0 <= index < len(self._teams):
            return
        self._capture_team()
        self._team_index = index
        self._show_team()

    def _show_team(self):
        if not self._teams:
            self.cur = {}
            self.board.set_formation(None)
            return
        team = self._teams[self._team_index]
        self.cb_form.blockSignals(True)
        self.cb_form.setCurrentIndex(self.cb_form.findData(team["formation_type"]))
        self.cb_form.blockSignals(False)
        self._fill_hallows(team["hallows_id"])
        self.board.set_formation(self._cur_form())
        by_id = {self._identity(hero): hero for hero in self.heroes}
        self.cur = {}
        for row in team["pos_info"]:
            ident = (row.get("flag", 0), row["id"])
            self.cur[row["pos"]] = by_id.get(ident, {
                "partner_id": row["id"], "flag": ident[0], "bid": 0, "star": 0,
                "power": 0, "name": "当前伙伴"})
        self._sel_order = self._last_order = None
        self.board.set_heroes(self.cur)
        self._update_power()
        self._fill_partners()

    def _fill_hallows(self, selected):
        import formation_runtime as F
        self.cb_hallows.blockSignals(True)
        self.cb_hallows.clear()
        self.cb_hallows.addItem("不带星舰", 0)
        for row in self._active_hallows:
            self.cb_hallows.addItem(f"{row['name']}（阶{row['step']}）", row["id"])
        if selected and self.cb_hallows.findData(selected) < 0:
            self.cb_hallows.addItem(F.hallows_names().get(selected, f"星舰 {selected}") + "（当前配置）", selected)
        self.cb_hallows.setCurrentIndex(max(0, self.cb_hallows.findData(selected)))
        self.cb_hallows.blockSignals(False)

    def has_active_work(self):
        return self._busy

    def request_stop_work(self):
        self._generation += 1
        self._base = None
        host = getattr(self.owner, "operation_owner", None)
        if self._busy and host is not None:
            host.on_stop()
        self._set_editable()
        return not self._busy

    def _request(self, action, plan=None):
        host = getattr(self.owner, "operation_owner", None)
        if host is None:
            self.lb.setText("请从已登录的主窗口打开布阵页面")
            return False
        return host._start_formation_editor_operation(self, action, plan)

    def operation_started(self, action):
        self._action, self._busy, self.last_result = action, True, None
        self._controls = [(widget, widget.isEnabled()) for widget in
                          (self.cb_mode, self.btn_query, self.ed_filter)]
        for widget, _ in self._controls:
            widget.setEnabled(False)
        self.owner.set_formation_busy(True)
        self._set_editable()
        self.lb.setText("正在核对并保存阵容…" if action == "editor_save" else "正在查询布阵数据…")

    def operation_finished(self, result, snapshot, worker):
        self._busy = False
        self.last_result = result
        for widget, enabled in self._controls:
            widget.setEnabled(enabled)
        self._controls = []
        self.owner.set_formation_busy(False)
        if result and result.ok and snapshot is not None and worker is not None:
            self.apply_snapshot(snapshot, worker)
            if worker.action == "editor_save":
                self.lb.setText(result.detail)
        else:
            self._base = None
            self.lb.setText("布阵未完成：" + (result.detail if result else "未收到结果"))
        self._set_editable()

    def apply_snapshot(self, snapshot, worker, action=None):
        action = action or worker.action
        self._source = (worker.bot, worker.client, worker.socket, worker.identity, worker.mode)
        if action == "editor_hallows":
            selected = self.cur_hallows()
            self._active_hallows = snapshot["hallows"]
            self._fill_hallows(selected)
            self.lb.setText("已确认当前激活星舰")
        else:
            self._base = snapshot["current"]
            self._teams = deepcopy(self._base["teams"])
            if action == "editor_query":
                self.heroes = sorted(snapshot["heroes"], key=FD.sort_key)
                self._active_hallows = snapshot["hallows"]
                level = snapshot.get("level", 0)
                for index in range(self.cb_form.count()):
                    form = FD.by_type(self.cb_form.itemData(index))
                    self.cb_form.model().item(index).setEnabled(form["need_lev"] <= level)
            self.cb_team.blockSignals(True)
            self.cb_team.clear()
            for team in self._teams:
                self.cb_team.addItem(f"第 {team['order']} 队", team["order"])
            self._team_index = 0
            self.cb_team.setCurrentIndex(0)
            self.cb_team.blockSignals(False)
            self._show_team()
            if self._base["kind"] == "adventure":
                self.lb.setText("隕落迷宮队伍已查询；开启冒险请使用隕落迷宮页面")
                self.txt.setPlainText("\n".join(
                    f"伙伴 {row['id']} / 当前生命 {row['now_hp']}" for row in self._base["party"]))
            else:
                self.txt.setPlainText(f"{self._base['label']}：{len(self._teams)} 支队伍，"
                                      f"可用伙伴 {len(self.heroes)} 人")
        self._set_editable()

    # ------------------------------------------------------------
    def refresh_hallows(self, verbose=False):
        if self._busy or not self._base or not self.source_current():
            return False
        return self._request("editor_hallows")

    def cur_hallows(self):
        """当前选中的星舰 id（0 = 不带）。"""
        try:
            return int(self.cb_hallows.currentData() or 0)
        except Exception:
            return 0

    def refresh(self):
        if self._busy:
            return False
        self._generation += 1
        self._base = None
        self._set_editable()
        return self._request("editor_query")

    def auto_lineup(self):
        """★ 一键布阵（照搬游戏算法）。"""
        if not self._editable() or not self.heroes:
            self.lb.setText("先点「查阵容」拉伙伴列表")
            return
        f = self._cur_form()
        if not f:
            return
        try:
            import formation_data as FD
            used = {(row.get("flag", 0), row["id"]) for i, team in enumerate(self._teams)
                    if i != self._team_index for row in team["pos_info"]}
            picked, bids = [], set()
            for hero in sorted(self.heroes, key=FD.sort_key):
                if self._identity(hero) in used or hero["bid"] in bids:
                    continue
                bids.add(hero["bid"])
                picked.append((f["pos_list"][len(picked)]["order"], hero))
                if len(picked) == f["slots"]:
                    break
        except Exception as e:
            self.lb.setText(f"❌ {type(e).__name__}: {e}")
            return
        self.cur = {o: h for o, h in picked}
        self.board.set_heroes(self.cur)
        self._update_power()
        self._capture_team()
        self._fill_partners()
        self.lb.setText(self.lb.text() + "  ← 已按 星级→战力→等级 排序填入")

    def _clear(self):
        if not self._editable():
            return
        self.cur = {}
        self.board.set_heroes(self.cur)
        self._update_power()
        self._capture_team()
        self._fill_partners()

    def save(self):
        """保存阵容（会真的改游戏）。"""
        if not self._editable():
            return False
        f = self._cur_form()
        if not f:
            return
        n = len([1 for h in self.cur.values() if h])
        if not n:
            self.lb.setText("阵容是空的")
            return
        self._capture_team()
        import formation_runtime as F
        try:
            plan = F.validate_plan({"mode": self._base["mode"], "base": self._base,
                                    "target": self._teams},
                                   self._base["mode"], allow_settings=True)
        except ValueError as error:
            self.lb.setText(str(error))
            return False
        generation, source = self._generation, self._source
        ans = QtWidgets.QMessageBox.question(
            self, "确认保存",
            f"保存 {len(self._teams)} 支队伍，当前编辑队伍 {n} 人？\n\n"
            f"玩法：{self.cb_mode.currentText()}\n"
            f"阵法：{f['name']}（{f['slots']}人）\n"
            f"星舰：{self.cb_hallows.currentText()}\n\n"
            "★ 这会真的改变游戏里的阵容",
            QtWidgets.QMessageBox.Yes | QtWidgets.QMessageBox.No, QtWidgets.QMessageBox.No)
        if ans != QtWidgets.QMessageBox.Yes:
            return False
        if (generation != self._generation or self._source is not source
                or not self._editable() or self._teams != plan["target"]):
            return False
        self._base = None
        self._set_editable()
        return self._request("editor_save", plan)
