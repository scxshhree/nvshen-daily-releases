#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""panel_pvp"""
import json
import os
import sys
import time

if sys.stdout is not None:
    try:
        sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)
    except Exception:
        pass

from PyQt5 import QtCore, QtGui, QtWidgets  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)

import whitelist as WL  # noqa: E402

# ======================================================================
# 命令号（全部只读）
# ======================================================================
CMD_AT_INFO, CMD_AT_MYTEAM = 27220, 27221
CMD_AT_RANK, CMD_AT_MATCH, CMD_AT_LOG = 27223, 27251, 27255
CMD_MP_INFO, CMD_MP_MATCH = 29000, 29016
CMD_MP_RANK, CMD_MP_LOG = 29025, 29026
CMD_EM_INFO, CMD_EM_FIGHTTIME, CMD_EM_ENEMY = 24900, 24905, 24901
CMD_EM_RECORD, CMD_EM_WARORDER = 24940, 24952

#: 表格列（三个 Tab 共用；「归属」区分 对手/排行/我的）
COLUMNS = ["归属", "名次", "队伍 / 名字", "等级", "战力", "积分",
           "公会", "区服", "自己人"]

#: `arenateam` state 语义（`arenateam_main_window.lua:434-448`）
AT_STATE = {0: "排行榜期", 1: "組隊期", 2: "挑戰期",
            3: "上賽季排行", 4: "結算期"}


def _i(v, d=0):
    try:
        return int(v or 0)
    except (TypeError, ValueError):
        return d


def _s(v, d=""):
    return str(v) if v not in (None, "") else d


def _num(v):
    """千分位（战力/积分用）。"""
    try:
        return f"{int(v or 0):,}"
    except (TypeError, ValueError):
        return str(v or "—")


def _ts(v):
    try:
        return time.strftime("%m-%d %H:%M", time.localtime(int(v)))
    except Exception:
        return "—"


class _NumCell(QtWidgets.QTableWidgetItem):
    """按数值排序的单元格（名次/等级/战力/rid 不按字符串排）。"""

    def __lt__(self, other):
        a = self.data(QtCore.Qt.UserRole)
        b = other.data(QtCore.Qt.UserRole)
        if a is None or b is None:
            return super().__lt__(other)
        try:
            return a < b
        except TypeError:
            return str(a) < str(b)


# ======================================================================
# 只读拉取（三套）
# ======================================================================
def fetch_arenateam(r):
    from pvp_runtime import team_snapshot
    return team_snapshot(r, "arenateam")


def _legacy_fetch_arenateam(r):
    """组队竞技场只读：27220 / 27221 / 27223 / 27251（有队伍时）/ 27255。"""
    out = {"info": {}, "myteam": {}, "rank": {}, "rivals": [], "logs": [],
           "state": None, "open": False, "note": ""}
    d = r.send(CMD_AT_INFO, {}, secs=10) or {}
    out["info"] = d
    out["state"] = d.get("state")
    out["open"] = (d.get("state") == 2)
    m = r.send(CMD_AT_MYTEAM, {}, secs=8) or {}
    out["myteam"] = m
    rk = r.send(CMD_AT_RANK, {"start_rank": 1, "end_rank": 100}, secs=10) or {}
    out["rank"] = rk
    # ★ 只有有队伍时才拉对手（没队伍服务端只会回空，省一次包）
    if _i(d.get("tid")):
        rl = r.send(CMD_AT_MATCH, {}, secs=10) or {}
        out["rivals"] = rl.get("rival_list") or []
    lg = r.send(CMD_AT_LOG, {}, secs=8) or {}
    out["logs"] = lg.get("arena_team_log") or []
    if not out["rivals"]:
        out["note"] = ("当前无对手列表（state=%s %s；"
                       "挑战期=每周六0点~周日23点）"
                       % (d.get("state"),
                          AT_STATE.get(d.get("state"), "?")))
    return out


def fetch_arenamany(r):
    from pvp_runtime import team_snapshot
    return team_snapshot(r, "arenamany")


def _legacy_fetch_arenamany(r):
    """多人竞技只读：29000 / 29016 / 29025 / 29026。"""
    out = {"info": {}, "match": {}, "rank": {}, "logs": [],
           "state": None, "open": False, "note": ""}
    d = r.send(CMD_MP_INFO, {}, secs=10) or {}
    out["info"] = d
    out["state"] = d.get("state")
    out["open"] = (d.get("state") == 1)
    m = r.send(CMD_MP_MATCH, {}, secs=10) or {}
    out["match"] = m
    rk = r.send(CMD_MP_RANK, {"start_num": 1, "end_num": 30}, secs=9) or {}
    out["rank"] = rk
    lg = r.send(CMD_MP_LOG, {}, secs=8) or {}
    out["logs"] = lg.get("holiday_arena_team_log") or []
    if m.get("msg"):
        out["note"] = f"29016 -> {m.get('msg')}（state={d.get('state')}）"
    elif not (m.get("atk_team_members") or m.get("def_team_members")):
        out["note"] = "29016 没有匹配信息（玩法限时，未开启时不返回队伍）"
    return out


