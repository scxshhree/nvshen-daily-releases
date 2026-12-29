#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★ 游戏内容页签 —— 复刻参考工具的内容浏览能力。

## 四个页签

```
┌─ 伙伴 ───────────────────────────────────────────────────┐
│ [搜索____] [排序: 战力▾]  共 356 个                        │
│ 名字        星级  等级  战力      阵营    觉醒  好感       │
│ 潮汐刺客     5    340   2423360   熔岩团  ★4    1200      │
│ ...                                                       │
├─ 背包 ───────────────────────────────────────────────────┤
│ [分类: 全部▾] [搜索____]  共 412 种 / 98765 件             │
│ 名字           数量      分类     品质                     │
│ 基礎芯核        128      材料     蓝                       │
├─ 养成 ───────────────────────────────────────────────────┤
│ 选中伙伴 → 可升级项 + 材料需求                             │
├─ 布阵 ───────────────────────────────────────────────────┤
│ 位置网格 + 伙伴选择 + 保存                                 │
└──────────────────────────────────────────────────────────┘
```

## 设计原则

**优雅降级**：依赖的模块（`gamedata` / `probe_bag_full` / `probe_grow` /
`probe_formation`）可能还没做好 —— 缺了就在对应页签显示提示，不影响其它功能。

## 用法

