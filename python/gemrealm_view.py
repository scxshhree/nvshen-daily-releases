#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★★ 宝石秘境「玩家列表」页签 —— 看谁占了坑，一键锁定。


> 「锁定仇人的话，是不是可以显示一个 当前房间内宝石秘境玩家列表，
>   写上ID（外显名字）和nemesis_id，到时候锁头就写人家的内置id锁头打
>   然后这个宝石秘境有五个房间，你确定都能扫一遍了是吧，
>   共计5个高级坑，15个中级坑」
>
> 「那就都做一下，max上限也拉大一点」

## ★ 坑位等级规律（真服实测确认）

```
hole_id = 1        → 高級守衛    （5 房 × 1  = 5）
hole_id = 2, 3, 4  → 中級守衛    （5 房 × 3  = 15）
hole_id = 5 .. 16  → 普通守衛    （5 房 × 12 = 60）
                                        合计 = 80
```
实测校验：高級 `0+5=5` ✓ / 中級 `11+4=15` ✓ / 普通 `59+1=60` ✓

## 功能

① **扫 5 房**（`30700 page_id=1..5`）列出所有坑位
② **被占的坑**逐个查 `30706` 拿 `rid`（= nemesis_id）+ 战力 + 等级
③ 表格显示：`位置 / 等级 / 外显名字 / nemesis_id / 战力 / 玩家等级`
④ **「★ 锁定此人」按钮** —— 直接写进任务参数 `nemesis_id`
⑤ **「复制 ID」** —— 复制到剪贴板
⑥ **筛选**：只看高级/中级/被占/空闲
"""
import sys

sys.stdout.reconfigure(encoding="utf-8") if sys.stdout else None

from PyQt5 import QtCore, QtGui, QtWidgets  # noqa: E402

import theme as TH  # noqa: E402

# ★ 守卫名（这些名字 = 没被玩家占）
GUARD_NAMES = ("普通守衛", "中級守衛", "高級守衛")

# ★ 坑位等级（实测规律）
def hole_tier(hid):
    """★ 坑位等级（真服实测：1=高級, 2-4=中級, 5-16=普通）。"""
    try:
        hid = int(hid or 0)
    except (TypeError, ValueError):
        return "?"
    if hid == 1:
        return "高級"
    if hid in (2, 3, 4):
        return "中級"
    return "普通"


TIER_COLOR = {"高級": "#e3b341", "中級": "#a371f7", "普通": "#8b949e"}


class GemRealmPanel(QtWidgets.QWidget):
    """宝石秘境玩家列表 + 一键锁定。"""

    def __init__(self, owner):
        super().__init__(owner)
        self.owner = owner            # ContentTabs
        self.rows = []                # 缓存扫到的数据
        self._build()

    # ---------------------------------------------------------------- UI
    def _build(self):
        v = QtWidgets.QVBoxLayout(self)
        v.setSpacing(6)

        # ---- 顶部工具条 ----
        h = QtWidgets.QHBoxLayout()
        b_scan = QtWidgets.QPushButton("★ 扫描 5 房")
        b_scan.setToolTip("发 30700 page_id=1..5，列出全部 80 个坑位\n"
                          "并被占的逐个查 30706 拿 nemesis_id")
        b_scan.setStyleSheet("font-weight:bold;")
        b_scan.clicked.connect(self.scan)
        h.addWidget(b_scan)

        self.cb_filter = QtWidgets.QComboBox()
        self.cb_filter.addItem("全部", "all")
        self.cb_filter.addItem("★ 只看被占", "occupied")
        self.cb_filter.addItem("★ 只看高級", "高級")
        self.cb_filter.addItem("只看中級", "中級")
        self.cb_filter.addItem("只看空位", "free")
        self.cb_filter.setToolTip("筛选要显示的坑位")
        self.cb_filter.currentIndexChanged.connect(self._refill)
        h.addWidget(QtWidgets.QLabel("筛选"))
        h.addWidget(self.cb_filter)

        h.addStretch(1)
        b_lock = QtWidgets.QPushButton("★ 锁定此人（写入 nemesis_id）")
        b_lock.setStyleSheet("font-weight:bold;")
        b_lock.setToolTip("把选中行的 nemesis_id 写进「宝石秘境」任务参数，\n"
                          "之后跑任务就只打这个人")
        b_lock.clicked.connect(self.lock_selected)
        h.addWidget(b_lock)

        b_copy = QtWidgets.QPushButton("复制 ID")
        b_copy.clicked.connect(self.copy_selected)
        h.addWidget(b_copy)
        v.addLayout(h)

        # ---- 表格 ----
        self.tb = QtWidgets.QTableWidget(0, 6)
        self.tb.setHorizontalHeaderLabels(
            ["位置", "等级", "外显名字", "nemesis_id", "战力", "玩家等级"])
        self.tb.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        self.tb.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        self.tb.setSelectionMode(QtWidgets.QAbstractItemView.SingleSelection)
        self.tb.verticalHeader().setDefaultSectionSize(20)
        hh = self.tb.horizontalHeader()
        hh.setSectionResizeMode(0, QtWidgets.QHeaderView.ResizeToContents)
        hh.setSectionResizeMode(1, QtWidgets.QHeaderView.ResizeToContents)
        hh.setSectionResizeMode(2, QtWidgets.QHeaderView.Stretch)
        hh.setSectionResizeMode(3, QtWidgets.QHeaderView.ResizeToContents)
        hh.setSectionResizeMode(4, QtWidgets.QHeaderView.ResizeToContents)
        hh.setSectionResizeMode(5, QtWidgets.QHeaderView.ResizeToContents)
        self.tb.doubleClicked.connect(lambda _i: self.lock_selected())
        v.addWidget(self.tb, 1)

        # ---- 状态栏 ----
        self.lb = QtWidgets.QLabel("点「★ 扫描 5 房」开始")
        self.lb.setProperty("role", "subtitle")
        v.addWidget(self.lb)

    # ------------------------------------------------------------ 扫描
    def _bot(self):
        try:
            return self.owner.get_bot()
        except Exception:
            return None

    def scan(self):
        bot = self._bot()
        if not bot:
            self.lb.setText("⚠️ 未进服")
            return
        log = self.owner.log
        try:
            import task_feature as TF
            r = TF.make_r(bot, log)
        except Exception as e:
            self.lb.setText(f"❌ 初始化失败 {type(e).__name__}: {e}")
            return

        self.lb.setText("正在扫 5 房…")
        QtWidgets.QApplication.processEvents()
        rows = []
        # ① 逐房拿坑位
        for pg in (1, 2, 3, 4, 5):
            try:
                d = r.send(30700, {"page_id": pg}, secs=8)
            except Exception as e:
                log(f"[宝石秘境] page={pg} 失败 {type(e).__name__}: {e}")
                continue
            for x in ((d or {}).get("hole_List") or []):
                nm = x.get("name")
                hid = x.get("hole_id")
                rows.append({
                    "page": pg, "hole": hid, "tier": hole_tier(hid),
                    "name": nm or "", "rid": 0, "power": 0, "lev": 0,
                    "free": (nm in GUARD_NAMES),
                })
            QtWidgets.QApplication.processEvents()
        n_free = sum(1 for x in rows if x["free"])
        n_occ = len(rows) - n_free
        log(f"[宝石秘境] 扫 5 房：{len(rows)} 坑，空闲 {n_free}，被占 {n_occ}")

        # ② 被占的查 30706 拿 rid
        occ = [x for x in rows if not x["free"]]
        for i, oc in enumerate(occ):
            self.lb.setText(f"查详情 {i+1}/{len(occ)}…")
            QtWidgets.QApplication.processEvents()
            try:
                det = r.send(30706, {"page_id": oc["page"],
                                     "hole_id": oc["hole"]}, secs=8)
            except Exception:
                det = None
            if det:
                oc["rid"] = det.get("rid") or 0
                oc["power"] = det.get("power") or 0
                oc["lev"] = det.get("lev") or 0
                if det.get("name"):
                    oc["name"] = det.get("name")

        self.rows = rows
        self._refill()
        # 统计
        from collections import Counter
        tc = Counter(x["tier"] for x in occ)
        self.lb.setText(
            f"✅ 5 房共 {len(rows)} 坑 | 被占 {n_occ} | "
            f"被占等级 {dict(tc)} | "
            f"要锁谁就选那一行点「★ 锁定此人」")

    # ------------------------------------------------------------ 填表
    def _refill(self):
        key = self.cb_filter.currentData()
        self.tb.setRowCount(0)
        for x in self.rows:
            if key == "occupied" and x["free"]:
                continue
            if key == "free" and not x["free"]:
                continue
            if key in ("高級", "中級", "普通") and x["tier"] != key:
                continue
            r = self.tb.rowCount()
            self.tb.insertRow(r)
            cells = [
                f"{x['page']}-{x['hole']}",
                x["tier"],
                x["name"],
                (str(x["rid"]) if x["rid"] else "—"),
                (f"{x['power']:,}" if x["power"] else "—"),
                (str(x["lev"]) if x["lev"] else "—"),
            ]
            for c, txt in enumerate(cells):
                it = QtWidgets.QTableWidgetItem(txt)
                if not x["free"]:
                    it.setForeground(QtGui.QColor("#ffffff"))
                    f = it.font()
                    f.setBold(True)
                    it.setFont(f)
                else:
                    it.setForeground(QtGui.QColor(
                        TH.palette().get("text_dim", "#8b949e")))
                if c == 1:
                    it.setForeground(QtGui.QColor(
                        TIER_COLOR.get(x["tier"], "#8b949e")))
                if c == 3 and x["rid"]:
                    it.setData(QtCore.Qt.UserRole, x["rid"])
                self.tb.setItem(r, c, it)

    # ------------------------------------------------------------ 操作
    def _selected(self):
        r = self.tb.currentRow()
        if r < 0:
            return None
        it = self.tb.item(r, 3)
        if it is None:
            return None
        rid = it.data(QtCore.Qt.UserRole)
        if not rid:
            return None
        name = self.tb.item(r, 2).text() if self.tb.item(r, 2) else ""
        pos = self.tb.item(r, 0).text() if self.tb.item(r, 0) else ""
        return {"rid": int(rid), "name": name, "pos": pos}

    def copy_selected(self):
        s = self._selected()
        if not s:
            self.lb.setText("⚠️ 先选一个**被占**的行（空位没有 nemesis_id）")
            return
        QtWidgets.QApplication.clipboard().setText(str(s["rid"]))
        self.lb.setText(f"✅ 已复制 nemesis_id={s['rid']}（{s['name']}）")

    def lock_selected(self):
        """★ 把选中行写进任务参数 `gemrealm.nemesis_id`。"""
        s = self._selected()
        if not s:
            self.lb.setText("⚠️ 先选一个**被占**的行（空位没有 nemesis_id）")
            return
        try:
            import task_config as TC
            params = TC.load_params()
            g = dict(params.get("gemrealm") or {})
            old = g.get("nemesis_id") or 0
            g["nemesis_id"] = s["rid"]
            g["nemesis_name"] = ""          # 用 id 锁就不再按名字
            g["list_players"] = True
            # 锁了人 ⇒ 至少要能抢
            if not g.get("do_rob") and not g.get("max_act"):
                g["max_act"] = 1
            params["gemrealm"] = g
            TC.save_params(params)
            self.lb.setText(
                f"✅ 已锁定 nemesis_id={s['rid']}（{s['name']} @{s['pos']}）"
                f"  原值={old}  ⇒ 跑「宝石秘境」就只打这个人")
            self.owner.log(f"[宝石秘境] ★ 已锁定 nemesis_id={s['rid']} "
                           f"（{s['name']} @{s['pos']}）")
            # 通知主窗口刷新参数缓存
            try:
                w = self.window()
                if hasattr(w, "params"):
                    w.params = params
                if hasattr(w, "_refresh_task_params"):
                    w._refresh_task_params()
            except Exception:
                pass
        except Exception as e:
            self.lb.setText(f"❌ 写入参数失败 {type(e).__name__}: {e}")