def fetch_elitematch(r):
    """精英赛只读：24900 / 24905 / 24901 / 24940 / 24952。"""
    out = {"info": {}, "fighttime": {}, "enemy": {}, "record": {},
           "warorder": {}, "state": None, "open": False, "note": ""}
    d = r.send(CMD_EM_INFO, {}, secs=10) or {}
    out["info"] = d
    out["state"] = d.get("state")
    s = r.send(CMD_EM_FIGHTTIME, {}, secs=8) or {}
    out["fighttime"] = s
    out["open"] = (s.get("state") == 1)
    e = r.send(CMD_EM_ENEMY, {}, secs=9) or {}
    out["enemy"] = e
    rec = r.send(CMD_EM_RECORD, {"period": 0}, secs=8) or {}
    out["record"] = rec
    wo = r.send(CMD_EM_WARORDER, {}, secs=8) or {}
    out["warorder"] = wo
    if not (e.get("rand_list") or []):
        out["note"] = ("24901 当前没有 rand_list（is_match=%s）；"
                       "24902 匹配后才会出现对手"
                       % e.get("is_match"))
    return out


# ======================================================================
# 白名单判定（行级）
# ======================================================================
def mark_friend(rid=None, srv=None, name=None, gname=None):
    """返回 `(is_friend, why)`；供每行标注。"""
    try:
        bad, why = WL.is_friend(rid=rid, srv=srv, name=name, gname=gname)
        return bool(bad), why or ""
    except Exception as e:                       # noqa: BLE001
        return False, f"白名单异常 {type(e).__name__}"


def team_mark(members):
    """队伍制：任一成员是「自己人」⇒ 整队标记。返回 `(bad, why, names)`。"""
    hits = []
    for m in (members or []):
        if not isinstance(m, dict):
            continue
        bad, why = mark_friend(rid=m.get("rid"),
                               srv=m.get("sid") or m.get("srv_id"),
                               name=m.get("name"))
        if bad:
            hits.append((m.get("name"), m.get("rid"),
                         m.get("sid") or m.get("srv_id"), why))
    if not hits:
        return False, "", []
    why = "；".join(f"{h[0]}(rid={h[1]}) {h[3]}" for h in hits[:3])
    return True, why, [h[0] for h in hits if h[0]]