```python
from content_view import ContentTabs
tabs = ContentTabs(parent, get_bot=lambda: self.bot, log=self.log)
tabs.refresh_all()
```
"""
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
except Exception:
    pass

from PyQt5 import QtCore, QtGui, QtWidgets  # noqa: E402

# 品质 -> 颜色（0普通 1精良 2稀有 3史诗 4传说 5神话）
QUALITY_COLOR = {
    0: "#888888", 1: "#1e8e3e", 2: "#1a73e8",
    3: "#a142f4", 4: "#e8710a", 5: "#d93025",
}
QUALITY_NAME = {0: "普通", 1: "精良", 2: "稀有", 3: "史诗", 4: "传说", 5: "神话"}

# ★ 头像缓存（bid -> QPixmap 或 None，避免重复读盘）
_AVATAR_CACHE = {}
AVATAR_DIR = os.path.join(HERE, "avatars_decoded")


def _avatar_dir():
    """★ 头像目录解析（**源码包 + EXE 两种环境都要能找到**）。

    优先级：
        ① `APP_DIR/avatars_decoded`（源码包 / 用户自己放的）
        ② `RES_DIR/avatars_decoded`（★ EXE 打包进去的 `sys._MEIPASS`）
        ③ `RES_DIR/headicon`（PyInstaller `--add-data` 目录形式的落点）

    ★ 为什么需要这个：`paths.APP_DIR` 在 EXE 下是 **exe 所在目录**（可写），
      而打包进去的资源在 `sys._MEIPASS`（只读临时目录）——
      不 fallback 的话 EXE 版**头像全空**（踩过）。
    """
    cands = [AVATAR_DIR]
    try:
        from paths import RES_DIR
        cands.append(os.path.join(RES_DIR, "avatars_decoded"))
        cands.append(os.path.join(RES_DIR, "headicon"))
        cands.append(os.path.join(RES_DIR))
    except Exception:
        pass
    for c in cands:
        if os.path.isdir(os.path.join(c, "res", "resource", "headicon")):
            return c
        if os.path.isdir(c) and any(f.endswith(".png")
                                    for f in os.listdir(c)[:50]):
            # 目录形式落点（直接是 headicon 内容）
            return c
    return AVATAR_DIR


def _avatar_file(bid):
    """找一个 bid 的头像文件（多路径兜底）。"""
    for d in _avatar_dir(), os.path.join(AVATAR_DIR, "res", "resource",
                                         "headicon"):
        p = os.path.join(d, "res", "resource", "headicon", f"{bid}.png")
        if os.path.exists(p):
            return p
        p2 = os.path.join(d, f"{bid}.png")
        if os.path.exists(p2):
            return p2
    return None


def avatar_pixmap(bid, size=40):
    """按伙伴 bid 取头像（解密后的 PNG）。

    ★ 头像资源路径（avatar_fetch agent 实测）：
        avatars_decoded/res/resource/headicon/{bid}.png
      CDN 上的图是加密的（`shiyuegame` + XXTEA），
      这里直接读已解密好的目录，读不到返回 None（不阻塞 UI）。
    """
    key = (bid, size)
    if key in _AVATAR_CACHE:
        return _AVATAR_CACHE[key]
    pm = None
    try:
        p = _avatar_file(bid)
        if p:
            pm = QtGui.QPixmap(p)
            if pm.isNull():
                pm = None
            else:
                pm = pm.scaled(size, size, QtCore.Qt.KeepAspectRatio,
                               QtCore.Qt.SmoothTransformation)
    except Exception:
        pm = None
    _AVATAR_CACHE[key] = pm
    return pm


def avatar_count():
    """已解密可用的头像数量。"""
    try:
        d = os.path.join(_avatar_dir(), "res", "resource", "headicon")
        if not os.path.isdir(d):
            d = _avatar_dir()
        return len([f for f in os.listdir(d) if f.endswith(".png")])
    except Exception:
        return 0


def _try_import(name):
    try:
        return __import__(name)
    except Exception:
        return None


class ContentWindow(QtWidgets.QDialog):
    """Keep a borrowed formation worker alive until it has truly finished."""

    def has_active_work(self):
        return bool(getattr(self, "tabs", None) and self.tabs.has_active_work())

    def request_stop_work(self):
        if getattr(self, "tabs", None):
            self.tabs.request_stop_work()
        return not self.has_active_work()

    def closeEvent(self, event):
        self._content_closing = True
        if self.has_active_work():
            self.request_stop_work()
            event.ignore()
            QtCore.QTimer.singleShot(100, self.close)
            return
        super().closeEvent(event)


class _UnavailableFormation(QtWidgets.QLabel):
    _generation = 0

    def _mode_changed(self):
        pass

    def refresh(self):
        return False

    def has_active_work(self):
        return False

    def request_stop_work(self):
        return True


class ContentTabs(QtWidgets.QTabWidget):
    """游戏内容页签集合（伙伴 / 背包 / 养成 / 布阵）。"""

    def __init__(self, parent=None, get_bot=None, log=None, operation_owner=None):
        super().__init__(parent)
        self.get_bot = get_bot or (lambda: None)
        self.log = log or (lambda s: None)
        self.operation_owner = operation_owner
        self._formation_controls = []
        self._content_controls = []
        self._query_busy = False
        self._query_generation = 0
        self._source = None
        self._roster_snapshot = None
        self.last_result = None
        self.partners = []          # 伙伴缓存
        self.items = []             # 背包缓存
        self._build()

    # ================================================================
    def _build(self):
        self.p_partner = PartnerPanel(self)
        self.p_bag = BagPanel(self)
        self.p_grow = GrowPanel(self)
        self.p_codex = CodexPanel(self)
        self.p_sched = SchedulePanel(self)
        self.p_battle = BattlePanel(self)
        self.p_acct = AccountPanel(self)
        self.p_act = ActivityPanel(self)
        # ★★ 布阵页：用「战前布阵」（仿照游戏的 9 宫格），
        #    退化到旧的表格编辑器（formation_view 缺了时）
        try:
            from formation_view import FormationView
            self.p_form = FormationView(self)
        except Exception as error:
            self.p_form = _UnavailableFormation("布阵页面未就绪：" + type(error).__name__)
        # ★★★ 宝石秘境页：玩家列表 + 一键锁定（用户要求）
        #

        #   「锁定仇人的话，是不是可以显示一个 当前房间内宝石秘境玩家列表，
        #     写上ID（外显名字）和nemesis_id，到时候锁头就写人家的内置id锁头打
        #     然后这个宝石秘境有五个房间，你确定都能扫一遍了是吧，
        #     共计5个高级坑，15个中级坑」
        #   「那就都做一下，max上限也拉大一点」
        try:
            from gemrealm_view import GemRealmPanel
            self.p_gem = GemRealmPanel(self)
        except Exception as _e:
            _lb = QtWidgets.QLabel(
                f"⚠️ 宝石秘境页加载失败：\n{type(_e).__name__}: {_e}\n\n"
                f"（需要 gemrealm_view.py；其它页签不受影响）")
            _lb.setAlignment(QtCore.Qt.AlignCenter)
            _lb.setWordWrap(True)
            self.p_gem = _lb
        self.addTab(self.p_partner, "伙伴")
        self.addTab(self.p_bag, "背包")
        self.addTab(self.p_grow, "养成")
        self.addTab(self.p_form, "布阵")
        self.addTab(self.p_gem, "★ 宝石秘境")
        self.addTab(self.p_codex, "图鉴")
        self.addTab(self.p_sched, "日程")
        self.addTab(self.p_battle, "战报")
        self.addTab(self.p_acct, "账号")
        # Activity browsing lives in Main's inline workspace.
        # 选中伙伴时联动养成页
        self.p_partner.selected = self._on_partner_selected

    def _on_partner_selected(self, partner):
        self.p_grow.set_partner(partner)

    # ================================================================
    def refresh_all(self):
        return self.request_refresh("all")

    def refresh_partners(self):
        return self.request_refresh("partners")

    def has_active_work(self):
        return self._query_busy or self.p_form.has_active_work()

    def source_current(self):
        bot = self.get_bot()
        if bot is None or self._source is None:
            return False
        client = getattr(bot, "cli", None)
        identity = tuple((getattr(bot, "role", {}) or {}).get(key) for key in ("rid", "srv_id", "name"))
        return (self._source[0] is bot and self._source[1] is client
                and self._source[2] is getattr(client, "sock", None) and self._source[3] == identity)

    def request_refresh(self, section, selected=None):
        if (self.has_active_work() or self._formation_controls
                or getattr(self.parentWidget(), "_content_closing", False)):
            return False
        if self.operation_owner is None:
            return False
        return self.operation_owner._start_content_operation(self, section, selected)

    def request_stop_work(self):
        if self._query_busy:
            self._query_generation += 1
            if self.operation_owner is not None:
                self.operation_owner.on_stop()
        elif self.p_form.has_active_work():
            self.p_form.request_stop_work()
        return not self.has_active_work()

    def clear_source(self):
        self._source = None
        self._roster_snapshot = None
        self.partners, self.items = [], []
        self.p_partner.partners, self.p_bag.items = [], []
        self.p_partner._apply_filter()
        self.p_bag._apply()
        self.p_grow.apply_partner(None)
        self.p_form._mode_changed()

    def invalidate_roster(self, text):
        self._roster_snapshot = None
        self.p_grow.apply_partner(None)
        self.p_grow.lb_snapshot.setText(text)

    def operation_started(self, section):
        self._query_busy, self.last_result = True, None
        controls = [self.tabBar()] + [self.widget(i) for i in range(self.count())]
        parent = self.parentWidget()
        controls.extend(getattr(parent, "refresh_controls", []))
        self._content_controls = [(widget, widget.isEnabled()) for widget in controls]
        for widget, _ in self._content_controls:
            widget.setEnabled(False)
        if getattr(parent, "stop_button", None) is not None:
            parent.stop_button.setEnabled(True)

    def operation_finished(self, result, snapshot, worker):
        self._query_busy = False
        self.last_result = result
        for widget, enabled in self._content_controls:
            widget.setEnabled(enabled)
        self._content_controls = []
        parent = self.parentWidget()
        if getattr(parent, "stop_button", None) is not None:
            parent.stop_button.setEnabled(False)
        if not result or not result.ok or snapshot is None or worker is None:
            if worker is not None and worker.roster is not None and worker.roster.failure is not None:
                self.invalidate_roster(str(worker.roster.failure))
            return
        self._source = (worker.bot, worker.client, worker.socket, worker.identity)
        if "roster" in snapshot:
            self._roster_snapshot = snapshot["roster"]
        if "partners" in snapshot:
            self.partners = snapshot["partners"]
            self.p_partner.partners = self.partners
            self.p_partner._apply_filter()
            previous = self.p_grow.partner or {}
            selected = next((row for row in self.partners
                             if row["partner_id"] == previous.get("partner_id")
                             and row["bid"] == previous.get("bid")), None)
            self.p_grow.apply_partner(selected, preserve=(
                worker.section == "partner_detail" and selected == previous))
        if "items" in snapshot:
            self.items = snapshot["items"]
            self.p_bag.set_snapshot(snapshot["bags"], self.items)
        if "formation" in snapshot:
            self.p_form.apply_snapshot(snapshot["formation"], worker, action="editor_query")
        if "selected" in snapshot:
            self.p_grow.apply_partner(snapshot["selected"], preserve=(
                worker.section == "partner_detail" and snapshot["selected"] == self.p_grow.partner))
        if "plan" in snapshot:
            self.p_grow.apply_plan(snapshot["plan"])
        if "detail" in snapshot:
            import json
            self.p_grow.txt.setPlainText(json.dumps(snapshot["detail"], ensure_ascii=False, indent=1))
        if "rosterInfo" in snapshot:
            self.p_grow.set_freshness(snapshot["rosterInfo"], snapshot.get("inventoryReadAt"),
                                     snapshot.get("detailReadAt"))

    def set_formation_busy(self, busy):
        if busy and not self._formation_controls:
            controls = [self.tabBar()]
            controls.extend(self.widget(i) for i in range(self.count()) if self.widget(i) is not self.p_form)
            parent = self.parentWidget()
            if parent is not None:
                controls.extend(getattr(parent, "refresh_controls", []))
            self._formation_controls = [(widget, widget.isEnabled()) for widget in controls]
            for widget, _ in self._formation_controls:
                widget.setEnabled(False)
            if getattr(parent, "stop_button", None) is not None:
                parent.stop_button.setEnabled(True)
        elif not busy:
            for widget, enabled in self._formation_controls:
                widget.setEnabled(enabled)
            self._formation_controls = []
            parent = self.parentWidget()
            if getattr(parent, "stop_button", None) is not None:
                parent.stop_button.setEnabled(False)


# ====================================================================
# 伙伴
# ====================================================================
class PartnerPanel(QtWidgets.QWidget):
    """伙伴列表（名字 / 星级 / 等级 / 战力 / 阵营 / 觉醒 / 好感）。"""

    def __init__(self, owner):
        super().__init__()
        self.owner = owner
        self.selected = None
        self.partners = []
        self._build()

    def _build(self):
        v = QtWidgets.QVBoxLayout(self)
        v.setSpacing(5)

        h = QtWidgets.QHBoxLayout()
        self.ed_search = QtWidgets.QLineEdit()
        self.ed_search.setPlaceholderText("搜索名字 / ID")
        self.ed_search.textChanged.connect(self._apply_filter)
        h.addWidget(self.ed_search, 2)
        h.addWidget(QtWidgets.QLabel("排序"))
        self.cb_sort = QtWidgets.QComboBox()
        for k, lbl in (("power", "战力"), ("star", "星级"),
                       ("lev", "等级"), ("bid", "ID")):
            self.cb_sort.addItem(lbl, k)
        self.cb_sort.currentIndexChanged.connect(self._apply_filter)
        h.addWidget(self.cb_sort)
        b = QtWidgets.QPushButton("刷新")
        b.clicked.connect(self.refresh)
        self.btn_refresh = b
        h.addWidget(b)
        v.addLayout(h)

        self.lb = QtWidgets.QLabel("未加载")
        self.lb.setStyleSheet("color:#666;")
        v.addWidget(self.lb)

        self.tb = QtWidgets.QTableWidget(0, 7)
        self.tb.setHorizontalHeaderLabels(
            ["名字", "星级", "等级", "战力", "阵营", "觉醒", "好感"])
        self.tb.horizontalHeader().setStretchLastSection(True)
        self.tb.setColumnWidth(0, 150)
        for c, w in ((1, 50), (2, 50), (3, 90), (4, 80), (5, 50), (6, 60)):
            self.tb.setColumnWidth(c, w)
        self.tb.verticalHeader().setVisible(False)
        self.tb.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        self.tb.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        self.tb.itemSelectionChanged.connect(self._on_select)
        v.addWidget(self.tb, 1)

    # ----------------------------------------------------------
    def refresh(self):
        return self.owner.request_refresh("partners")

    def _apply_filter(self):
        kw = self.ed_search.text().strip().lower()
        key = self.cb_sort.currentData() or "power"
        rows = list(self.partners)
        if kw:
            gd = _try_import("gamedata")
            out = []
            for p in rows:
                nm = p.get("name", "")
                if not nm and gd and hasattr(gd, "partner_of"):
                    try:
                        nm = (gd.partner_of(p.get("bid")) or {}).get("name") or ""
                    except Exception:
                        nm = ""
                if kw in nm.lower() or kw in str(p.get("bid")) \
                        or kw in str(p.get("partner_id")):
                    out.append(p)
            rows = out
        try:
            rows.sort(key=lambda x: -(x.get(key) or 0))
        except Exception:
            pass

        gd = _try_import("gamedata")
        self.tb.blockSignals(True)
        self.tb.setUpdatesEnabled(False)
        self.tb.setRowCount(0)
        for p in rows:
            r = self.tb.rowCount()
            self.tb.insertRow(r)
            bid = p.get("bid")
            nm = p.get("name", "")
            camp = p.get("camp_name", "")
            if gd and hasattr(gd, "partner_of"):
                try:
                    info = gd.partner_of(bid) or {}
                    nm = nm or info.get("name") or ""
                    camp = camp or info.get("camp") or ""
                except Exception:
                    pass
            if not nm:
                nm = f"#{bid}"
            name_it = QtWidgets.QTableWidgetItem(nm)
            # ★ 有头像就贴上（avatar_fetch agent 已解密 116 个）
            pm = avatar_pixmap(bid, 34)
            if pm is not None:
                name_it.setIcon(QtGui.QIcon(pm))
            self.tb.setItem(r, 0, name_it)
            for c, k in ((1, "star"), (2, "lev"), (3, "power")):
                v = p.get(k)
                it = QtWidgets.QTableWidgetItem(
                    f"{v:,}" if k == "power" and isinstance(v, int) else str(v))
                if c == 1:
                    it.setForeground(QtGui.QColor("#e8710a"))
                self.tb.setItem(r, c, it)
            self.tb.setItem(r, 4, QtWidgets.QTableWidgetItem(str(camp)))
            self.tb.setItem(r, 5, QtWidgets.QTableWidgetItem(
                str(p.get("awaken") or p.get("awake_lev") or "")))
            self.tb.setItem(r, 6, QtWidgets.QTableWidgetItem(
                str(p.get("love_point") or p.get("cur_unlock_point") or "")))
            # 存原始数据
            self.tb.item(r, 0).setData(QtCore.Qt.UserRole, p)
        self.tb.setUpdatesEnabled(True)
        self.tb.blockSignals(False)

        self.lb.setText(f"共 {len(self.partners)} 个伙伴"
                        + (f"，筛选后 {len(rows)}" if kw else ""))

    def _on_select(self):
        rows = {i.row() for i in self.tb.selectedIndexes()}
        if not rows:
            return
        it = self.tb.item(sorted(rows)[0], 0)
        if it and self.selected:
            self.selected(it.data(QtCore.Qt.UserRole))


# ====================================================================
# 背包
# ====================================================================
class BagPanel(QtWidgets.QWidget):
    """背包（分类 + 中文名 + 数量）。"""

    CATS = ["全部", "道具", "装备", "宝石", "碎片", "材料", "其它"]

    def __init__(self, owner):
        super().__init__()
        self.owner = owner
        self.items = []
        self._build()

    def _build(self):
        v = QtWidgets.QVBoxLayout(self)
        v.setSpacing(5)

        h = QtWidgets.QHBoxLayout()
        h.addWidget(QtWidgets.QLabel("分类"))
        from panel_bag import BAG_ORDER, BAG_TITLES
        self.cb_bag = QtWidgets.QComboBox()
        self.cb_bag.addItem("全部背包", None)
        for key in BAG_ORDER:
            self.cb_bag.addItem(BAG_TITLES[key], key)
        self.cb_bag.currentIndexChanged.connect(self._apply)
        h.addWidget(self.cb_bag)
        self.cb_cat = QtWidgets.QComboBox()
        self.cb_cat.addItems(self.CATS)
        self.cb_cat.currentIndexChanged.connect(self._apply)
        h.addWidget(self.cb_cat)
        self.ed_search = QtWidgets.QLineEdit()
        self.ed_search.setPlaceholderText("搜索名字 / ID")
        self.ed_search.textChanged.connect(self._apply)
        h.addWidget(self.ed_search, 2)
        b = QtWidgets.QPushButton("刷新")
        b.clicked.connect(self.refresh)
        self.btn_refresh = b
        h.addWidget(b)
        v.addLayout(h)

        self.lb = QtWidgets.QLabel("未加载")
        self.lb.setStyleSheet("color:#666;")
        v.addWidget(self.lb)

        self.tb = QtWidgets.QTableWidget(0, 5)
        self.tb.setHorizontalHeaderLabels(["名字", "数量", "分类", "品质", "所在背包"])
        self.tb.horizontalHeader().setStretchLastSection(True)
        self.tb.setColumnWidth(0, 220)
        self.tb.setColumnWidth(1, 90)
        self.tb.setColumnWidth(2, 80)
        self.tb.verticalHeader().setVisible(False)
        self.tb.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        v.addWidget(self.tb, 1)

    def refresh(self):
        return self.owner.request_refresh("bag")

    def set_snapshot(self, bags, items):
        self.bags, self.items = bags, items
        keep = self.cb_cat.currentText()
        self.cb_cat.blockSignals(True)
        self.cb_cat.clear()
        self.cb_cat.addItems(["全部"] + sorted({row.get("cat") or "其它" for row in items}))
        index = self.cb_cat.findText(keep)
        self.cb_cat.setCurrentIndex(max(0, index))
        self.cb_cat.blockSignals(False)
        self._apply()

    def _apply(self):
        cat = self.cb_cat.currentText()
        bag_key = self.cb_bag.currentData()
        kw = self.ed_search.text().strip().lower()
        gd = _try_import("gamedata")

        def nm_of(it):
            if not isinstance(it, dict):
                return f"#{it}"
            bid = it.get("bid") or it.get("item_id")
            base = it.get("name") or f"#{bid}"
            if not it.get("name") and gd and hasattr(gd, "name_of"):
                try:
                    base = gd.name_of(bid) or base
                except Exception:
                    pass
            # ★ 义肢类（4xxxx）补部位（mapping 实测：type_lev = type_enchant）
            mp = _try_import("mapping")
            if mp and hasattr(mp, "equip_part_name"):
                try:
                    pt = mp.equip_part_name(bid)
                    if pt:
                        base = f"{base} [{pt}]"
                except Exception:
                    pass
            return base

        rows = []
        for it in self.items:
            if not isinstance(it, dict):
                continue
            nm = nm_of(it)
            c = it.get("cat") or it.get("category") or "其它"
            if bag_key is not None and it.get("bag_key") != bag_key:
                continue
            if cat != "全部" and cat != str(c):
                continue
            if kw and kw not in nm.lower() and kw not in str(it.get("bid")):
                continue
            rows.append((nm, it.get("quantity") or it.get("num")
                         or it.get("count") or 0, c,
                         it.get("quality"), it.get("bag", "")))
        rows.sort(key=lambda x: -(x[1] or 0))
        self.tb.setRowCount(0)
        self.tb.setUpdatesEnabled(False)
        for nm, num, c, q, bag in rows:
            r = self.tb.rowCount()
            self.tb.insertRow(r)
            self.tb.setItem(r, 0, QtWidgets.QTableWidgetItem(str(nm)))
            self.tb.setItem(r, 1, QtWidgets.QTableWidgetItem(f"{num:,}"))
            self.tb.setItem(r, 2, QtWidgets.QTableWidgetItem(str(c)))
            qi = QtWidgets.QTableWidgetItem(
                QUALITY_NAME.get(q, "") if isinstance(q, int) else "")
            if isinstance(q, int):
                qi.setForeground(QtGui.QColor(QUALITY_COLOR.get(q, "#333")))
            self.tb.setItem(r, 3, qi)
            self.tb.setItem(r, 4, QtWidgets.QTableWidgetItem(bag))
        self.tb.setUpdatesEnabled(True)
        self.lb.setText(f"共 {len(self.items)} 种"
                        + (f"，显示 {len(rows)}" if rows else "，无匹配"))


# ====================================================================
# 养成
# ====================================================================
class GrowPanel(QtWidgets.QWidget):
    """选中伙伴 → 显示养成项与材料需求。"""

    def __init__(self, owner):
        super().__init__()
        self.owner = owner
        self.partner = None
        self._inventory_read_at = None
        self._build()

    def _build(self):
        v = QtWidgets.QVBoxLayout(self)
        v.setSpacing(5)
        self.lb_top = QtWidgets.QLabel("在「伙伴」页选一个伙伴")
        self.lb_top.setStyleSheet("font-weight:bold;padding:4px;")
        v.addWidget(self.lb_top)
        self.lb_snapshot = QtWidgets.QLabel("尚未确认伙伴快照")
        self.lb_snapshot.setWordWrap(True)
        v.addWidget(self.lb_snapshot)

        self.tb = QtWidgets.QTableWidget(0, 5)
        self.tb.setHorizontalHeaderLabels(
            ["养成项", "当前", "下一级", "材料需求 / 缺什么", "说明"])
        self.tb.horizontalHeader().setStretchLastSection(True)
        self.tb.setColumnWidth(0, 80)
        self.tb.setColumnWidth(1, 60)
        self.tb.setColumnWidth(2, 60)
        self.tb.setColumnWidth(3, 300)
        self.tb.verticalHeader().setVisible(False)
        self.tb.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        v.addWidget(self.tb, 1)

        h = QtWidgets.QHBoxLayout()
        self.btn_plan = QtWidgets.QPushButton("刷新养成")
        self.btn_plan.clicked.connect(self._fill_plan)
        self.btn_plan.setEnabled(False)
        h.addWidget(self.btn_plan)
        b = QtWidgets.QPushButton("伙伴详情")
        b.clicked.connect(self.query_detail)
        self.btn_detail = b
        b.setEnabled(False)
        h.addWidget(b)
        h.addStretch(1)
        v.addLayout(h)

        self.txt = QtWidgets.QPlainTextEdit()
        self.txt.setReadOnly(True)
        self.txt.setMaximumHeight(140)
        self.txt.setFont(QtGui.QFont("Consolas", 9))
        v.addWidget(self.txt)

    def set_partner(self, p):
        if self.owner.has_active_work():
            return False
        self.apply_partner(p)
        return self._fill_plan()

    def apply_partner(self, p, preserve=False):
        self.partner = p
        if not preserve:
            self.tb.setRowCount(0)
            self._inventory_read_at = None
        self.txt.clear()
        self.btn_plan.setEnabled(p is not None)
        self.btn_detail.setEnabled(p is not None)
        if p is None:
            self.lb_top.setText("在「伙伴」页选一个伙伴")
            self.lb_snapshot.setText("尚未确认伙伴快照")
            return
        gd = _try_import("gamedata")
        nm = p.get("name", "")
        if not nm and gd and hasattr(gd, "partner_of"):
            try:
                nm = (gd.partner_of(p.get("bid")) or {}).get("name") or ""
            except Exception:
                pass
        self.lb_top.setText(
            f"{nm or '#' + str(p.get('bid'))}  "
            f"伙伴ID {p.get('partner_id')}  星级 {p.get('star')}  "
            f"等级={p.get('lev')}  战力={p.get('power')}")

    def set_freshness(self, info, inventory=None, detail=None):
        from datetime import datetime
        if inventory is not None:
            self._inventory_read_at = inventory
        label = "伙伴快照：" + datetime.fromisoformat(info["capturedAt"]).strftime("%H:%M:%S")
        if self._inventory_read_at is not None:
            label += "；库存：" + datetime.fromisoformat(self._inventory_read_at).strftime("%H:%M:%S")
        if detail is not None:
            label += "；属性：" + datetime.fromisoformat(detail).strftime("%H:%M:%S")
        self.lb_snapshot.setText(label)
        self.lb_snapshot.setToolTip(info["capturedAt"])

    def _fill_plan(self):
        if not self.partner:
            return False
        return self.owner.request_refresh("growth", {
            key: self.partner[key] for key in ("partner_id", "bid")})

    def apply_plan(self, rows):
        self.tb.setRowCount(0)
        # ★ 正式展示：养成项 / 当前 / 下一级 / 材料需求 / 状态
        for it in rows:
            r = self.tb.rowCount()
            self.tb.insertRow(r)
            name = str(it.get("name") or "")
            cur = str(it.get("cur") or "")
            nxt = str(it.get("next") or "")
            need = str(it.get("need") or "")
            note = str(it.get("note") or "")
            ok = it.get("ok")
            lack = it.get("lack") or []
            self.tb.setItem(r, 0, QtWidgets.QTableWidgetItem(name))
            self.tb.setItem(r, 1, QtWidgets.QTableWidgetItem(cur))
            self.tb.setItem(r, 2, QtWidgets.QTableWidgetItem(nxt))
            need_it = QtWidgets.QTableWidgetItem(
                need + (f"   缺: {lack}" if lack else ""))
            need_it.setForeground(QtGui.QColor(
                "#0a7d20" if ok else "#c02020"))
            self.tb.setItem(r, 3, need_it)
            if note:
                self.tb.setItem(r, 4, QtWidgets.QTableWidgetItem(note))

    def query_detail(self):
        if not self.partner:
            return False
        return self.owner.request_refresh("partner_detail", {
            key: self.partner[key] for key in ("partner_id", "bid")})


# ====================================================================
# 布阵
# ====================================================================
class FormationPanel(QtWidgets.QWidget):
    """阵容查看 / 编辑。"""

    def __init__(self, owner):
        super().__init__()
        self.owner = owner
        self.pos = {}          # pos -> partner_id
        self._build()

    def _build(self):
        v = QtWidgets.QVBoxLayout(self)
        v.setSpacing(5)
        self.lb = QtWidgets.QLabel("未加载 —— 点「查当前阵容」")
        self.lb.setStyleSheet("color:#666;")
        v.addWidget(self.lb)

        h = QtWidgets.QHBoxLayout()
        self.cb_cmd = QtWidgets.QComboBox()
        self.cb_cmd.setToolTip("选要操作哪个玩法的阵容（46 个）")
        h.addWidget(QtWidgets.QLabel("玩法"))
        h.addWidget(self.cb_cmd, 1)
        b1 = QtWidgets.QPushButton("查当前阵容")
        b1.clicked.connect(self.refresh)
        h.addWidget(b1)
        b2 = QtWidgets.QPushButton("保存")
        b2.setToolTip("把表格里的阵容写回游戏（会真的改）")
        b2.clicked.connect(self.save)
        h.addWidget(b2)
        b3 = QtWidgets.QPushButton("复制 JSON")
        b3.setToolTip("把当前阵容复制成 JSON（便于备份）")
        b3.clicked.connect(self._copy_json)
        h.addWidget(b3)
        v.addLayout(h)

        # ★ 阵容表格（位置可改、伙伴 ID 可改）
        self.tb = QtWidgets.QTableWidget(0, 4)
        self.tb.setHorizontalHeaderLabels(["位置", "伙伴ID", "名字", "来源"])
        self.tb.horizontalHeader().setStretchLastSection(True)
        self.tb.setColumnWidth(0, 50)
        self.tb.setColumnWidth(1, 90)
        self.tb.setColumnWidth(2, 170)
        v.addWidget(self.tb, 1)

        # ★ 从伙伴列表挑一个加进阵容
        h2 = QtWidgets.QHBoxLayout()
        h2.addWidget(QtWidgets.QLabel("加伙伴"))
        self.cb_partner = QtWidgets.QComboBox()
        self.cb_partner.setToolTip("从你拥有的伙伴里挑一个，加到下一个空位")
        self.cb_partner.setMinimumWidth(260)
        h2.addWidget(self.cb_partner, 1)
        b4 = QtWidgets.QPushButton("加入空位")
        b4.clicked.connect(self._add_partner)
        h2.addWidget(b4)
        b5 = QtWidgets.QPushButton("清空")
        b5.clicked.connect(self._clear)
        h2.addWidget(b5)
        v.addLayout(h2)

        self.txt = QtWidgets.QPlainTextEdit()
        self.txt.setReadOnly(True)
        self.txt.setMaximumHeight(100)
        self.txt.setFont(QtGui.QFont("Consolas", 9))
        v.addWidget(self.txt)

    # ----------------------------------------------------------
    def _load_partner_combo(self, bot):
        """把伙伴列表填进下拉（11000）。"""
        if self.cb_partner.count() > 0:
            return
        try:
            import task_feature as TF
            r = TF.make_r(bot, lambda s: None)
            d = r.send(11000, {}, secs=8)
            ps = (d or {}).get("partners") or []
            gd = _try_import("gamedata")
            for p in ps[:400]:
                pid, bid = p.get("partner_id"), p.get("bid")
                nm = ""
                if gd:
                    try:
                        nm = gd.partner_name(bid)
                    except Exception:
                        nm = ""
                self.cb_partner.addItem(
                    f"{nm} ({bid}) pid={pid} {p.get('star')}星",
                    (pid, bid, nm))
        except Exception:
            pass

    def _add_partner(self):
        """把下拉里选的伙伴加到下一个空位。"""
        data = self.cb_partner.currentData()
        if not data:
            return
        pid, bid, nm = data
        used = set()
        for r in range(self.tb.rowCount()):
            it = self.tb.item(r, 0)
            if it:
                try:
                    used.add(int(it.text()))
                except ValueError:
                    pass
        nxt = 1
        while nxt in used and nxt <= 6:
            nxt += 1
        if nxt > 6:
            self.lb.setText("⚠️ 6 个位置都满了（可先改「位置」列腾位）")
            return
        r_ = self.tb.rowCount()
        self.tb.insertRow(r_)
        self.tb.setItem(r_, 0, QtWidgets.QTableWidgetItem(str(nxt)))
        self.tb.setItem(r_, 1, QtWidgets.QTableWidgetItem(str(pid)))
        self.tb.setItem(r_, 2, QtWidgets.QTableWidgetItem(str(nm)))
        self.tb.setItem(r_, 3, QtWidgets.QTableWidgetItem("自有"))
        self.lb.setText(f"已把 {nm} 加到位置 {nxt} —— 记得点「保存」")

    def _clear(self):
        self.tb.setRowCount(0)
        self.lb.setText("已清空 —— 记得点「保存」")

    def _copy_json(self):
        import json
        out = []
        for r in range(self.tb.rowCount()):
            p, i = self.tb.item(r, 0), self.tb.item(r, 1)
            if p and i:
                out.append({"pos": p.text(), "id": i.text()})
        QtWidgets.QApplication.clipboard().setText(
            json.dumps(out, ensure_ascii=False))
        self.lb.setText("已复制到剪贴板")

    def _presets(self):
        """从 probe_formation.MODES 取全部可布阵玩法。"""
        mod = _try_import("probe_formation")
        if mod and hasattr(mod, "MODES"):
            out = []
            for key, info in mod.MODES.items():
                out.append((info.get("label") or key, key))
            return out
        # 退化：硬编码几个已知的
        return [("星际开拓", "planes"), ("天界副本(普通)", "heaven"),
                ("竞技场", "arena"), ("公会Boss", "guildboss"),
                ("星命塔", "startower"), ("无尽试炼", "endless")]

    def refresh(self):
        if self.cb_cmd.count() == 0:
            for nm, key in self._presets():
                self.cb_cmd.addItem(nm, key)
        bot = self.owner.get_bot()
        if not bot:
            self.lb.setText("⚠️ 未进服")
            return
        key = self.cb_cmd.currentData()
        mod = _try_import("probe_formation")
        if not (mod and hasattr(mod, "Formation")):
            self.lb.setText("⚠️ 缺 probe_formation 模块")
            return
        try:
            import task_feature as TF
            r = TF.make_r(bot, lambda s: None)
            # ★ 先喂 pid→bid 映射（否则 partner_name 只能显示 id=）
            try:
                d0 = r.send(11000, {}, secs=8)
                ps = (d0 or {}).get("partners") or []
                if ps and hasattr(mod, "learn_partners"):
                    mod.learn_partners(ps)
            except Exception:
                pass
            f = mod.Formation(r, key)
            d = f.query()
        except Exception as e:
            self.lb.setText(f"❌ {type(e).__name__}: {e}")
            return
        import json
        self.txt.setPlainText(
            json.dumps(d, ensure_ascii=False, indent=1)[:2600] if d else "无回包")
        self._load_partner_combo(bot)
        self.tb.setRowCount(0)
        # 天界是 formations[] 套，其它是 pos_info[]
        pos_list = (d or {}).get("pos_info")
        if pos_list is None:
            forms = (d or {}).get("formations") or []
            pos_list = (forms[0].get("pos_info") if forms else []) or []
        for it in pos_list:
            r_ = self.tb.rowCount()
            self.tb.insertRow(r_)
            self.tb.setItem(r_, 0, QtWidgets.QTableWidgetItem(str(it.get("pos"))))
            pid = it.get("id")
            nm = ""
            try:
                nm = mod.partner_name(pid) if hasattr(mod, "partner_name") else ""
            except Exception:
                pass
            self.tb.setItem(r_, 1, QtWidgets.QTableWidgetItem(str(pid)))
            self.tb.setItem(r_, 2, QtWidgets.QTableWidgetItem(nm))
            self.tb.setItem(r_, 3, QtWidgets.QTableWidgetItem(
                "租借" if it.get("flag") == 1 else "自有"))
        self.lb.setText(
            f"「{self.cb_cmd.currentText()}」{self.tb.rowCount()} 个位置"
            f"  阵法={(d or {}).get('formation_type')}"
            f"  神兵={(d or {}).get('hallows_id')}")

    def save(self):
        """保存当前编辑的阵容（会真的改游戏内阵容）。"""
        bot = self.owner.get_bot()
        key = self.cb_cmd.currentData()
        mod = _try_import("probe_formation")
        if not bot or not (mod and hasattr(mod, "Formation")):
            self.lb.setText("⚠️ 未进服或缺 probe_formation")
            return
        # 从表格读回 pos_info
        pos_info = []
        for r in range(self.tb.rowCount()):
            p = self.tb.item(r, 0)
            i = self.tb.item(r, 1)
            if not (p and i):
                continue
            try:
                pid = int(str(i.text()).split()[0])
            except Exception:
                continue
            pos_info.append({"pos": int(p.text()), "id": pid})
        if not pos_info:
            self.lb.setText("⚠️ 表格里没有可保存的阵容")
            return
        ans = QtWidgets.QMessageBox.question(
            self, "确认", f"把「{self.cb_cmd.currentText()}」的阵容改成 "
                          f"{len(pos_info)} 个位置并保存？\n（会真的修改游戏内阵容）",
            QtWidgets.QMessageBox.Yes | QtWidgets.QMessageBox.No)
        if ans != QtWidgets.QMessageBox.Yes:
            return
        try:
            import task_feature as TF
            r = TF.make_r(bot, self.owner.log)
            f = mod.Formation(r, key)
            res = f.save(pos_info=pos_info)
            self.lb.setText(f"保存结果：{res}")
            self.refresh()
        except Exception as e:
            self.lb.setText(f"❌ 保存失败 {type(e).__name__}: {e}")


# ====================================================================
# 活动（★ 活动日历，16601 清单 + 剩余时间）
# ====================================================================
class ActivityPanel(QtWidgets.QWidget):
    """活动日历（对标参考工具的活动浏览）。

    数据源（`probe_p4.open_holidays` / `16601`）：
        `16601 {}` → 活动清单（camp_id / bid / title / remain / panel）

    ★ 这是**运行时**数据（要进服），与「日程」页（纯本地配置）互补：
        日程页  = 游戏有哪些玩法、几点开（静态）
        活动页  = 当前**实际在开**哪些活动、还剩多久（动态）
    """

    def __init__(self, owner):
        super().__init__()
        self.owner = owner
        self.rows = []
        self.claimable = {}      # ★ bid -> 可领数量（活动框架的 16602）
        self.cadence = {}        # ★ bid -> {period_days, kind, src}
        self._build()

    def _build(self):
        v = QtWidgets.QVBoxLayout(self)
        v.setSpacing(5)

        h = QtWidgets.QHBoxLayout()
        self.ed_search = QtWidgets.QLineEdit()
        self.ed_search.setPlaceholderText("搜索活动名 / bid")
        self.ed_search.textChanged.connect(self._apply)
        h.addWidget(self.ed_search, 2)
        self.cb_sort = QtWidgets.QComboBox()
        for k, lbl in (("remain", "剩余时间"), ("title", "名称"),
                       ("bid", "bid"), ("claim", "可领优先"),
                       ("cadence", "★ 按周期")):
            self.cb_sort.addItem(lbl, k)
        self.cb_sort.currentIndexChanged.connect(self._apply)
        h.addWidget(self.cb_sort)
        # ★ 周期筛选（每周 / 双周 / 每日 / 常驻 / 其他）
        self.cb_kind = QtWidgets.QComboBox()
        self.cb_kind.addItem("全部周期", "")
        try:
            import activity_cadence as _AC
            for k, cn, pd in _AC.KINDS:
                self.cb_kind.addItem(
                    cn + (f"({pd}天)" if pd > 0 else ""), k)
        except Exception:
            pass
        self.cb_kind.currentIndexChanged.connect(self._apply)
        h.addWidget(self.cb_kind)
        b = QtWidgets.QPushButton("刷新")
        b.clicked.connect(self.refresh)
        h.addWidget(b)
        # ★ 活动框架：一键领（不硬编活动，运行时从 16601/16602/16603 抓）
        self.btn_claim = QtWidgets.QPushButton("★ 一键领（框架）")
        self.btn_claim.setStyleSheet("font-weight:bold;")
        self.btn_claim.setToolTip(
            "用 activity_hub 框架领奖：\n"
            "  16601 谁在开 → 16602 谁能领 → 16603 领哪档 → 16604/专用命令 领\n"
            "活动每周轮换也不用改代码")
        self.btn_claim.clicked.connect(self.claim_all)
        h.addWidget(self.btn_claim)
        v.addLayout(h)

        self.lb = QtWidgets.QLabel("点「刷新」拉当前活动清单（16601）")
        self.lb.setStyleSheet("color:#666;")
        v.addWidget(self.lb)

        self.tb = QtWidgets.QTableWidget(0, 5)
        self.tb.setHorizontalHeaderLabels(
            ["活动名", "bid", "★周期", "剩余", "面板"])
        self.tb.horizontalHeader().setStretchLastSection(True)
        self.tb.setColumnWidth(0, 220)
        self.tb.setColumnWidth(1, 100)
        self.tb.setColumnWidth(2, 100)
        self.tb.setColumnWidth(3, 130)
        self.tb.verticalHeader().setVisible(False)
        self.tb.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        v.addWidget(self.tb, 1)

        self.txt = QtWidgets.QPlainTextEdit()
        self.txt.setReadOnly(True)
        self.txt.setMaximumHeight(100)
        self.txt.setFont(QtGui.QFont("Consolas", 9))
        v.addWidget(self.txt)

    # ----------------------------------------------------------
    def _fmt_remain(self, sec):
        """剩余秒 → 「2天3时」/「3时20分」/「45分」/「长期」/「常驻」。

        ★★ 关键修正（`activity_rotation` agent 实测）：
            **不能用 `remain_sec > 0` 判「是否在开」** ——
            实测有 **7 条活动 `remain_sec == 0` 却确实在开**
            （成長基金 / 積天豪禮 / 成長自選 / 神話首充 /
              週一補給 / 決勝特權 / 榮耀特權）。
            判据是「**出现在 `holiday_list` 里**」。

            所以 `0` 不能显示成「已结束」，应显示成「常驻/未标注」。
        """
        try:
            s = int(sec or 0)
        except (TypeError, ValueError):
            return str(sec)
        if s == 0:
            return "常驻"          # ★ 不是「已结束」
        if s < 0:
            return "已结束"
        d, r = divmod(s, 86400)
        h, r = divmod(r, 3600)
        m = r // 60
        if d:
            return f"{d}天{h}时"
        if h:
            return f"{h}时{m}分"
        return f"{m}分"

    def refresh(self):
        bot = self.owner.get_bot()
        if not bot:
            self.lb.setText("⚠️ 未进服")
            return
        rows = None
        # ① 优先用 probe_p4
        mod = _try_import("probe_p4")
        if mod and hasattr(mod, "open_holidays"):
            try:
                import task_feature as TF
                r = TF.make_r(bot, lambda s: None)
                d = mod.open_holidays(r)
                # ★ 实测字段是 holiday_list，每项 {camp_id,bid,title,
                #   remain_sec,time_str,panel_type}
                rows = (d or {}).get("holiday_list")
            except Exception:
                rows = None
        # ② 退化：直接发 16601
        if not rows:
            try:
                import task_feature as TF
                r = TF.make_r(bot, lambda s: None)
                d = r.send(16601, {}, secs=8)
                for k in ("holiday_list", "list", "camp_list", "act_list"):
                    if isinstance((d or {}).get(k), list):
                        rows = d[k]
                        break
            except Exception as e:
                self.lb.setText(f"❌ {type(e).__name__}: {e}")
                return
        if not rows:
            self.lb.setText("⚠️ 没拿到活动清单（16601 无回包）")
            return
        self.rows = [x for x in rows if isinstance(x, dict)]
        # ★ 算每个活动的刷新周期（每周 / 双周 / 每日 / 常驻 / 其他）
        self.cadence = {}
        try:
            ac = _try_import("activity_cadence")
            if ac:
                # ★ 用 16605 拿绝对结束时间戳（权威，用于准确判常驻）
                ends = {}
                try:
                    import task_feature as TF
                    rr = TF.make_r(bot, lambda s: None)
                    ends = ac.query_end_times(
                        rr, [x.get("bid") for x in self.rows])
                except Exception:
                    pass
                _g, detail = ac.split(self.rows, ends=ends)
                self.cadence = detail or {}
        except Exception:
            pass
        # ★ 标出哪些可领（用活动框架的 16602）
        self.claimable = {}
        try:
            ah = _try_import("activity_hub")
            if ah and hasattr(ah, "claimable"):
                import task_feature as TF
                rr = TF.make_r(bot, lambda s: None)
                for x in (ah.claimable(rr) or []):
                    b = x.get("bid")
                    if b is not None:
                        self.claimable[b] = x.get("can_get_num")
        except Exception:
            pass
        self._apply()
        # 断线提示
        try:
            import task_feature as TF
            if not TF.transport_ok():
                self.txt.setPlainText("⚠️ 有断线，本页数据可能不完整")
        except Exception:
            pass

    def claim_all(self):
        """★ 用 activity_hub 框架一键领（不硬编活动，运行时抓）。"""
        bot = self.owner.get_bot()
        if not bot:
            self.lb.setText("⚠️ 未进服")
            return
        ah = _try_import("activity_hub")
        if not ah:
            self.lb.setText("⚠️ 缺 activity_hub.py")
            return
        try:
            import task_feature as TF
            rr = TF.make_r(bot, self.owner.log)
            p = ah.plan(rr)
            steps = p.get("steps") or []
            if not steps:
                self.lb.setText("当前没有可领的活动奖励")
                return
            ans = QtWidgets.QMessageBox.question(
                self, "确认",
                f"用活动框架领 {len(steps)} 个活动的奖励？\n\n"
                + "\n".join(f"  · {s.get('title')}"
                            f"（{s.get('handler_cn')}，可领 {s.get('can_get_num')}）"
                            for s in steps[:10])
                + ("\n  …" if len(steps) > 10 else ""),
                QtWidgets.QMessageBox.Yes | QtWidgets.QMessageBox.No)
            if ans != QtWidgets.QMessageBox.Yes:
                return
            self.lb.setText("领奖中…")
            QtWidgets.QApplication.processEvents()
            n, reps = ah.run_plan(rr, p, dry=False)
            self.lb.setText(f"★ 领到 {n} 个奖励")
            self.txt.setPlainText(
                "\n".join(f"  {str(rp.get('title'))[:18]:<20} "
                          f"{rp.get('handler'):<16} ok={rp.get('ok')}"
                          for rp in reps))
            self.refresh()
        except Exception as e:
            self.lb.setText(f"❌ {type(e).__name__}: {e}")

    def _apply(self):
        kw = self.ed_search.text().strip().lower()
        key = self.cb_sort.currentData() or "remain"
        rows = list(self.rows)
        if kw:
            rows = [r for r in rows
                    if kw in str(r.get("title") or "").lower()
                    or kw in str(r.get("bid") or "")
                    or kw in str(r.get("name") or "").lower()]
        cl = getattr(self, "claimable", {}) or {}
        cad = getattr(self, "cadence", {}) or {}
        # ★ 按周期筛选
        want_kind = self.cb_kind.currentData() if hasattr(self, "cb_kind") else ""
        if want_kind:
            rows = [r for r in rows
                    if (cad.get(r.get("bid")) or {}).get("kind") == want_kind]
        try:
            if key == "remain":
                rows.sort(key=lambda x: -(x.get("remain_sec")
                                          or x.get("remain") or 0))
            elif key == "bid":
                rows.sort(key=lambda x: str(x.get("bid") or ""))
            elif key == "claim":
                # ★ 可领优先，再按剩余时间
                rows.sort(key=lambda x: (
                    -(cl.get(x.get("bid")) or 0),
                    -(x.get("remain_sec") or 0)))
            elif key == "cadence":
                # ★ 按周期：每周 → 双周 → 每日 → 常驻 → 其他
                order = {"weekly": 0, "biweekly": 1, "daily": 2,
                         "permanent": 3, "other": 4}
                rows.sort(key=lambda x: (
                    order.get((cad.get(x.get("bid")) or {}).get("kind"), 9),
                    -(x.get("remain_sec") or 0)))
            else:
                rows.sort(key=lambda x: str(x.get("title") or ""))
        except Exception:
            pass

        self.tb.setRowCount(0)
        for r in rows[:400]:
            i = self.tb.rowCount()
            self.tb.insertRow(i)
            bid = r.get("bid")
            nm = r.get("title") or r.get("name") or ""
            # ★ 可领的加「●」前缀 + 绿色
            can = cl.get(bid)
            nm_it = QtWidgets.QTableWidgetItem(
                (f"● {nm}" if can else str(nm)))
            if can:
                nm_it.setForeground(QtGui.QColor("#0a7d20"))
                nm_it.setToolTip(f"可领 {can} 项")
            self.tb.setItem(i, 0, nm_it)
            self.tb.setItem(i, 1, QtWidgets.QTableWidgetItem(str(bid or "")))
            # ★ 周期列
            cd = cad.get(bid) or {}
            kind_cn = ""
            try:
                import activity_cadence as _AC
                kind_cn = _AC.KIND_CN.get(cd.get("kind"), "")
                pd = cd.get("period_days")
                if pd and pd > 0:
                    kind_cn += f"({pd}天)"
            except Exception:
                pass
            k_it = QtWidgets.QTableWidgetItem(kind_cn)
            if cd.get("kind") == "biweekly":
                k_it.setForeground(QtGui.QColor("#7a3fa8"))
                k_it.setToolTip("★ 14 天周期")
            self.tb.setItem(i, 2, k_it)
            rem = r.get("remain_sec")
            if rem is None:
                rem = r.get("remain")
            it = QtWidgets.QTableWidgetItem(self._fmt_remain(rem))
            # 剩余 < 1 天标红（快结束）
            try:
                if rem is not None and 0 < int(rem) < 86400:
                    it.setForeground(QtGui.QColor("#c02020"))
            except Exception:
                pass
            self.tb.setItem(i, 3, it)
            self.tb.setItem(i, 4, QtWidgets.QTableWidgetItem(
                str(r.get("panel_type") or r.get("panel") or "")))
        n_cl = len([b for b in cl if b])
        self.lb.setText(f"共 {len(self.rows)} 个活动"
                        + (f"，★ {n_cl} 个可领" if n_cl else "")
                        + (f"，筛选后 {len(rows)}" if (kw or want_kind) else ""))


# ====================================================================
# 账号（★ 对标参考工具的「查看」菜单：角色/邮件/好友/公会/排行…）
# ====================================================================
class AccountPanel(QtWidgets.QWidget):
    """账号信息浏览（角色/邮件/好友/公会/排行/签到/活动/商店/抽卡/任务）。

    依赖 `game_info.py`（子 agent 交付）。缺了会提示。
    """

    # (方法名, 显示名) —— ★ 必须与 game_info.GameInfo 的真实方法名一致
    SECTIONS = [
        ("role_info", "角色信息"),
        ("mail_list", "邮件"),
        ("friend_list", "好友"),
        ("guild_info", "公会"),
        ("rank", "排行榜"),
        ("sign_in", "签到"),
        ("activities", "活动"),
        ("shop_list", "商店"),
        ("gacha_info", "卡池"),
        ("task_list", "任务"),
        ("pokedex", "图鉴"),
        ("hangji", "挂机"),
    ]

    def __init__(self, owner):
        super().__init__()
        self.owner = owner
        self.gi = None
        self._build()

    def _build(self):
        v = QtWidgets.QVBoxLayout(self)
        v.setSpacing(5)

        h = QtWidgets.QHBoxLayout()
        h.addWidget(QtWidgets.QLabel("项目"))
        self.cb = QtWidgets.QComboBox()
        for k, nm in self.SECTIONS:
            self.cb.addItem(nm, k)
        self.cb.currentIndexChanged.connect(self._on_section)
        h.addWidget(self.cb, 1)
        # ★ 排行榜类型（仅「排行榜」时启用）—— 用 game_info 实测验证过的清单
        self.lb_rank = QtWidgets.QLabel("榜")
        self.cb_rank = QtWidgets.QComboBox()
        self.cb_rank.setToolTip("只有带数据的榜可用（game_info 实测扫描过全 type）")
        self._fill_rank_types()
        self.cb_rank.currentIndexChanged.connect(self.refresh)
        h.addWidget(self.lb_rank)
        h.addWidget(self.cb_rank)
        b = QtWidgets.QPushButton("查询")
        b.clicked.connect(self.refresh)
        h.addWidget(b)
        b2 = QtWidgets.QPushButton("全部查询")
        b2.setToolTip("一次查完所有项目（较慢）")
        b2.clicked.connect(self.refresh_all)
        h.addWidget(b2)
        v.addLayout(h)
        self._on_section()

        self.lb = QtWidgets.QLabel("选一项后点「查询」")
        self.lb.setStyleSheet("color:#666;")
        v.addWidget(self.lb)

        self.tb = QtWidgets.QTableWidget(0, 4)
        self.tb.setHorizontalHeaderLabels(["项", "值", "说明", ""])
        self.tb.horizontalHeader().setStretchLastSection(True)
        self.tb.setColumnWidth(0, 180)
        self.tb.setColumnWidth(1, 260)
        self.tb.setColumnWidth(2, 320)
        self.tb.verticalHeader().setVisible(False)
        self.tb.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        v.addWidget(self.tb, 1)

        self.txt = QtWidgets.QPlainTextEdit()
        self.txt.setReadOnly(True)
        self.txt.setMaximumHeight(130)
        self.txt.setFont(QtGui.QFont("Consolas", 9))
        v.addWidget(self.txt)

    # ----------------------------------------------------------
    def _fill_rank_types(self):
        """填榜单下拉（★ 用 game_info 实测验证过的「有数据」清单）。"""
        self.cb_rank.clear()
        mod = _try_import("game_info")
        types = None
        names = {}
        if mod:
            rt = getattr(mod, "RANK_TYPES_VERIFIED", None) or {}
            types = rt.get("with_data")
            # 名字表
            for fn in ("rank_name", "rank_types"):
                f = getattr(mod, fn, None)
                if callable(f):
                    try:
                        got = f() if fn == "rank_types" else None
                        if isinstance(got, dict):
                            names = got
                    except Exception:
                        pass
        if not types:
            # 退化：用实测已知有数据的
            types = [6, 1, 2, 3, 18, 40, 42, 67, 69]
        extra = getattr(mod, "RANK_NAME_EXTRA", {}) if mod else {}
        names = dict(names or {})
        names.update(extra or {})

        def _nm(t):
            """名字可能是 str 或 dict（{'key','title','cn'}）。"""
            v = names.get(t)
            if v is None:
                v = names.get(str(t))
            if isinstance(v, dict):
                return (v.get("cn") or v.get("title") or v.get("key") or "")
            return str(v or "")

        for t in types:
            self.cb_rank.addItem(f"{t} {_nm(t)}".strip(), t)

    def _on_section(self):
        """切到「排行榜」时才启用榜单下拉。"""
        is_rank = self.cb.currentData() == "rank"
        self.lb_rank.setVisible(is_rank)
        self.cb_rank.setVisible(is_rank)

    def _gi(self, bot):
        mod = _try_import("game_info")
        if not mod:
            return None
        if self.gi is None or getattr(self.gi, "_bot", None) is not bot:
            try:
                import task_feature as TF
                r = TF.make_r(bot, lambda s: None)
                # ★ 官方入口是 game_info.bind(r)（同一 r 只建一次）
                self.gi = mod.bind(r, log=lambda s: None)
                self.gi._bot = bot
            except Exception:
                return None
        return self.gi

    def refresh(self):
        bot = self.owner.get_bot()
        if not bot:
            self.lb.setText("⚠️ 未进服")
            return
        gi = self._gi(bot)
        if gi is None:
            self.lb.setText("⚠️ 缺 game_info.py 或初始化失败")
            return
        key = self.cb.currentData()
        fn = getattr(gi, key, None)
        if not callable(fn):
            self.lb.setText(f"⚠️ game_info 无 {key}() 方法")
            return
        try:
            # ★ 排行榜要传 type
            if key == "rank" and self.cb_rank.count():
                d = fn(type=self.cb_rank.currentData())
            else:
                d = fn()
        except Exception as e:
            self.lb.setText(f"❌ {type(e).__name__}: {e}")
            return
        self._show(d, self.cb.currentText())

    def refresh_all(self):
        bot = self.owner.get_bot()
        if not bot:
            self.lb.setText("⚠️ 未进服")
            return
        gi = self._gi(bot)
        if gi is None:
            self.lb.setText("⚠️ 缺 game_info.py")
            return
        allfn = getattr(gi, "all_info", None)
        if not callable(allfn):
            self.lb.setText("⚠️ game_info 无 all_info()")
            return
        try:
            d = allfn(log=lambda s: None)
        except Exception as e:
            self.lb.setText(f"❌ {type(e).__name__}: {e}")
            return
        self._show(d, "全部")

    def _show(self, d, title):
        """把 game_info 的返回（结构不一）尽量展示出来。

        ★ game_info 各方法的返回结构不同，这里做通用展平：
          - `{'rows':[(k,v,desc)]}` → 直接铺
          - `{k: 标量}` → 一行一项
          - `{k: dict}` → 展平成 `k.subkey`
          - `{k: [dict,...]}` → 列表元素也铺出来
        """
        from frontend_config import display_data
        d = display_data(d)
        self.tb.setRowCount(0)

        def put(a, b, c=""):
            i = self.tb.rowCount()
            if i >= 600:
                return
            self.tb.insertRow(i)
            self.tb.setItem(i, 0, QtWidgets.QTableWidgetItem(str(a)[:120]))
            self.tb.setItem(i, 1, QtWidgets.QTableWidgetItem(str(b)[:220]))
            self.tb.setItem(i, 2, QtWidgets.QTableWidgetItem(str(c)[:220]))

        def walk(prefix, v, depth=0):
            if depth > 2:
                put(prefix, f"{type(v).__name__}({len(v)})")
                return
            if isinstance(v, dict):
                for k, vv in list(v.items())[:60]:
                    walk(f"{prefix}.{k}" if prefix else str(k), vv, depth + 1)
            elif isinstance(v, list):
                if not v:
                    put(prefix, "（空）")
                    return
                for i2, vv in enumerate(v[:40]):
                    if isinstance(vv, dict):
                        # 列表里是记录：一行一条，拼前几个标量
                        bits = []
                        for kk, v3 in list(vv.items())[:6]:
                            if isinstance(v3, (int, float, str, bool)):
                                bits.append(f"{kk}={v3}")
                        put(f"{prefix}[{i2}]", ", ".join(bits))
                    else:
                        put(f"{prefix}[{i2}]", vv)
            else:
                put(prefix, v)

        n = 0
        if isinstance(d, dict):
            rows = d.get("rows")
            if isinstance(rows, list) and rows:
                for it in rows[:400]:
                    if isinstance(it, (list, tuple)) and len(it) >= 2:
                        put(it[0], it[1], it[2] if len(it) > 2 else "")
                        n += 1
            else:
                for k, v in list(d.items())[:80]:
                    walk(str(k), v)
        elif isinstance(d, list):
            walk("item", d)
        n = self.tb.rowCount()
        self.lb.setText(f"「{title}」{n} 行")
        import json
        self.txt.setPlainText(
            json.dumps(d, ensure_ascii=False, indent=1, default=str)[:3000])


# ====================================================================
# 战报（★ 对标参考工具的战斗面板）
# ====================================================================
class BattlePanel(QtWidgets.QWidget):
    """战斗信息 / 录像馆 / 战报（对标参考工具的右栏战斗面板）。

    ★ 数据源（agent 实测）：
        `20060 {combat_type}` → 有无进行中的战斗（type==0 表示没有）
        `19902 {type,cond_type,start,num}` → ★ 录像大厅
             一条记录就含双方头像/战力 + 每个伙伴 hp/hp_max/dps/be_hurt
             —— 血条 + 伤害条直接能画
        `19901 {type}` → 我的录像（1=我的记录 99=收藏）
        `13015 {dun_id}` → 剧情副本通关录像
        `27255/27256` → 组队竞技场战报（含 a_end_hp/b_end_hp 血量%）
        `24311` → 天梯战报（跨服）
    """

    # 录像大厅分类（vedio_const.lua）
    HALL_TABS = [
        (1, "擂台"), (2, "冠军赛"), (3, "切磋"), (4, "联盟战"),
        (5, "天梯"), (6, "段位赛"), (7, "九州纷争"),
        (97, "新武将集锦"), (98, "每周热门"),
    ]

    def __init__(self, owner):
        super().__init__()
        self.owner = owner
        self.rows = []
        self._build()

    def _build(self):
        v = QtWidgets.QVBoxLayout(self)
        v.setSpacing(5)

        h = QtWidgets.QHBoxLayout()
        b1 = QtWidgets.QPushButton("查进行中战斗")
        b1.setToolTip("20030 实时战斗状态（<1s）\n"
                      "★ 不用 ongoing()（全量扫 48 类型要 100 秒）")
        b1.clicked.connect(self.check_ongoing)
        h.addWidget(b1)
        b6 = QtWidgets.QPushButton("看战斗过程")
        b6.setToolTip("★ 对选中录像发 20036 + ACK（20019/20005），\n"
                      "拉整场逐回合血量时间线（帧数 = 2×回合数）\n"
                      "用完会自动 20008 收尾")
        b6.clicked.connect(self.watch_battle)
        h.addWidget(b6)
        b2 = QtWidgets.QPushButton("录像大厅")
        b2.setToolTip("19902：含双方头像/战力 + 每个伙伴血条")
        b2.clicked.connect(self.load_hall)
        h.addWidget(b2)
        h.addWidget(QtWidgets.QLabel("分类"))
        self.cb_tab = QtWidgets.QComboBox()
        for k, nm in self.HALL_TABS:
            self.cb_tab.addItem(nm, k)
        h.addWidget(self.cb_tab)
        b3 = QtWidgets.QPushButton("我的录像")
        b3.setToolTip("19901：1=我的记录 99=我的收藏")
        b3.clicked.connect(self.load_mine)
        h.addWidget(b3)
        b4 = QtWidgets.QPushButton("组队战报")
        b4.setToolTip("27255/27256：含双方结束血量%")
        b4.clicked.connect(self.load_arena)
        h.addWidget(b4)
        b5 = QtWidgets.QPushButton("天梯战报")
        b5.clicked.connect(self.load_ladder)
        h.addWidget(b5)
        v.addLayout(h)

        self.lb = QtWidgets.QLabel("选一个数据源")
        self.lb.setStyleSheet("color:#666;")
        v.addWidget(self.lb)

        self.tb = QtWidgets.QTableWidget(0, 6)
        self.tb.setHorizontalHeaderLabels(
            ["时间", "A 方", "战力", "B 方", "战力", "结果"])
        self.tb.horizontalHeader().setStretchLastSection(True)
        self.tb.setColumnWidth(0, 130)
        self.tb.setColumnWidth(1, 160)
        self.tb.setColumnWidth(2, 90)
        self.tb.setColumnWidth(3, 160)
        self.tb.setColumnWidth(4, 90)
        self.tb.verticalHeader().setVisible(False)
        self.tb.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        self.tb.itemDoubleClicked.connect(self._on_double)
        v.addWidget(self.tb, 1)

        self.txt = QtWidgets.QPlainTextEdit()
        self.txt.setReadOnly(True)
        self.txt.setMaximumHeight(120)
        self.txt.setFont(QtGui.QFont("Consolas", 9))
        v.addWidget(self.txt)

    # ----------------------------------------------------------
    def _mod(self):
        return _try_import("battle_info")

    def _mk_r(self, bot):
        import task_feature as TF
        return TF.make_r(bot, lambda s: None)

    def check_ongoing(self):
        bot = self.owner.get_bot()
        if not bot:
            self.lb.setText("⚠️ 未进服")
            return
        mod = self._mod()
        if not (mod and hasattr(mod, "ongoing")):
            self.lb.setText("⚠️ 缺 battle_info.py")
            return
        try:
            r = self._mk_r(bot)
            # ★ 用 ongoing_fast（20030+20063，<1s）；
            #   ongoing() 全量扫 48 类型要 100 秒，不要用
            if hasattr(mod, "ongoing_fast"):
                d = mod.ongoing_fast(r)
            else:
                d = mod.ongoing(r)
        except Exception as e:
            self.lb.setText(f"❌ {type(e).__name__}: {e}")
            return
        self.tb.setRowCount(0)
        self.rows = []
        import json
        self.txt.setPlainText(
            json.dumps(d, ensure_ascii=False, indent=1)[:2000]
            if d else "无回包")
        if isinstance(d, dict) and "in_combat" in d:
            ic = d.get("in_combat")
            ts = d.get("types") or []
            self.lb.setText(
                "★ 正在战斗中" if ic else "当前不在战斗中"
                + (f"（战斗类型 {ts}）" if ts else ""))
        elif isinstance(d, dict):
            self.lb.setText(f"进行中战斗查询：{d}")
        else:
            self.lb.setText("已查（见下方原始回包）")
        # ★ 断线检查：如果刚才是断线，「无回包」结论不可信
        try:
            import task_feature as TF
            if not TF.transport_ok():
                self.lb.setText(
                    self.lb.text() + "  ⚠️ 有断线，结论不可信（换账号重试）")
                self.txt.appendPlainText(
                    "\n★ 传输层异常：" + str(TF.transport_errors()[-3:]))
        except Exception:
            pass

    def watch_battle(self):
        """★ 看战斗过程：20036 + ACK 驱动拉整场（帧数 = 2×回合数）。

        agent 实测：只发 20036 不 ACK → 只拿 1 帧；
        每帧回 20019/20005 → 拿满整场（round=14 → 28 帧）。
        """
        bot = self.owner.get_bot()
        if not bot:
            self.lb.setText("⚠️ 未进服")
            return
        rows = {i.row() for i in self.tb.selectedIndexes()}
        if not rows:
            self.lb.setText("⚠️ 先在表格里选一条录像")
            return
        it = self.rows[sorted(rows)[0]] if self.rows else None
        if not it:
            self.lb.setText("⚠️ 选中行没有数据")
            return
        rid = it.get("replay_id") or it.get("repaly_id") or it.get("id")
        if not rid:
            self.lb.setText("⚠️ 该行没有 replay_id")
            return
        mod = self._mod()
        if not (mod and hasattr(mod, "push_watch")):
            self.lb.setText("⚠️ battle_info 无 push_watch")
            return
        try:
            # ★ 必须传「自己服的 srv_id」（agent 实测的坑）
            srv = None
            try:
                a = getattr(bot, "assets", None)
                srv = (a or {}).get("srv_id") if isinstance(a, dict) else None
            except Exception:
                srv = None
            if not srv:
                try:
                    srv = getattr(bot, "srv_id", None)
                except Exception:
                    srv = None
            r = self._mk_r(bot)
            self.lb.setText(f"正在拉整场战斗（replay_id={rid} srv={srv}）…")
            QtWidgets.QApplication.processEvents()
            d = mod.push_watch(r, rid, srv)
        except Exception as e:
            self.lb.setText(f"❌ {type(e).__name__}: {e}")
            return
        # 展示血量时间线
        lines = []
        tl = None
        if isinstance(d, dict):
            tl = d.get("hp") or d.get("timeline") or d.get("hp_timeline")
        if tl:
            lines.append("★ 逐回合血量时间线（帧数 = 2×回合数）")
            if isinstance(tl, dict):
                for pos, seq in list(tl.items())[:12]:
                    if isinstance(seq, list):
                        lines.append(f"  pos{pos}: " + " → ".join(
                            str(x)[:9] for x in seq[:14]))
            elif isinstance(tl, list):
                for x in tl[:40]:
                    lines.append("  " + str(x)[:120])
        if not lines:
            import json
            lines.append(json.dumps(d, ensure_ascii=False, indent=1,
                                    default=str)[:2500])
        self.txt.setPlainText("\n".join(lines))
        self.lb.setText(f"战斗过程已拉取（replay_id={rid}）")
        # 收尾（否则角色卡在「觀看錄像中」）
        try:
            if hasattr(mod, "exit_replay"):
                mod.exit_replay(r)
                self.txt.appendPlainText("\n（已发 20008 收尾）")
        except Exception:
            pass

    def _fill(self, items, label):
        self.tb.setRowCount(0)
        self.rows = list(items or [])
        for it in self.rows[:200]:
            i = self.tb.rowCount()
            self.tb.insertRow(i)
            ts = it.get("time") or it.get("timestamp")
            tstr = ""
            if ts:
                try:
                    import datetime as _dt
                    tstr = _dt.datetime.fromtimestamp(
                        int(ts)).strftime("%m-%d %H:%M")
                except Exception:
                    tstr = str(ts)
            a = it.get("a_name") or it.get("atk_name") or ""
            b = it.get("b_name") or it.get("def_name") or ""
            ap = it.get("a_power") or it.get("atk_power")
            bp = it.get("b_power") or it.get("def_power")
            ret = it.get("ret")
            rtxt = ""
            if ret == 1:
                rtxt = "A 胜"
            elif ret == 2:
                rtxt = "B 胜"
            elif ret is not None:
                rtxt = str(ret)
            # 结束血量（组队战报有）
            ah, bh = it.get("a_end_hp"), it.get("b_end_hp")
            if ah is not None or bh is not None:
                rtxt += f"  (血 {ah}% / {bh}%)"
            for c, val in ((0, tstr), (1, a), (2, ap), (3, b), (4, bp),
                           (5, rtxt)):
                cell = QtWidgets.QTableWidgetItem(
                    f"{val:,}" if isinstance(val, int) and c in (2, 4)
                    else str(val if val is not None else ""))
                self.tb.setItem(i, c, cell)
        self.lb.setText(f"{label}：{len(self.rows)} 条"
                        + "（双击看详情）" if self.rows else f"{label}：无数据")

    def load_hall(self):
        bot = self.owner.get_bot()
        if not bot:
            self.lb.setText("⚠️ 未进服")
            return
        mod = self._mod()
        try:
            r = self._mk_r(bot)
            tab = self.cb_tab.currentData()
            d = mod.video_hall(r, tab=tab, num=20)
        except Exception as e:
            self.lb.setText(f"❌ {type(e).__name__}: {e}")
            return
        lst = (d or {}).get("replay_list") if isinstance(d, dict) else None
        if lst is None and isinstance(d, list):
            lst = d
        self._fill(lst, f"录像大厅·{self.cb_tab.currentText()}")

    def load_mine(self):
        bot = self.owner.get_bot()
        if not bot:
            self.lb.setText("⚠️ 未进服")
            return
        mod = self._mod()
        try:
            r = self._mk_r(bot)
            d = mod.my_videos(r, type_=1)
        except Exception as e:
            self.lb.setText(f"❌ {type(e).__name__}: {e}")
            return
        lst = None
        if isinstance(d, dict):
            for k in ("replay_list", "video_list", "list"):
                if isinstance(d.get(k), list):
                    lst = d[k]
                    break
        elif isinstance(d, list):
            lst = d
        self._fill(lst, "我的录像")

    def load_arena(self):
        bot = self.owner.get_bot()
        if not bot:
            self.lb.setText("⚠️ 未进服")
            return
        try:
            r = self._mk_r(bot)
            d = r.send(27255, {}, secs=8)
        except Exception as e:
            self.lb.setText(f"❌ {type(e).__name__}: {e}")
            return
        lst = None
        if isinstance(d, dict):
            for k in ("arena_team_log", "log_list", "list"):
                if isinstance(d.get(k), list):
                    lst = d[k]
                    break
        self._fill(lst, "组队竞技场战报")

    def load_ladder(self):
        bot = self.owner.get_bot()
        if not bot:
            self.lb.setText("⚠️ 未进服")
            return
        try:
            r = self._mk_r(bot)
            d = r.send(24311, {}, secs=8)
        except Exception as e:
            self.lb.setText(f"❌ {type(e).__name__}: {e}")
            return
        lst = (d or {}).get("log_list") if isinstance(d, dict) else None
        self._fill(lst, "天梯战报（跨服）")

    def _on_double(self, item):
        """双击 → 看该场战斗的详情（含每个伙伴的血条/伤害）。"""
        row = item.row()
        if row >= len(self.rows):
            return
        it = self.rows[row]
        import json
        # ★ 优先展示伙伴级明细（a_plist/b_plist 有 hp/hp_max/dps/be_hurt）
        out = []
        for side, key in (("A", "a_plist"), ("B", "b_plist")):
            pl = it.get(key) or []
            if not pl:
                continue
            out.append(f"── {side} 方 {len(pl)} 人 ──")
            gd = _try_import("gamedata")
            for p in pl:
                bid = p.get("bid") or p.get("base_id")
                nm = ""
                if gd:
                    try:
                        nm = gd.partner_name(bid)
                    except Exception:
                        nm = ""
                hp, hpm = p.get("hp"), p.get("hp_max")
                pct = ""
                if isinstance(hp, int) and isinstance(hpm, int) and hpm:
                    pct = f" ({hp * 100 // hpm}%)"
                out.append(
                    f"  {nm or bid}  HP {hp}/{hpm}{pct}  "
                    f"DPS {p.get('dps')}  承伤 {p.get('be_hurt')}  "
                    f"治疗 {p.get('cure')}")
        self.txt.setPlainText("\n".join(out) if out else
                              json.dumps(it, ensure_ascii=False,
                                         indent=1)[:2500])


# ====================================================================
# 日程（★ 对标参考工具的「时钟/定时任务」）
# ====================================================================
class SchedulePanel(QtWidgets.QWidget):
    """每日日程 / 开放时间 / 重置时刻（纯本地配置表，不需要进服）。

    数据来自 `probe_timer.config_resets()`：
      - `agenda_data.lua` 22 条玩法（次数 / 活跃 / 开放等级 / 开放时间）
      - 公会副本重置时刻 / 星命塔重置 / 阵营秘境刷新

    label 语义：1 = 每日，3 = 限时
    """

    def __init__(self, owner):
        super().__init__()
        self.owner = owner
        self.rows = []
        self._build()

    def _build(self):
        v = QtWidgets.QVBoxLayout(self)
        v.setSpacing(5)

        h = QtWidgets.QHBoxLayout()
        h.addWidget(QtWidgets.QLabel("筛选"))
        self.cb_kind = QtWidgets.QComboBox()
        for k, lbl in (("all", "全部"), ("daily", "每日"), ("timed", "限时")):
            self.cb_kind.addItem(lbl, k)
        self.cb_kind.currentIndexChanged.connect(self._apply)
        h.addWidget(self.cb_kind)
        self.ed_search = QtWidgets.QLineEdit()
        self.ed_search.setPlaceholderText("搜索玩法名")
        self.ed_search.textChanged.connect(self._apply)
        h.addWidget(self.ed_search, 2)
        b = QtWidgets.QPushButton("加载")
        b.clicked.connect(self.refresh)
        h.addWidget(b)
        v.addLayout(h)

        self.lb = QtWidgets.QLabel("点「加载」读本地日程配置")
        self.lb.setStyleSheet("color:#666;")
        v.addWidget(self.lb)

        self.tb = QtWidgets.QTableWidget(0, 6)
        self.tb.setHorizontalHeaderLabels(
            ["玩法", "类型", "次数", "活跃", "开放等级", "开放时间"])
        self.tb.horizontalHeader().setStretchLastSection(True)
        self.tb.setColumnWidth(0, 130)
        self.tb.setColumnWidth(1, 60)
        self.tb.setColumnWidth(2, 60)
        self.tb.setColumnWidth(3, 60)
        self.tb.setColumnWidth(4, 80)
        self.tb.verticalHeader().setVisible(False)
        self.tb.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        v.addWidget(self.tb, 1)

        self.txt = QtWidgets.QPlainTextEdit()
        self.txt.setReadOnly(True)
        self.txt.setMaximumHeight(100)
        self.txt.setFont(QtGui.QFont("Consolas", 9))
        v.addWidget(self.txt)

    # ----------------------------------------------------------
    def _fmt_open_time(self, raw):
        """把 `{{{12,0,0},{13,0,0}},...}` 解析成「12:00-13:00 / 20:30-21:00」。

        ★ 语义：内层每个 `{h,m,s}` 是**当天的时:分:秒**；
          外层成对表示 [开始, 结束]。
          实测样例：天梯對決 `{{{12,0,0},{13,0,0}},{{20,30,0},{21,0,0}}}`
                    → 12:00-13:00 与 20:30-21:00
        """
        if not raw or raw in ("{}", "-", "[]"):
            return "全天"
        import re
        nums = [int(x) for x in re.findall(r"\d+", str(raw))]
        if len(nums) < 6:
            return str(raw)[:40]
        trips = [nums[i:i + 3] for i in range(0, len(nums) - 2, 3)]
        parts = []
        for i in range(0, len(trips) - 1, 2):
            a, b = trips[i], trips[i + 1]
            parts.append(f"{a[0]:02d}:{a[1]:02d}-{b[0]:02d}:{b[1]:02d}")
        return " / ".join(parts) if parts else str(raw)[:40]

    def refresh(self):
        mod = _try_import("probe_timer")
        if not (mod and hasattr(mod, "config_resets")):
            self.lb.setText("⚠️ 缺 probe_timer.py —— 日程模块未就绪")
            return
        try:
            d = mod.config_resets() or {}
        except Exception as e:
            self.lb.setText(f"❌ 读取失败 {type(e).__name__}: {e}")
            return
        self.rows = []
        for a in (d.get("agenda") or []):
            self.rows.append({
                "name": a.get("name") or "",
                "kind": "限时" if a.get("label") == 3 else "每日",
                "kind_key": "timed" if a.get("label") == 3 else "daily",
                "times": a.get("max_times"),
                "activity": a.get("activity"),
                "lev": a.get("open_lev"),
                "open": self._fmt_open_time(a.get("open_time")),
                "desc": a.get("desc") or "",
            })
        if not self.rows:
            self.lb.setText("⚠️ 日程配置为空")
            return
        self._apply()
        # 底部说明（★ 配置里是 dict，取 val / desc）
        def _v(x):
            if isinstance(x, dict):
                return x.get("val") or x.get("key") or ""
            return x if x is not None else ""

        def _d(x):
            if isinstance(x, dict):
                return str(x.get("desc") or "").strip('"')
            return ""

        bits = []
        for k, label in (("guild_dun_reset", "公会副本重置"),
                         ("star_tower_reset", "星命塔重置"),
                         ("element_temple_refresh", "阵营秘境刷新秒")):
            val = _v(d.get(k))
            if val in (None, "", "{}"):
                continue
            ds = _d(d.get(k))
            bits.append(f"{label}={val}" + (f"（{ds}）" if ds else ""))
        txt = "重置时刻：" + " / ".join(bits) if bits else ""
        rules = d.get("element_temple_rules") or []
        if rules:
            # ★ 配置里的 desc 含字面 "\n"，要转成真换行
            txt += "\n规则：\n  " + "\n  ".join(
                str(r).replace("\\n", "\n  ")[:160] for r in rules[:3])
        self.txt.setPlainText(txt)

    def _apply(self):
        kind = self.cb_kind.currentData()
        kw = self.ed_search.text().strip().lower()
        rows = self.rows
        if kind and kind != "all":
            rows = [r for r in rows if r["kind_key"] == kind]
        if kw:
            rows = [r for r in rows
                    if kw in r["name"].lower() or kw in r["desc"].lower()]
        self.tb.setRowCount(0)
        for r in rows:
            i = self.tb.rowCount()
            self.tb.insertRow(i)
            self.tb.setItem(i, 0, QtWidgets.QTableWidgetItem(r["name"]))
            k_it = QtWidgets.QTableWidgetItem(r["kind"])
            k_it.setForeground(QtGui.QColor(
                "#c02020" if r["kind_key"] == "timed" else "#1a73e8"))
            self.tb.setItem(i, 1, k_it)
            for c, key in ((2, "times"), (3, "activity"), (4, "lev")):
                self.tb.setItem(i, c, QtWidgets.QTableWidgetItem(
                    str(r.get(key) if r.get(key) is not None else "")))
            self.tb.setItem(i, 5, QtWidgets.QTableWidgetItem(r["open"]))
        self.lb.setText(f"共 {len(self.rows)} 个玩法"
                        + (f"，筛选后 {len(rows)}"
                           if (kind != "all" or kw) else ""))


# ====================================================================
# 图鉴（★ 对标参考工具的 7 类图鉴）
# ====================================================================
CODEX_CATS = [
    ("unit", "单位/怪物"),
    ("skill", "技能"),
    ("equip", "装备"),
    ("holy_equip", "神圣装备"),
    ("gemstone", "宝石"),
    ("refine", "精炼"),
    ("awaken", "觉醒"),
    ("star", "星魂"),
    ("spirit", "机师/星座"),
    ("artifact", "神器"),
    ("halidom", "徽章"),
    ("guild_skill", "公会技能"),
]

# 星期几（0=周一 … 6=周日）
WEEKDAY_CN = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"]


class CodexPanel(QtWidgets.QWidget):
    """图鉴浏览（纯本地配置表，不需要进服）。

    对标参考工具雷小伊的 7 类图鉴（Items/Monster/Moves/MintMarks/
    Achievement/Cloths/Effect），数据全部来自本地 SQLite；
    我们同样全部来自本地 Lua 配置表。

    依赖 `codex.py`（子 agent 产出）。缺了会提示，不影响其它页签。
    """

    def __init__(self, owner):
        super().__init__()
        self.owner = owner
        self.rows = []
        self._build()

    def _build(self):
        v = QtWidgets.QVBoxLayout(self)
        v.setSpacing(5)

        h = QtWidgets.QHBoxLayout()
        h.addWidget(QtWidgets.QLabel("类别"))
        self.cb_cat = QtWidgets.QComboBox()
        for key, label in CODEX_CATS:
            self.cb_cat.addItem(label, key)
        self.cb_cat.setToolTip("游戏配置表里的各类图鉴（全部离线可查）")
        self.cb_cat.currentIndexChanged.connect(self.refresh)
        h.addWidget(self.cb_cat)
        self.ed_search = QtWidgets.QLineEdit()
        self.ed_search.setPlaceholderText("搜索名字 / ID")
        self.ed_search.textChanged.connect(self._apply)
        h.addWidget(self.ed_search, 2)
        b = QtWidgets.QPushButton("加载")
        b.clicked.connect(self.refresh)
        h.addWidget(b)
        v.addLayout(h)

        self.lb = QtWidgets.QLabel("点「加载」从本地配置表读图鉴")
        self.lb.setStyleSheet("color:#666;")
        v.addWidget(self.lb)

        self.tb = QtWidgets.QTableWidget(0, 4)
        self.tb.setHorizontalHeaderLabels(["ID", "名字", "关键字段", "说明"])
        self.tb.horizontalHeader().setStretchLastSection(True)
        self.tb.setColumnWidth(0, 110)
        self.tb.setColumnWidth(1, 200)
        self.tb.setColumnWidth(2, 300)
        self.tb.verticalHeader().setVisible(False)
        self.tb.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        v.addWidget(self.tb, 1)

        self.txt = QtWidgets.QPlainTextEdit()
        self.txt.setReadOnly(True)
        self.txt.setMaximumHeight(90)
        self.txt.setFont(QtGui.QFont("Consolas", 9))
        v.addWidget(self.txt)

    # ----------------------------------------------------------
    def _refresh_unit(self, cat):
        """单位/技能（来自 unitdata.py —— 解密后的 unit_data1/skill_data1）。

        ★ 这两个表原本是加密的（熵 8.00），已解密：
            decrypted/unit_data1.dec.lua  → 28981 个单位
            decrypted/skill_data1.dec.lua → 4176 个技能
        """
        mod = _try_import("unitdata")
        if not (mod and hasattr(mod, "stats")):
            self.lb.setText("⚠️ 缺 unitdata.py —— 单位/技能模块未就绪")
            self.tb.setRowCount(0)
            return
        try:
            mod.load()
            s = mod.stats() or {}
        except Exception as e:
            self.lb.setText(f"❌ unitdata 加载失败 {type(e).__name__}: {e}")
            return

        self.rows = []
        try:
            if cat == "unit":
                src = mod.unit_all() or {}
            else:
                src = mod.skill_all() or {}
        except Exception as e:
            self.lb.setText(f"❌ 读取失败 {type(e).__name__}: {e}")
            return
        for k, v in src.items():
            if not isinstance(v, dict):
                continue
            nm = v.get("name") or ""
            bits = []
            for kk in ("bid", "career", "camp_type", "star", "lev", "type",
                       "owner", "cd", "power", "body_id"):
                if v.get(kk) not in (None, "", 0):
                    bits.append(f"{kk}={v[kk]}")
                if len(bits) >= 6:
                    break
            desc = ""
            for kk in ("des", "skill_desc", "buff_des", "effect_desc"):
                if v.get(kk):
                    desc = str(v[kk]).replace("\n", " ")[:120]
                    break
            self.rows.append({"id": v.get("bid") or k, "name": nm,
                              "key": ", ".join(bits), "desc": desc})
        if not self.rows:
            self.lb.setText(f"「{self.cb_cat.currentText()}」无数据")
            self.tb.setRowCount(0)
            return
        self._apply()
        parts = []
        if s.get("unit_total"):
            parts.append(f"单位 {s['unit_total']}")
        if s.get("skills"):
            parts.append(f"技能 {s['skills']}")
        if s.get("effects"):
            parts.append(f"技能效果 {s['effects']}")
        if s.get("unit_names"):
            parts.append(f"单位名去重 {s['unit_names']}")
        self.txt.setPlainText("单位/技能（解密自 unit_data1/skill_data1）："
                              + " / ".join(parts))

    def _load_cache(self):
        """直接读 codex_cache.json（不依赖 codex.py 是否存在）。

        ★ 好处：codex.py 被重写/删除时图鉴仍可用。
          缓存结构：{_fingerprint, data:{cat:{key:rec}}, extra, count, errors}
        """
        import json
        p = os.path.join(HERE, "codex_cache.json")
        if not os.path.exists(p):
            return None
        try:
            return json.load(open(p, encoding="utf-8"))
        except Exception:
            return None

    def refresh(self):
        cat = self.cb_cat.currentData()
        # ★ 单位/技能来自 unitdata.py（解密后的 unit_data1/skill_data1）
        if cat in ("unit", "skill"):
            self._refresh_unit(cat)
            return
        # ① 优先 codex.py（有的话，能自动重解析）
        mod = _try_import("codex")
        data, count, errs = None, {}, {}
        if mod and hasattr(mod, "stats"):
            try:
                if hasattr(mod, "load"):
                    mod.load()
                data = getattr(mod, "_DATA", None) or {}
                count = mod.stats() or {}
                errs = mod.errors() if hasattr(mod, "errors") else {}
            except Exception as e:
                self.txt.setPlainText(f"codex 加载失败: {type(e).__name__}: {e}")
        # ② 退化：直读缓存
        if not data:
            c = self._load_cache()
            if c:
                data = c.get("data") or {}
                count = c.get("count") or {}
                errs = c.get("errors") or {}
        if not data:
            self.lb.setText(
                "⚠️ 没有图鉴数据 —— 缺 codex.py 且无 codex_cache.json")
            self.txt.setPlainText(
                "图鉴数据来自本地 src_lua/config/*.lua（277 个文件，274 个明文）。\n"
                "codex.py 负责解析并缓存到 codex_cache.json。")
            return

        # 取该类的全部条目
        self.rows = []
        total = count.get(cat)
        main = data.get(cat)
        name_of = getattr(mod, "_name_of", None) if mod else None
        brief = getattr(mod, "_brief", None) if mod else None
        # ★ 星魂（命格）配置里没名字 —— 用 mapping.star_name 推
        #   data_star_base 的记录是 star=1..12（星座），
        #   data_star_break/up 的记录才有 6xxxx 命格 bid
        mp = _try_import("mapping")
        if cat == "star" and mp and hasattr(mp, "star_name"):
            _STAR_CN = {1: "白羊座", 2: "金牛座", 3: "雙子座", 4: "巨蟹座",
                        5: "獅子座", 6: "處女座", 7: "天秤座", 8: "天蠍座",
                        9: "射手座", 10: "摩羯座", 11: "水瓶座",
                        12: "雙魚座"}

            def _star_nm(_c, rec):
                bid = rec.get("id") or rec.get("bid")
                if isinstance(bid, int) and 60000 <= bid <= 69999:
                    try:
                        return mp.star_name(bid) or ""
                    except Exception:
                        pass
                st = rec.get("star")
                if isinstance(st, int) and st in _STAR_CN:
                    return _STAR_CN[st]
                return ""
            name_of = _star_nm

        if isinstance(main, dict) and main:
            self._collect(main, "", name_of, brief, cat)
        # ★ 子表也要展（如 equip 的 data_eqm_suit 11 条套装、
        #   holy_equip 的 data_suit_info 140 条、guild_skill 的 data_group 160 条）
        #   这些在 codex 的 _EXTRA 里，主表看不到
        if mod:
            try:
                extra = (getattr(mod, "_EXTRA", None) or {}).get(cat) or {}
                for sub, d in extra.items():
                    if str(sub).startswith("_") or not isinstance(d, dict):
                        continue
                    self._collect(d, f"{sub}.", name_of, brief, cat)
            except Exception:
                pass
        if not self.rows:
            self.lb.setText(
                f"「{self.cb_cat.currentText()}」"
                + (f"共 {total} 条（主表为空）" if total else "无数据"))
            self.tb.setRowCount(0)
            self._stats_text(count, errs)
            return
        self._apply()
        self._stats_text(count, errs)

    def _is_record(self, d):
        """判断 dict 是「一条记录」还是「一张子表」。

        记录 = 值基本都是标量（int/str/list）；
        子表 = 值基本都是 dict（说明它下面还有条目）。
        """
        if not isinstance(d, dict) or not d:
            return False
        nd = sum(1 for v in d.values() if isinstance(v, dict))
        return nd == 0 or nd * 2 < len(d)

    def _collect(self, d, prefix, name_of, brief, cat, depth=0):
        """递归收集条目。

        ★ 有的类别主表是**子表容器**（如 星魂 主表只有 7 个键，
          真数据在 data_star_base / data_star_name 里，合计 4320 条）。
          所以遇到「值是 dict 且不是记录」就再下一层。

        ★ 子表的值也可能是 **list**（如 `data_eqm_suit[4007]` 是
          一个含 3 条「2件/3件/4件套」的 list），也要展。
        """
        if depth > 3 or not isinstance(d, dict):
            return
        for k, v in d.items():
            if str(k).startswith("_"):
                continue
            path = f"{prefix}{k}" if not prefix else f"{prefix}.{k}"
            if isinstance(v, dict):
                if self._is_record(v):
                    self.rows.append(
                        self._to_row(path, v, name_of, brief, cat))
                else:
                    # 子表：再下一层
                    self._collect(v, path + ".", name_of, brief, cat,
                                  depth + 1)
            elif isinstance(v, list):
                # ★ list 子表：逐条展（dict 元素当记录，其它当标量）
                for i2, vv in enumerate(v[:80]):
                    if isinstance(vv, dict):
                        self.rows.append(
                            self._to_row(f"{path}[{i2}]", vv,
                                         name_of, brief, cat))
                    elif isinstance(vv, (int, float, str)) and vv != "":
                        self.rows.append(
                            {"id": f"{path}[{i2}]", "name": str(vv)[:40],
                             "key": "", "desc": ""})

    def _to_row(self, key, v, name_of=None, brief=None, cat=None):
        """把一条图鉴记录转成 (id, name, keyinfo, desc)。"""
        if not isinstance(v, dict):
            return {"id": key, "name": str(v)[:60], "key": "", "desc": ""}
        # ★ 优先用 codex 自己的取名/摘要函数（它对每类的字段名更了解）
        nm = ""
        if callable(name_of) and cat:
            try:
                nm = name_of(cat, v) or ""
            except Exception:
                nm = ""
        if not nm:
            for k in ("name", "spirit_name", "group_name", "des", "title"):
                if v.get(k):
                    nm = str(v[k])
                    break
        # 关键字段
        info = ""
        if callable(brief) and cat:
            try:
                b = brief(cat, key, v) or ""
                info = b.split("-> ", 1)[1] if "-> " in b else b
            except Exception:
                info = ""
        if not info:
            bits = []
            for k, val in v.items():
                ks = str(k)
                if ks.startswith("_") or len(bits) >= 6:
                    continue
                if isinstance(val, (int, float, str, bool)) and val != "":
                    s = str(val)
                    if len(s) <= 24:
                        bits.append(f"{ks}={s}")
            info = ", ".join(bits)
        desc = ""
        for k in ("desc", "introduce_str", "arrt_desc", "skill_desc",
                  "lock_desc", "msc", "tips_info"):
            if v.get(k):
                desc = str(v[k]).replace("\n", " ")[:120]
                break
        return {"id": v.get("id") or v.get("bid") or key,
                "name": nm, "key": info, "desc": desc}

    def _apply(self):
        kw = self.ed_search.text().strip().lower()
        rows = self.rows
        if kw:
            rows = [r for r in rows
                    if kw in str(r.get("name") or "").lower()
                    or kw in str(r.get("id") or "").lower()
                    or kw in str(r.get("key") or "").lower()]
        self.tb.setRowCount(0)
        LIMIT = 3000
        for r in rows[:LIMIT]:
            i = self.tb.rowCount()
            self.tb.insertRow(i)
            self.tb.setItem(i, 0, QtWidgets.QTableWidgetItem(str(r.get("id"))))
            self.tb.setItem(i, 1, QtWidgets.QTableWidgetItem(
                str(r.get("name") or "")))
            self.tb.setItem(i, 2, QtWidgets.QTableWidgetItem(
                str(r.get("key") or "")))
            self.tb.setItem(i, 3, QtWidgets.QTableWidgetItem(
                str(r.get("desc") or "")))
        msg = (f"「{self.cb_cat.currentText()}」{len(self.rows)} 条"
               + (f"，筛选后 {len(rows)}" if kw else ""))
        if len(rows) > LIMIT:
            msg += f"（只显示前 {LIMIT}）"
        self.lb.setText(msg)

    def _stats_text(self, st, errs=None):
        """底部汇总。

        ★ 注意两个口径：
          - `st`（codex.stats）是**主表**条数
          - 实际显示的行数**含子表**（套装/神圣套装/徽章技能…）
        """
        parts = []
        tot = 0
        if st:
            for key, label in CODEX_CATS:
                n = st.get(key)
                if n:
                    parts.append(f"{label} {n}")
                    if isinstance(n, int):
                        tot += n
        # ★ 补上 unit/skill（来自 unitdata.py，不在 codex 的 count 里）
        um = _try_import("unitdata")
        if um and hasattr(um, "stats"):
            try:
                us = um.stats() or {}
                if us.get("unit_total"):
                    parts.insert(0, f"单位 {us['unit_total']}")
                    tot += us["unit_total"]
                if us.get("skills"):
                    parts.insert(1, f"技能 {us['skills']}")
                    tot += us["skills"]
                if us.get("effects"):
                    parts.append(f"技能效果 {us['effects']}")
                    tot += us["effects"]
            except Exception:
                pass
        txt = "图鉴总量（主表）：" + " / ".join(parts) if parts else ""
        if tot:
            txt += f"\n主表合计 {tot} 条（12 类）"
        # ★ 本次实际显示（含子表）
        try:
            shown = sum(1 for _ in self.rows)
            if shown and shown != tot:
                txt += f"\n本次显示 {shown} 行（含子表：套装/神圣套装/徽章技能等）"
        except Exception:
            pass
        if errs:
            txt += "\n⚠️ 解析失败：" + ", ".join(
                f"{k}({str(v)[:30]})" for k, v in list(errs.items())[:5])
        self.txt.setPlainText(txt)


if __name__ == "__main__":
    app = QtWidgets.QApplication(sys.argv)
    w = ContentTabs()
    w.resize(900, 600)
    w.show()
    sys.exit(app.exec_())