# ======================================================================
# 面板
# ======================================================================
class PvpPanel(QtWidgets.QWidget):
    """PVP 面板（只读）。

    Tab1 组队竞技场（队伍 / 排名 / 对手列表 / 战报）
    Tab2 多人竞技（状态 / 排行 / 匹配对手 / 战报）
    Tab3 精英赛（段位 / 赛程 / 对手 / 记录 / 战令）

    ★ 所有「对手」行都会过 `whitelist`，命中就打 ⛔ 自己人。
    """

    status = QtCore.pyqtSignal(str)

    TAB_TEAM = 0
    TAB_MANY = 1
    TAB_ELITE = 2

    def __init__(self, owner=None, parent=None, bot=None, log=None):
        par = parent
        if par is None and isinstance(owner, QtWidgets.QWidget):
            par = owner
        super().__init__(par)
        self.owner = owner
        self._ext_bot = bot
        self._log_fn = log or getattr(owner, "log", None)
        self._rshim = None
        self._rshim_bot = None
        self._busy = False
        self.data = {"arenateam": {}, "arenamany": {}, "elitematch": {}}
        self._build()
        if bot is not None:
            self._set_status("已注入 bot，点「刷新全部」开始查（只读）")

    # ------------------------------------------------------------- UI
    def _build(self):
        v = QtWidgets.QVBoxLayout(self)
        v.setContentsMargins(8, 6, 8, 6)
        v.setSpacing(6)

        # ---- 顶部：标题 + 摘要 ----
        h_top = QtWidgets.QHBoxLayout()
        self.lb_me = QtWidgets.QLabel("PVP（只读）：未进服")
        f = self.lb_me.font()
        f.setPointSize(f.pointSize() + 2)
        f.setBold(True)
        self.lb_me.setFont(f)
        self.lb_me.setTextInteractionFlags(QtCore.Qt.TextSelectableByMouse)
        h_top.addWidget(self.lb_me)
        h_top.addStretch(1)
        self.lb_wl = QtWidgets.QLabel("")
        self.lb_wl.setStyleSheet("color:#8b949e;")
        h_top.addWidget(self.lb_wl)
        v.addLayout(h_top)

        # ---- 工具条 ----
        h_bar = QtWidgets.QHBoxLayout()
        self.b_all = QtWidgets.QPushButton("刷新全部 (F5)")
        self.b_all.setStyleSheet("font-weight:bold;")
        self.b_all.setToolTip("三个 Tab 各发一遍只读查询")
        self.b_all.clicked.connect(self.refresh_all)
        h_bar.addWidget(self.b_all)

        self.b_cur = QtWidgets.QPushButton("只刷本页")
        self.b_cur.setToolTip("只刷新当前选中的 Tab")
        self.b_cur.clicked.connect(self.refresh_current)
        h_bar.addWidget(self.b_cur)

        h_bar.addSpacing(12)
        h_bar.addWidget(QtWidgets.QLabel("搜索"))
        self.ed_search = QtWidgets.QLineEdit()
        self.ed_search.setPlaceholderText("名字 / 队伍 / 公会 / 区服 / rid")
        self.ed_search.setClearButtonEnabled(True)
        self.ed_search.setMaximumWidth(240)
        self.ed_search.textChanged.connect(self._apply_filter)
        h_bar.addWidget(self.ed_search)

        self.cb_only_safe = QtWidgets.QCheckBox("只显示非自己人")
        self.cb_only_safe.setToolTip(
            "勾上只显示「可打」的行（白名单没命中的）")
        self.cb_only_safe.stateChanged.connect(self._apply_filter)
        h_bar.addWidget(self.cb_only_safe)

        h_bar.addStretch(1)
        self.b_wl = QtWidgets.QPushButton("查看白名单")
        self.b_wl.setToolTip("打印 whitelist.json + all_roles.json 汇总")
        self.b_wl.clicked.connect(self.show_whitelist)
        h_bar.addWidget(self.b_wl)
        v.addLayout(h_bar)

        # ---- Tab ----
        self.tabs = QtWidgets.QTabWidget()
        self.tb_team = self._make_table()
        self.tb_many = self._make_table()
        self.tb_elite = self._make_table()
        self.tabs.addTab(self._wrap(
            self.tb_team,
            "27220 我的队伍 / 27223 排行 / 27251 对手 / 27255 战报"),
            "组队竞技场")
        self.tabs.addTab(self._wrap(
            self.tb_many,
            "29000 状态 / 29016 匹配对手 / 29025 排行 / 29026 战报"),
            "多人竞技")
        self.tabs.addTab(self._wrap(
            self.tb_elite,
            "24900 段位 / 24905 赛程 / 24901 对手 / 24940 记录 / 24952 战令"),
            "精英赛")
        self.tabs.currentChanged.connect(
            lambda _i: self._apply_filter())
        v.addWidget(self.tabs, 1)

        # ---- 状态栏 ----
        self.lb_status = QtWidgets.QLabel("未进服：点「刷新全部」或先登录进服")
        self.lb_status.setStyleSheet("color:#8b949e;")
        self.lb_status.setWordWrap(True)
        v.addWidget(self.lb_status)

    def _make_table(self):
        tb = QtWidgets.QTableWidget(0, len(COLUMNS))
        tb.setHorizontalHeaderLabels(COLUMNS)
        tb.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        tb.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        tb.setSelectionMode(QtWidgets.QAbstractItemView.SingleSelection)
        tb.setAlternatingRowColors(True)
        tb.verticalHeader().setDefaultSectionSize(20)
        tb.setSortingEnabled(True)
        hh = tb.horizontalHeader()
        hh.setSortIndicator(0, QtCore.Qt.AscendingOrder)
        hh.setSectionResizeMode(0, QtWidgets.QHeaderView.ResizeToContents)
        hh.setSectionResizeMode(2, QtWidgets.QHeaderView.Stretch)
        for c in (1, 3, 4, 5, 6, 8):
            hh.setSectionResizeMode(c, QtWidgets.QHeaderView.ResizeToContents)
        hh.setSectionResizeMode(7, QtWidgets.QHeaderView.Fixed)
        tb.setColumnWidth(7, 88)
        tb.setToolTip("只读面板：所有查询都不消耗次数")
        return tb

    def _wrap(self, tb, hint):
        w = QtWidgets.QWidget()
        v = QtWidgets.QVBoxLayout(w)
        v.setContentsMargins(4, 4, 4, 4)
        v.setSpacing(4)
        lb = QtWidgets.QLabel(hint + "　·　表头可点排序　·　⛔= 白名单命中")
        lb.setStyleSheet("color:#8b949e;")
        v.addWidget(lb)
        v.addWidget(tb, 1)
        return w

    # ------------------------------------------------------------- bot
    def set_bot(self, bot):
        self._ext_bot = bot
        self._rshim = None
        self._rshim_bot = None
        self._set_status("bot 已更新，点「刷新全部」" if bot else "bot 已清空")

    def _bot(self):
        if self._ext_bot is not None:
            return self._ext_bot
        o = self.owner
        if o is not None:
            getter = getattr(o, "get_bot", None)
            if callable(getter):
                try:
                    b = getter()
                except Exception:                # noqa: BLE001
                    b = None
                if b is not None:
                    return b
            b = getattr(o, "bot", None)
            if b is not None:
                return b
        return None

    def _r(self):
        bot = self._bot()
        if bot is None:
            return None
        if self._rshim is not None and self._rshim_bot is bot:
            return self._rshim
        try:
            import task_feature as TF
            self._rshim = TF.make_r(bot, self._log)
        except Exception as e:                   # noqa: BLE001
            self._set_status(f"❌ make_r 失败 {type(e).__name__}: {e}")
            return None
        self._rshim_bot = bot
        return self._rshim

    def _log(self, s):
        fn = self._log_fn
        if callable(fn):
            try:
                fn(s)
                return
            except Exception:                    # noqa: BLE001
                pass
        print(s)

    # ------------------------------------------------------------ 刷新
    def refresh(self):
        """约定入口（主界面 refresh_all 会调它）。"""
        self.refresh_all()

    def refresh_all(self):
        self.refresh_team(quiet=True)
        self.refresh_many(quiet=True)
        self.refresh_elite(quiet=True)
        self._update_header()

    def refresh_current(self):
        i = self.tabs.currentIndex()
        if i == self.TAB_TEAM:
            self.refresh_team()
        elif i == self.TAB_MANY:
            self.refresh_many()
        else:
            self.refresh_elite()
        self._update_header()

    def _guard(self):
        r = self._r()
        if r is None:
            self._set_status("⚠️ 未进服：没有 bot（先登录进服，或 set_bot(bot)）")
            return None
        if self._busy:
            self._set_status("⏳ 上一次查询还没回来，等一下")
            return None
        return r

    def refresh_team(self, quiet=False):
        r = self._guard()
        if r is None:
            return
        self._busy = True
        t0 = time.time()
        if not quiet:
            self._set_status("⏳ 查组队竞技场（27220/27221/27223/27251/27255）…")
        QtWidgets.QApplication.setOverrideCursor(QtCore.Qt.WaitCursor)
        try:
            d = fetch_arenateam(r)
        finally:
            QtWidgets.QApplication.restoreOverrideCursor()
            self._busy = False
        self.data["arenateam"] = d
        self._fill_team(d)
        n = self.tb_team.rowCount()
        self._set_status(
            f"✅ 组队竞技场 {n} 行 · state={d.get('state')}"
            f"（{AT_STATE.get(d.get('state'), '?')}）"
            f" · {d.get('note') or '正常'}"
            f" · {time.strftime('%H:%M:%S')}（{time.time()-t0:.1f}s）")
        self._log(f"[PVP] 组队竞技场 state={d.get('state')} 行={n}")

    def refresh_many(self, quiet=False):
        r = self._guard()
        if r is None:
            return
        self._busy = True
        t0 = time.time()
        if not quiet:
            self._set_status("⏳ 查多人擂臺状态、排行和战报…")
        QtWidgets.QApplication.setOverrideCursor(QtCore.Qt.WaitCursor)
        try:
            d = fetch_arenamany(r)
        finally:
            QtWidgets.QApplication.restoreOverrideCursor()
            self._busy = False
        self.data["arenamany"] = d
        self._fill_many(d)
        n = self.tb_many.rowCount()
        self._set_status(
            f"✅ 多人竞技 {n} 行 · state={d.get('state')}"
            f" · {d.get('note') or '正常'}"
            f" · {time.strftime('%H:%M:%S')}（{time.time()-t0:.1f}s）")
        self._log(f"[PVP] 多人竞技 state={d.get('state')} 行={n}")

    def refresh_elite(self, quiet=False):
        r = self._guard()
        if r is None:
            return
        self._busy = True
        t0 = time.time()
        if not quiet:
            self._set_status("⏳ 查精英赛（24900/24905/24901/24940/24952）…")
        QtWidgets.QApplication.setOverrideCursor(QtCore.Qt.WaitCursor)
        try:
            d = fetch_elitematch(r)
        finally:
            QtWidgets.QApplication.restoreOverrideCursor()
            self._busy = False
        self.data["elitematch"] = d
        self._fill_elite(d)
        n = self.tb_elite.rowCount()
        left = _i((d.get("fighttime") or {}).get("end_time"))
        self._set_status(
            f"✅ 精英赛 {n} 行 · 开战={d.get('open')}"
            f"（剩余 {left // 3600}h{left % 3600 // 60}m）"
            f" · {d.get('note') or '正常'}"
            f" · {time.strftime('%H:%M:%S')}（{time.time()-t0:.1f}s）")
        self._log(f"[PVP] 精英赛 open={d.get('open')} 行={n}")

    def _update_header(self):
        """顶部一行：三个玩法的开放状态。"""
        a = self.data.get("arenateam") or {}
        m = self.data.get("arenamany") or {}
        e = self.data.get("elitematch") or {}
        bits = []
        if a:
            bits.append(f"组队竞技 {AT_STATE.get(a.get('state'), '?')}")
        if m:
            bits.append(f"多人竞技 state={m.get('state')}")
        if e:
            left = _i((e.get("fighttime") or {}).get("end_time"))
            bits.append("精英赛 " + ("开战中" if e.get("open") else "未开战")
                        + (f"（剩{left // 60}分）" if left else ""))
        self.lb_me.setText("PVP（只读）：" + "　|　".join(bits or ["未查询"]))
        try:
            cfg = WL.load()
            n_names = len(WL._CACHE.get("names") or [])
            n_rids = len(WL._CACHE.get("rids") or [])
            self.lb_wl.setText(
                f"白名单：{'启用' if cfg.get('enabled') else '停用'} · "
                f"{n_rids} 个 rid · {n_names} 个角色名 · "
                f"{len(cfg.get('name_keywords') or [])} 个关键词"
                f"（机器人可打={bool(cfg.get('allow_robots', True))}）")
        except Exception:                        # noqa: BLE001
            self.lb_wl.setText("白名单：读取失败")

    def show_whitelist(self):
        """打印白名单汇总（不动配置，只读）。"""
        try:
            cfg = WL.load()
        except Exception as e:                   # noqa: BLE001
            self._set_status(f"❌ 读白名单失败 {type(e).__name__}: {e}")
            return
        names = sorted(WL._CACHE.get("names") or [])
        rids = sorted(WL._CACHE.get("rids") or [])
        lines = [
            f"启用={cfg.get('enabled')}  机器人可打={cfg.get('allow_robots')}"
            f"  自动收角色={cfg.get('auto_from_roles')}",
            f"rid {len(rids)} 条：{rids[:12]}{' …' if len(rids) > 12 else ''}",
            f"角色名 {len(names)} 个：{names[:12]}"
            f"{' …' if len(names) > 12 else ''}",
            f"关键词：{cfg.get('name_keywords')}",
            f"公会：{cfg.get('gnames')}　区服前缀：{cfg.get('srv_prefixes')}",
        ]
        self._log("[PVP] 白名单汇总：\n  " + "\n  ".join(lines))
        self._set_status(f"白名单：{len(rids)} rid / {len(names)} 角色名 "
                         f"/ {len(cfg.get('name_keywords') or [])} 关键词")

    # ------------------------------------------------------------ 填表
    def _add_row(self, tb, cells, bad, why, note=""):
        """填一行。

        cells 共 9 列，每项可以是 `(text, sort_num_or_None)` 或裸字符串
        （裸字符串按「不参与数值排序」处理，容错用）。
        """
        norm = []
        for c in cells:
            if isinstance(c, (tuple, list)):
                norm.append((c[0], c[1] if len(c) > 1 else None))
            else:
                norm.append((c, None))
        cells = norm
        row = tb.rowCount()
        tb.insertRow(row)
        for c, (txt, num) in enumerate(cells):
            it = _NumCell(txt)
            if num is not None:
                it.setData(QtCore.Qt.UserRole, num)
            if c == 4:
                it.setTextAlignment(QtCore.Qt.AlignRight
                                    | QtCore.Qt.AlignVCenter)
            tb.setItem(row, c, it)
        mark = "⛔ 自己人" if bad else "可打"
        it = _NumCell(mark)
        it.setData(QtCore.Qt.UserRole, 1 if bad else 0)
        # 整行染色
        color = QtGui.QColor("#f85149") if bad else QtGui.QColor("#3fb950")
        it.setForeground(color)
        it.setToolTip(why or ("白名单命中" if bad else "不在白名单，可打"))
        tb.setItem(row, 8, it)
        if bad:
            for c in range(len(cells)):
                cell = tb.item(row, c)
                if cell is not None:
                    cell.setBackground(QtGui.QColor(60, 20, 20))
                    cell.setToolTip(f"⛔ 自己人：{why}")
        elif note:
            tb.item(row, 2).setToolTip(note)

    def _fill_team(self, d):
        tb = self.tb_team
        tb.setSortingEnabled(False)
        tb.setRowCount(0)
        info = d.get("info") or {}
        myteam = d.get("myteam") or {}
        # ① 我的队伍
        for m in (myteam.get("arena_team_member") or []):
            if not isinstance(m, dict):
                continue
            bad, why = mark_friend(rid=m.get("rid"), srv=m.get("sid"),
                                   name=m.get("name"))
            self._add_row(tb, [
                ("我方队伍", 0),
                ("—", None),
                (_s(info.get("team_name"), "（我的队伍）"), None),
                (str(_i(m.get("lev"))), _i(m.get("lev"))),
                ("—", None),
                (_num(info.get("score")), _i(info.get("score"))),
                ("—", None),
                (_s(m.get("sid"), "—"), None),
            ], bad, why)
        # ② 对手列表（27251）
        for x in (d.get("rivals") or []):
            if not isinstance(x, dict):
                continue
            bad, why, names = team_mark(x.get("team_members"))
            mem = "、".join(_s(mm.get("name"), "?")
                            for mm in (x.get("team_members") or [])[:3])
            self._add_row(tb, [
                ("★ 对手", 1),
                (str(_i(x.get("team_rank"))), _i(x.get("team_rank"))),
                (_s(x.get("team_name"), "?")
                 + (f"（{mem}）" if mem else ""), None),
                ("—", None),
                (_num(x.get("team_power")), _i(x.get("team_power"))),
                (_num(x.get("team_score")), _i(x.get("team_score"))),
                ("—", None),
                (_s(x.get("srv_id"), "—"), None),
            ], bad, why)
        # ③ 排行榜（27223）
        for x in (d.get("rank") or {}).get("ranks") or []:
            if not isinstance(x, dict):
                continue
            bad, why, _names = team_mark(x.get("team_members"))
            mem = "、".join(_s(mm.get("name"), "?")
                            for mm in (x.get("team_members") or [])[:3])
            self._add_row(tb, [
                ("排行", 2),
                (str(_i(x.get("rank"))), _i(x.get("rank"))),
                (_s(x.get("team_name"), "?")
                 + (f"（{mem}）" if mem else ""), None),
                ("—", None),
                (_num(x.get("team_power")), _i(x.get("team_power"))),
                (_num(x.get("score")), _i(x.get("score"))),
                ("—", None),
                ("—", None),
            ], bad, why)
        # ④ 战报（27255）
        for x in (d.get("logs") or [])[:30]:
            if not isinstance(x, dict):
                continue
            bad_a, why_a, _ = team_mark(x.get("a_team_members"))
            self._add_row(tb, [
                ("战报(攻)", 3),
                ("—", None),
                f"{_s(x.get('atk_name'), '?')} 攻 "
                f"{_s(x.get('b_team_name') or x.get('b_name'), '?')}",
                ("—", None),
                (_num(x.get("a_team_power")), _i(x.get("a_team_power"))),
                f"{_i(x.get('a_score'))}→{_i(x.get('a_new_score'))}",
                ("—", None),
                (_s(x.get("a_srv_id"), "—"), None),
            ], bad_a, why_a)
        tb.setSortingEnabled(True)
        self._apply_filter()

    def _fill_many(self, d):
        tb = self.tb_many
        tb.setSortingEnabled(False)
        tb.setRowCount(0)
        info = d.get("info") or {}
        m = d.get("match") or {}
        # ① 我方（29000.team_members）
        for x in (info.get("team_members") or []):
            if not isinstance(x, dict):
                continue
            bad, why = mark_friend(rid=x.get("rid"),
                                   srv=x.get("sid") or x.get("srv_id"),
                                   name=x.get("name"))
            self._add_row(tb, [
                ("我", 0),
                ("—", None),
                (_s(x.get("name"), "?"), None),
                (str(_i(x.get("lev"))), _i(x.get("lev"))),
                (_num(x.get("power")), _i(x.get("power"))),
                (_num(x.get("score")), _i(x.get("score"))),
                ("—", None),
                (_s(x.get("sid") or x.get("srv_id"), "—"), None),
            ], bad, why)
        # ② 匹配到的攻/守两队（29016）
        for side, tag in (("atk_team_members", "匹配·攻"),
                          ("def_team_members", "匹配·守")):
            for x in (m.get(side) or []):
                if not isinstance(x, dict):
                    continue
                bad, why = mark_friend(rid=x.get("rid"),
                                       srv=x.get("sid") or x.get("srv_id"),
                                       name=x.get("name"))
                self._add_row(tb, [
                    (tag, 1 if side == "atk_team_members" else 2),
                    ("—", None),
                    (_s(x.get("name"), "?"), None),
                    (str(_i(x.get("lev"))), _i(x.get("lev"))),
                    (_num(x.get("power")), _i(x.get("power"))),
                    (_num(x.get("score")), _i(x.get("score"))),
                    ("—", None),
                    (_s(x.get("sid") or x.get("srv_id"), "—"), None),
                ], bad, why)
        # ③ 排行榜（29025）
        for x in (d.get("rank") or {}).get("team_members") or []:
            if not isinstance(x, dict):
                continue
            bad, why = mark_friend(rid=x.get("rid"),
                                   srv=x.get("sid") or x.get("srv_id"),
                                   name=x.get("name"))
            self._add_row(tb, [
                ("排行", 3),
                (str(_i(x.get("rank"))), _i(x.get("rank"))),
                (_s(x.get("name"), "?"), None),
                (str(_i(x.get("lev"))), _i(x.get("lev"))),
                (_num(x.get("power")), _i(x.get("power"))),
                (f"{_i(x.get('score'))}"
                 f"（段{_i(x.get('score_lev'))}）", None),
                ("—", None),
                (_s(x.get("sid") or x.get("srv_id"), "—"), None),
            ], bad, why)
        # ④ 战报（29026）
        for x in (d.get("logs") or [])[:30]:
            if not isinstance(x, dict):
                continue
            self._add_row(tb, [
                ("战报", 4),
                ("—", None),
                (f"{_s(x.get('atk_name'), '?')} 攻 "
                 f"{_s(x.get('def_name'), '?')}", None),
                ("—", None),
                ("—", None),
                (f"{_i(x.get('atk_score'))} / {_i(x.get('def_score'))}",
                 None),
                ("—", None),
                (_s(x.get("atk_srv_id"), "—"), None),
            ], False, "")
        tb.setSortingEnabled(True)
        self._apply_filter()

    def _fill_elite(self, d):
        tb = self.tb_elite
        tb.setSortingEnabled(False)
        tb.setRowCount(0)
        info = d.get("info") or {}
        rec = d.get("record") or {}
        # ① 我自己
        self._add_row(tb, [
            ("我", 0),
            (str(_i(info.get("rank"))), _i(info.get("rank"))),
            (f"{_s(info.get('name'), '我')}"
             f"（段位 {_i(info.get('lev'))}）", None),
            ("—", None),
            ("—", None),
            (_num(info.get("score")), _i(info.get("score"))),
            ("—", None),
            ("—", None),
        ], *mark_friend(rid=info.get("rid"), srv=info.get("srv_id"),
                        name=info.get("name")))
        # ② 对手（24901 rand_list）★ 白名单主战场
        for x in (d.get("enemy") or {}).get("rand_list") or []:
            if not isinstance(x, dict):
                continue
            bad, why = mark_friend(rid=x.get("rid"), srv=x.get("srv_id"),
                                   name=x.get("name"),
                                   gname=x.get("gname"))
            self._add_row(tb, [
                ("★ 对手", 1),
                ("—", None),
                (f"{_s(x.get('name'), '?')}"
                 f"（段位 {_i(x.get('elite_lev'))}）", None),
                (str(_i(x.get("lev"))), _i(x.get("lev"))),
                (_num(x.get("power")), _i(x.get("power"))),
                (_num(x.get("score")), _i(x.get("score"))),
                (_s(x.get("gname"), "—"), None),
                (_s(x.get("srv_id"), "—"), None),
            ], bad, why)
        # ③ 个人记录里的「最佳对手」（24940 会带一个玩家对象）
        if rec.get("name"):
            bad, why = mark_friend(rid=rec.get("rid"), srv=rec.get("srv_id"),
                                   name=rec.get("name"),
                                   gname=rec.get("gname"))
            self._add_row(tb, [
                ("记录·MVP", 2),
                (str(_i(rec.get("log_rank"))), _i(rec.get("log_rank"))),
                (f"{_s(rec.get('name'), '?')}"
                 f"（段位 {_i(rec.get('elite_lev'))}）", None),
                (str(_i(rec.get("lev"))), _i(rec.get("lev"))),
                (_num((rec.get("power") or [{}])[0].get("power")
                      if isinstance(rec.get("power"), list) else 0),
                 _i((rec.get("power") or [{}])[0].get("power")
                    if isinstance(rec.get("power"), list) else 0)),
                (_num(rec.get("score")), _i(rec.get("score"))),
                (_s(rec.get("gname"), "—"), None),
                (_s(rec.get("srv_id"), "—"), None),
            ], bad, why)
        # ④ 我的战报汇总（24940 是单条记录，不是列表）
        if rec:
            self._add_row(tb, [
                ("我的记录", 3),
                ("—", None),
                (f"胜 {_i(rec.get('combat_win_count1'))}"
                 f"/{_i(rec.get('combat_all_count1'))}（王者赛 "
                 f"{_i(rec.get('combat_win_count2'))}"
                 f"/{_i(rec.get('combat_all_count2'))}）连胜 "
                 f"{_i(rec.get('winning_streak'))}", None),
                ("—", None),
                ("—", None),
                (f"最高段位 {_i(rec.get('max_lev'))} / "
                 f"最高分 {_i(rec.get('max_score'))}", None),
                ("—", None),
                ("—", None),
            ], False, "")
        # ⑤ 段位奖励档位（24900.lev_reward）
        for x in (info.get("lev_reward") or []):
            if not isinstance(x, dict):
                continue
            flag = _i(x.get("flag"))
            tag = {0: "未达成", 1: "★可领", 2: "已领"}.get(flag, str(flag))
            self._add_row(tb, [
                ("段位奖励", 4),
                ("—", None),
                f"段位 {_i(x.get('lev'))} 奖励（{tag}）",
                ("—", None),
                ("—", None),
                ("—", None),
                ("—", None),
                ("—", None),
            ], False, "", note=f"flag={flag}")
        tb.setSortingEnabled(True)
        self._apply_filter()

    # ------------------------------------------------------------ 过滤
    def _apply_filter(self, *_a):
        key = _s(self.ed_search.text()).strip().lower()
        safe_only = bool(self.cb_only_safe.isChecked())
        for t in (self.tb_team, self.tb_many, self.tb_elite):
            for r in range(t.rowCount()):
                hide = False
                if safe_only:
                    it = t.item(r, 8)
                    if it is not None and _i(
                            it.data(QtCore.Qt.UserRole)) == 1:
                        hide = True
                if not hide and key:
                    buf = []
                    for c in (0, 2, 6, 7):
                        it = t.item(r, c)
                        if it is not None:
                            buf.append(it.text().lower())
                    hide = key not in " ".join(buf)
                t.setRowHidden(r, hide)

    def _set_status(self, s):
        self.lb_status.setText(s)
        try:
            self.status.emit(s)
        except Exception:                        # noqa: BLE001
            pass

    # ------------------------------------------------------------ 自检
    def _selftest_data(self):
        """用假数据填一遍（不联网），验证界面与白名单标注。"""
        fake_team = {
            "state": 2,
            "info": {"team_name": "测试队", "score": 1200, "state": 2,
                     "tid": 123},
            "myteam": {"arena_team_member": [
                {"rid": 319035, "sid": "ns_472", "name": "demo_user",
                 "lev": 170, "pos": 1},
                {"rid": 999001, "sid": "ns_472", "name": "路人甲",
                 "lev": 160, "pos": 2},
            ]},
            "rivals": [
                {"tid": 456, "srv_id": "ns_472", "team_name": "敌队A",
                 "team_power": 20000000, "team_rank": 12, "team_score": 1300,
                 "team_members": [
                     {"rid": 319039, "sid": "ns_472", "name": "demo_user"},
                     {"rid": 123, "sid": "ns_472", "name": "某路人"}]},
                {"tid": 789, "srv_id": "ns_500", "team_name": "敌队B",
                 "team_power": 15000000, "team_rank": 30, "team_score": 1100,
                 "team_members": [
                     {"rid": 777, "sid": "ns_500", "name": "无名氏"},
                     {"rid": 888, "sid": "ns_500", "name": "另一个"}]},
            ],
            "rank": {"my_rank": 12, "my_score": 1200, "ranks": [
                {"rank": 1, "team_name": "第一队", "score": 1500,
                 "team_power": 30000000,
                 "team_members": [{"rid": 319040, "sid": "ns_472",
                                   "name": "demo_user"}]},
                {"rank": 2, "team_name": "第二队", "score": 1450,
                 "team_power": 28000000,
                 "team_members": [{"rid": 1, "sid": "ns_1",
                                   "name": "外人"}]},
            ]},
            "logs": [],
            "note": "（selftest 假数据）",
        }
        fake_many = {
            "state": 1,
            "info": {"state": 1, "count": 2, "buy_count": 0,
                     "team_members": [{"rid": 319035, "sid": "ns_472",
                                       "name": "demo_user", "lev": 170,
                                       "power": 10000000, "score": 1100}]},
            "match": {"atk_team_members": [
                {"rid": 319035, "sid": "ns_472", "name": "demo_user",
                 "lev": 170, "power": 10000000, "pos": 1}],
                "def_team_members": [
                    {"rid": 319036, "sid": "ns_472", "name": "demo_user",
                     "lev": 170, "power": 9000000, "pos": 1}],
                "ref_count": 3, "is_enter": 1},
            "rank": {"rank": 5, "team_members": [
                {"rank": 1, "rid": 319037, "sid": "ns_472", "name": "demo_user",
                 "lev": 179, "power": 12000000, "score": 1300,
                 "score_lev": 3}]},
            "logs": [],
            "note": "（selftest 假数据）",
        }
        fake_elite = {
            "state": 3,
            "open": True,
            "info": {"lev": 7, "score": 105, "rank": 51, "state": 3,
                     "rid": 319035, "srv_id": "ns_472", "name": "demo_user",
                     "day_combat_count": 6, "day_buy_count": 0,
                     "day_max_buy_count": 10, "is_skip": 1,
                     "lev_reward": [{"lev": 6, "flag": 2},
                                    {"lev": 7, "flag": 2},
                                    {"lev": 8, "flag": 0}]},
            "fighttime": {"state": 1, "end_time": 14366},
            "enemy": {"is_match": 0, "rand_list": [
                {"rid": 319039, "srv_id": "ns_472", "name": "demo_user",
                 "gname": "那那这这", "lev": 168, "power": 10062983,
                 "score": 1695, "elite_lev": 7},
                {"rid": 435238, "srv_id": "ns_498", "name": "神聖南七夜",
                 "gname": "摸大奶", "lev": 165, "power": 6224673,
                 "score": 1600, "elite_lev": 9},
            ]},
            "record": {"name": "浮誇半傳說", "rid": 340165, "srv_id": "ns_477",
                       "gname": "海纳百川", "lev": 168, "elite_lev": 13,
                       "score": 5407, "log_rank": 17,
                       "combat_win_count1": 645, "combat_all_count1": 1048,
                       "combat_win_count2": 0, "combat_all_count2": 0,
                       "winning_streak": 10, "max_lev": 13,
                       "max_score": 2687,
                       "power": [{"order": 1, "power": 7694135}]},
            "warorder": {"period": 2, "cur_day": 10, "lev": 0},
            "note": "（selftest 假数据）",
        }
        self.data = {"arenateam": fake_team, "arenamany": fake_many,
                     "elitematch": fake_elite}
        self._fill_team(fake_team)
        self._fill_many(fake_many)
        self._fill_elite(fake_elite)
        self._update_header()
        self._set_status("selftest：假数据已填（不联网），"
                         "红底行 = 白名单命中（自己人）")


# ======================================================================
# CLI
# ======================================================================
ACCOUNTS = {
    "demo_user": ("demo_user", "gjx", "ns_472"),
    "demo_user": ("demo_user", "gjx", "ns_472"),
    "demo_user": ("demo_user", "gjx", "ns_472"),
    "demo_user": ("demo_user", "gjx", "ns_471"),
    "demo_user": ("demo_user", "plus18", "ns_472"),
}


def _login(acc):
    from offline_login3 import OfflineLogin
    pwd, ch, srv = ACCOUNTS.get(acc, ("demo_user", "gjx", "ns_472"))
    ol = OfflineLogin(acc, pwd, log=lambda *a: None, channel=ch)
    rs = ol.fetch_roles(srv)
    if not rs:
        return None, None
    pick = next((x for x in rs if str(x.get("srv_id")) == srv),
                max(rs, key=lambda x: x.get("lev") or 0))
    return ol, pick


def main():
    acc = "demo_user"
    if "--acc" in sys.argv:
        i = sys.argv.index("--acc")
        if i + 1 < len(sys.argv):
            acc = sys.argv[i + 1]
    selftest = "--selftest" in sys.argv
    once = "--once" in sys.argv

    app = QtWidgets.QApplication(sys.argv[:1]) if not once else None
    if once:
        import task_feature as TF
        ol, pick = _login(acc)
        if not pick:
            print("❌ 登录失败")
            return 1
        print(f"★ {acc} {pick.get('name')} lev={pick.get('lev')} "
              f"@{pick.get('srv_id')}")
        bot = ol.connect(pick)
        try:
            r = TF.make_r(bot, print)
            for name, fn in (("组队竞技场", fetch_arenateam),
                             ("多人竞技", fetch_arenamany),
                             ("精英赛", fetch_elitematch)):
                d = fn(r)
                print(f"\n=== {name} ===")
                print(json.dumps({k: v for k, v in d.items()},
                                 ensure_ascii=False, indent=1,
                                 default=str)[:2400])
        finally:
            try:
                bot.close()
            except Exception:
                pass
        return 0

    w = PvpPanel()
    w.setWindowTitle("PVP 面板（只读）— 组队竞技场 / 多人竞技 / 精英赛")
    w.resize(1180, 700)
    if selftest:
        w._selftest_data()
    else:
        def _boot():
            ol, pick = _login(acc)
            if not pick:
                w._set_status("❌ 登录失败（可先用 --selftest 看界面）")
                return
            bot = ol.connect(pick)
            if bot is None:
                w._set_status("❌ 进服失败")
                return
            w._bot_obj = bot
            w.set_bot(bot)
            w._set_status(f"已进服：{pick.get('name')}，点「刷新全部」")
        QtCore.QTimer.singleShot(60, _boot)
    w.show()
    return app.exec_()


if __name__ == "__main__":
    sys.exit(main() or 0)
