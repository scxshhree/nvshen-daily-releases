#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""panel_home_guildwar"""
import os
import sys

try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
_SRC_DIR = os.path.dirname(os.path.abspath(__file__))
for _p in (HERE, _SRC_DIR):
    if _p and _p not in sys.path:
        if not getattr(sys, "frozen", False):
            sys.path.insert(0, _p)

try:
    sys.stdout.reconfigure(encoding="utf-8")
except Exception:
    pass

from PyQt5 import QtCore, QtWidgets        # noqa: E402

try:
    import theme as TH
except Exception:
    TH = None

try:
    import task_feature as TF
except Exception:
    TF = None


def _c(key, default):
    """取主题色，取不到用默认。"""
    try:
        return TH.C.get(key, default) if TH else default
    except Exception:
        return default


# ======================================================================
# 枚举（全部来自 guildwar_const.lua / home_data.lua）
# ======================================================================
GUILDWAR_STATUS = {1: "未開啟", 2: "匹配中", 3: "匹配結果展示中",
                   4: "開戰中", 5: "結算中"}
GUILDWAR_POS_STATUS = {0: "正常", 1: "正在被攻擊", 2: "已淪陷"}
GUILDWAR_RESULT = {0: "戰鬥中", 1: "失敗", 2: "勝利", 3: "平局"}

#: 套装奖励档位（`home_data.lua Config.HomeData.data_suit_award`）
SUIT_AWARD_CFG = {}
for _sid in range(1, 6):
    SUIT_AWARD_CFG[_sid] = [{"id": _sid * 100 + i, "num": n}
                            for i, n in enumerate((3, 6, 10, 16), start=1)]

#: 舒适度→家园币/时（`home_data.lua home_value_rule`）
HOME_COIN_LEVELS = [
    (200, 16), (400, 20), (600, 24), (800, 28), (1000, 32),
    (1200, 36), (1400, 40), (1600, 44), (1800, 48), (2000, 52),
    (2300, 56), (2600, 60), (2900, 64), (3200, 68), (3500, 72),
    (3800, 76), (4100, 80), (4400, 84), (4700, 88), (5000, 92),
]


def home_coin_rate(soft):
    """舒适度 → 家园币每小时产出。"""
    try:
        soft = int(soft or 0)
    except (TypeError, ValueError):
        return 0
    rate = 0
    for need, val in HOME_COIN_LEVELS:
        if soft >= need:
            rate = val
    return rate


def suit_todo(set_id, collect, reward):
    """按 `homeworld_model.lua:checkSuitAwardRedStatus` 算可领档位。

    Args:
        set_id: 26013 里的 `set_id`
        collect: 26013 里的 `collect` 列表（已集齐的家具 {bid}）
        reward: 26013 里的 `reward` 列表（已领的 {id}）

    Returns:
        `[(档位id, 需要件数, 已有件数, 是否已领), …]`
    """
    have = len(collect or [])
    got = {x.get("id") for x in (reward or []) if isinstance(x, dict)}
    out = []
    for c in SUIT_AWARD_CFG.get(set_id) or []:
        out.append((c["id"], c["num"], have, c["id"] in got))
    return out


def fmt_num(v):
    """数字加千分位；None → '—'。"""
    if v is None:
        return "—"
    if isinstance(v, float):
        return "{:,.1f}".format(v)
    try:
        return "{:,}".format(int(v))
    except (TypeError, ValueError):
        return str(v)


def _as_dict(o):
    return o if isinstance(o, dict) else {}


# ======================================================================
# 表格（列定义统一，方便复用）
# ======================================================================
class _Table(QtWidgets.QTableWidget):
    """通用只读表格：给定表头与行数据直接刷。"""

    def __init__(self, headers, parent=None):
        """按 headers 建列表头（字符串列表）。"""
        super(_Table, self).__init__(0, len(headers), parent)
        self.setHorizontalHeaderLabels(headers)
        self.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        self.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        self.setAlternatingRowColors(True)
        self.verticalHeader().setVisible(False)
        self.horizontalHeader().setStretchLastSection(True)
        try:
            self.horizontalHeader().setSectionResizeMode(
                QtWidgets.QHeaderView.ResizeToContents)
        except Exception:
            pass

    def fill(self, rows):
        """rows = [[c1, c2, …], …]，整体替换。"""
        rows = list(rows or [])
        self.setRowCount(len(rows))
        for r, row in enumerate(rows):
            for c, val in enumerate(row):
                if c >= self.columnCount():
                    break
                self.setItem(r, c, QtWidgets.QTableWidgetItem(str(val)))
        self.resizeColumnsToContents()


class _InfoBar(QtWidgets.QFrame):
    """顶部信息条：若干「小标题 + 大数字」卡片。"""

    def __init__(self, parent=None):
        """建空卡片容器，`set_items` 时再填。"""
        super(_InfoBar, self).__init__(parent)
        self.setObjectName("hgInfo")
        self.setStyleSheet(
            "QFrame#hgInfo{background:%s;border:1px solid %s;"
            "border-radius:10px;}"
            % (_c("panel", "#161b22"), _c("border", "#30363d")))
        self._row = QtWidgets.QHBoxLayout(self)
        self._row.setContentsMargins(12, 8, 12, 8)
        self._row.setSpacing(18)
        self.cards = {}

    def set_items(self, items):
        """items = [(键, 标题, 值, 颜色键或None), …]，重建卡片。"""
        while self._row.count():
            it = self._row.takeAt(0)
            w = it.widget()
            if w is not None:
                w.deleteLater()
        self.cards = {}
        for key, cap, val, ck in items:
            box = QtWidgets.QVBoxLayout()
            box.setSpacing(0)
            lb_cap = QtWidgets.QLabel(str(cap))
            lb_cap.setStyleSheet(
                "color:%s;background:transparent;border:none;font-size:11px;"
                % _c("text_dim", "#8b949e"))
            lb_val = QtWidgets.QLabel(str(val))
            f = lb_val.font()
            f.setPointSize(13)
            f.setBold(True)
            lb_val.setFont(f)
            lb_val.setStyleSheet(
                "color:%s;background:transparent;border:none;"
                % _c(ck or "accent", "#58a6ff"))
            box.addWidget(lb_cap)
            box.addWidget(lb_val)
            holder = QtWidgets.QWidget()
            holder.setLayout(box)
            self._row.addWidget(holder)
            self.cards[key] = lb_val
        self._row.addStretch(0)


# ======================================================================
# 拉取线程
# ======================================================================
class _FetchWorker(QtCore.QThread):
    """后台拉数据（家园 26004/26013/26019/26020 + 公会战 24204/24200/24208/24213/24220）。"""

    fetched = QtCore.pyqtSignal(object, object)     # (home_dict, guild_dict)
    failed = QtCore.pyqtSignal(str)
    logged = QtCore.pyqtSignal(str)

    #: 家园只读命令（都实测有回包，且**不依赖家园开通**）
    HOME_CMDS = (
        ("figure", 26004, {}),
        ("suit", 26013, {}),
        ("worship", 26019, {}),
        ("rank", 26020, {}),
    )
    #: 公会战只读命令
    GUILD_CMDS = (
        ("status", 24204, {}),
        ("detail", 24200, {}),
        ("mypos", 24208, {}),
        ("rank", 24213, {}),
        ("box", 24220, {}),
    )

    def __init__(self, bot_getter, log=None, home_floor=0, parent=None):
        """记住 bot 取值函数；登录/连接由调用方负责。"""
        super(_FetchWorker, self).__init__(parent)
        self._getter = bot_getter
        self._log = log
        self._floor = int(home_floor or 0)

    def _say(self, msg):
        """往状态栏丢一行（线程安全）。"""
        self.logged.emit(str(msg))
        if callable(self._log):
            try:
                self._log(str(msg))
            except Exception:
                pass

    def run(self):
        """线程体：make_r → 家园 → 公会战 → emit。"""
        if TF is None:
            self.failed.emit("导入 task_feature 失败")
            return
        try:
            bot = self._getter() if callable(self._getter) else self._getter
        except Exception as e:
            self.failed.emit("取 bot 失败：%s" % e)
            return
        if bot is None:
            self.failed.emit("没有可用的 bot（未登录 / 未连接）")
            return

        try:
            r = TF.make_r(bot, self._say)
            n0 = len(TF.transport_errors())
            home, guild = {}, {}

            for key, cmd, vals in self.HOME_CMDS:
                try:
                    d = r.send(cmd, dict(vals), secs=7)
                except Exception as e:
                    self._say("  %s ★编码失败 %s" % (cmd, type(e).__name__))
                    continue
                home[key] = d
                v = TF.verdict_of(cmd, d)
                self._say("  %s %s" % (cmd, v))
            # 26001 只有开通（is_finish==1）才有回包；关了就不发，免得白等
            if (_as_dict(home.get("figure")).get("is_finish") == 1):
                try:
                    home["room"] = r.send(26001, {"floor": self._floor},
                                          secs=7)
                    self._say("  26001 %s"
                              % TF.verdict_of(26001, home.get("room")))
                except Exception as e:
                    self._say("  26001 ★%s" % type(e).__name__)
            else:
                self._say("  26001 跳过（家园未开通 is_finish=0）")

            for key, cmd, vals in self.GUILD_CMDS:
                try:
                    d = r.send(cmd, dict(vals), secs=7)
                except Exception as e:
                    self._say("  %s ★编码失败 %s" % (cmd, type(e).__name__))
                    continue
                guild[key] = d
                self._say("  %s %s" % (cmd, TF.verdict_of(cmd, d)))

            n1 = len(TF.transport_errors())
            if n1 > n0:
                self._say("  ★★ 期间断线：%s"
                          % (TF.transport_errors()[n0:n1],))
            self.fetched.emit(home, guild)
        except Exception as e:
            self.failed.emit("%s: %s" % (type(e).__name__, e))


# ======================================================================
# 主面板
# ======================================================================
class HomeGuildWarPanel(QtWidgets.QWidget):
    """家园 + 公会战面板（只读）。

    Tab1 家园（产出/建筑/可收）
    Tab2 公会战（报名状态/战况/排名）

    用法::

        w = HomeGuildWarPanel(bot_getter=lambda: my_bot)
        w.refresh()
    """

    def __init__(self, bot_getter=None, parent=None, log=None):
        """建 UI；bot_getter 返回 bot 或 None。"""
        super(HomeGuildWarPanel, self).__init__(parent)
        self._bot_getter = bot_getter
        self._log = log
        self._worker = None
        self._home = {}
        self._guild = {}
        self._build_ui()
        self._apply_theme()

    # ---------------- UI ----------------
    def _build_ui(self):
        """搭顶部按钮条 + 两页 Tab。"""
        root = QtWidgets.QVBoxLayout(self)
        root.setContentsMargins(10, 10, 10, 10)
        root.setSpacing(8)

        bar = QtWidgets.QHBoxLayout()
        bar.setSpacing(8)
        self.btn_refresh = QtWidgets.QPushButton("刷新")
        self.btn_refresh.setMinimumWidth(84)
        self.btn_refresh.clicked.connect(self.refresh)
        bar.addWidget(self.btn_refresh)
        self.lb_status = QtWidgets.QLabel("就绪（未拉数据）")
        self.lb_status.setStyleSheet(
            "color:%s;background:transparent;" % _c("text_dim", "#8b949e"))
        bar.addWidget(self.lb_status, 1)
        root.addLayout(bar)

        self.tabs = QtWidgets.QTabWidget()
        self.tabs.addTab(self._build_home_tab(), "家园")
        self.tabs.addTab(self._build_guild_tab(), "公会战")
        root.addWidget(self.tabs, 1)

    def _build_home_tab(self):
        """Tab1：家园（信息条 + 套装奖励表 + 家具表）。"""
        w = QtWidgets.QWidget()
        v = QtWidgets.QVBoxLayout(w)
        v.setContentsMargins(6, 6, 6, 6)
        v.setSpacing(8)

        self.home_bar = _InfoBar()
        v.addWidget(self.home_bar)

        self.lb_home_note = QtWidgets.QLabel("—")
        self.lb_home_note.setWordWrap(True)
        self.lb_home_note.setStyleSheet(
            "color:%s;background:transparent;padding:2px 4px;"
            % _c("warn", "#d29922"))
        v.addWidget(self.lb_home_note)

        g1 = QtWidgets.QGroupBox("套装奖励（26013）")
        v1 = QtWidgets.QVBoxLayout(g1)
        self.tb_suit = _Table(["套装", "档位", "已集齐", "需要", "状态"])
        v1.addWidget(self.tb_suit)
        v.addWidget(g1, 1)

        g2 = QtWidgets.QGroupBox("建筑 / 家具（26001，需家园已开通）")
        v2 = QtWidgets.QVBoxLayout(g2)
        self.tb_unit = _Table(["槽位", "家具ID", "朝向"])
        v2.addWidget(self.tb_unit)
        v.addWidget(g2, 1)
        return w

    def _build_guild_tab(self):
        """Tab2：公会战（信息条 + 据点表 + 排名表 + 宝箱表）。"""
        w = QtWidgets.QWidget()
        v = QtWidgets.QVBoxLayout(w)
        v.setContentsMargins(6, 6, 6, 6)
        v.setSpacing(8)

        self.guild_bar = _InfoBar()
        v.addWidget(self.guild_bar)

        self.lb_guild_note = QtWidgets.QLabel("—")
        self.lb_guild_note.setWordWrap(True)
        self.lb_guild_note.setStyleSheet(
            "color:%s;background:transparent;padding:2px 4px;"
            % _c("text_dim", "#8b949e"))
        v.addWidget(self.lb_guild_note)

        g1 = QtWidgets.QGroupBox("据点（24208 我方 / 24200 敌方）")
        v1 = QtWidgets.QVBoxLayout(g1)
        self.tb_pos = _Table(["归属", "位置", "名字", "战力", "血量", "状态"])
        v1.addWidget(self.tb_pos)
        v.addWidget(g1, 1)

        g2 = QtWidgets.QGroupBox("排名（24213）")
        v2 = QtWidgets.QVBoxLayout(g2)
        self.tb_rank = _Table(["名次", "名字", "战功", "星级", "等级"])
        v2.addWidget(self.tb_rank)
        v.addWidget(g2, 1)

        g3 = QtWidgets.QGroupBox("宝箱（24220）")
        v3 = QtWidgets.QVBoxLayout(g3)
        self.tb_box = _Table(["序号", "名字", "物品ID", "数量"])
        v3.addWidget(self.tb_box)
        v.addWidget(g3, 1)
        return w

    def _apply_theme(self):
        """有 theme 模块就套样式。"""
        if TH is None:
            return
        try:
            app = QtWidgets.QApplication.instance()
            if app is not None:
                TH.apply(app)
        except Exception:
            pass

    # ---------------- 数据 ----------------
    def set_bot_getter(self, fn):
        """更换取 bot 的函数。"""
        self._bot_getter = fn

    def set_data(self, home=None, guild=None):
        """直接灌数据（离线 / 回放 / 测试），不碰网络。

        Args:
            home: `{figure:…, suit:…, worship:…, rank:…, room:…}`
            guild: `{status:…, detail:…, mypos:…, rank:…, box:…}`
        """
        if home is not None:
            self._home = dict(home)
            self.update_home(self._home)
        if guild is not None:
            self._guild = dict(guild)
            self.update_guild(self._guild)

    def update_home(self, home):
        """刷新家园页（信息条 + 套装 + 家具 + 开通提示）。"""
        home = _as_dict(home)
        fig = _as_dict(home.get("figure"))
        room = _as_dict(home.get("room"))
        rank = _as_dict(home.get("rank"))
        wors = _as_dict(home.get("worship"))

        fin = fig.get("is_finish")
        opened = (fin == 1)
        soft = room.get("soft", fig.get("max_soft"))
        self.home_bar.set_items([
            ("open", "开通状态",
             "已开通" if opened else "未开通(is_finish=%s)" % fin,
             "ok" if opened else "warn"),
            ("name", "家园名", room.get("name") or "—", None),
            ("figure", "当前形象", fig.get("use_id") or "—", None),
            ("soft", "舒适度", fmt_num(soft), None),
            ("rate", "家园币产出", "%s/时" % fmt_num(home_coin_rate(soft)),
             "gold"),
            ("worship", "被点赞", fmt_num(room.get("worship")), None),
            ("myw", "今日已点赞",
             fmt_num(len(wors.get("list") or [])), None),
            ("rank", "人气名次", fmt_num(rank.get("my_rank")), None),
        ])

        if opened:
            self.lb_home_note.setText(
                "家园已开通 · 26001 房间回包正常")
        else:
            self.lb_home_note.setText(
                "★ 家园未开通（26004.is_finish=0）—— 前置是【日常任務-"
                "進階歷練】领「神秘禮物」，不是等级（open_lev=70 只是"
                "客户端检查）。未开通时 26001 无回包、26016/26021/26002 "
                "一律回业务门，属正常。")

        # ---- 套装奖励 ----
        rows = []
        for it in (_as_dict(home.get("suit")).get("list") or []):
            if not isinstance(it, dict):
                continue
            sid = it.get("set_id")
            for cid, need, have, got in suit_todo(
                    sid, it.get("collect"), it.get("reward")):
                if got:
                    st = "已领"
                elif have >= need:
                    st = "★可领"
                else:
                    st = "差 %d 件" % (need - have)
                rows.append(["套装%s" % sid, cid, have, need, st])
        self.tb_suit.fill(rows)

        # ---- 家具 ----
        rows = []
        for it in (room.get("list") or []):
            if not isinstance(it, dict):
                continue
            rows.append([it.get("index"), it.get("bid"), it.get("dir")])
        self.tb_unit.fill(rows)
        self._status("家园页已更新")

    def update_guild(self, guild):
        """刷新公会战页（信息条 + 据点 + 排名 + 宝箱）。"""
        guild = _as_dict(guild)
        st = _as_dict(guild.get("status"))
        det = _as_dict(guild.get("detail"))
        myp = _as_dict(guild.get("mypos"))
        box = _as_dict(guild.get("box"))

        status = st.get("status")
        sname = GUILDWAR_STATUS.get(status, "未知(%s)" % status)
        boxes = box.get("guild_war_box") or []
        self.guild_bar.set_items([
            ("status", "状态", sname,
             "ok" if status == 4 else "text_dim"),
            ("my", "我方", "%s(%s)" % (det.get("gname1") or "—",
                                       det.get("hp1")), None),
            ("enemy", "敌方", "%s(%s)" % (det.get("gname2") or "—",
                                          det.get("hp2")), None),
            ("count", "已挑战", fmt_num(det.get("count")), None),
            ("res", "战果", GUILDWAR_RESULT.get(det.get("result"), "—"), None),
            ("box", "宝箱", "%d 个" % len(boxes), "gold"),
            ("myp", "我方总血", fmt_num(myp.get("hp")), None),
        ])

        if status == 4:
            note = ("開戰中 —— 可以出战（24202）和领宝箱（24221）。"
                    "★ 本游戏**没有「报名」协议**：状态机由服务端按周三/"
                    "周六自动匹配（1未開啟 2匹配中 3展示中 4開戰中 5結算中）。")
        elif status is None:
            note = "没拿到 24204 回包（公会战可能未开放，或未加入公会）。"
        else:
            note = ("当前 %s —— 非开战期，24202 出战会被服务端拒绝。"
                    "★ 无「报名」协议，服务端自动匹配。" % sname)
        self.lb_guild_note.setText(note)

        # ---- 据点：敌方取 24200.defense，我方取 24208.defense ----
        rows = []
        for tag, src in (("敌方", det.get("defense")),
                         ("我方", myp.get("defense"))):
            for it in (src or []):
                if not isinstance(it, dict):
                    continue
                rows.append([tag, it.get("pos"), it.get("name"),
                             fmt_num(it.get("power")),
                             "%s/%s" % (it.get("hp"), it.get("hp_max")),
                             GUILDWAR_POS_STATUS.get(it.get("status"),
                                                     it.get("status"))])
        self.tb_pos.fill(rows)

        # ---- 排名 ----
        rows = []
        for it in (_as_dict(guild.get("rank")).get("ranks") or []):
            if not isinstance(it, dict):
                continue
            rows.append([it.get("rank"), it.get("name"),
                         it.get("war_score"), it.get("star"), it.get("lev")])
        self.tb_rank.fill(rows)

        # ---- 宝箱 ----
        rows = []
        for it in boxes:
            if not isinstance(it, dict):
                continue
            rows.append([it.get("order"), it.get("name"),
                         it.get("item_id"), it.get("item_num")])
        self.tb_box.fill(rows)
        self._status("公会战页已更新")

    # ---------------- 拉取 ----------------
    def refresh(self):
        """后台线程拉一次数据（不卡 UI）。"""
        if self._worker is not None and self._worker.isRunning():
            self._status("上一次还在拉取，请稍候…")
            return
        self.btn_refresh.setEnabled(False)
        self._status("拉取中…")
        self._worker = _FetchWorker(self._bot_getter, log=None,
                                    parent=self)
        self._worker.logged.connect(self._status)
        self._worker.fetched.connect(self._on_fetched)
        self._worker.failed.connect(self._on_failed)
        self._worker.finished.connect(self._on_done)
        self._worker.start()

    @QtCore.pyqtSlot(object, object)
    def _on_fetched(self, home, guild):
        """拉取成功：灌数据 + 更新状态。"""
        self._home = dict(home or {})
        self._guild = dict(guild or {})
        self.update_home(self._home)
        self.update_guild(self._guild)
        nh = len([k for k, v in self._home.items() if v])
        ng = len([k for k, v in self._guild.items() if v])
        self._status("拉取完成：家园 %d 项 / 公会战 %d 项" % (nh, ng))

    @QtCore.pyqtSlot(str)
    def _on_failed(self, msg):
        """拉取失败。"""
        self._status("★ 拉取失败：%s" % msg)

    @QtCore.pyqtSlot()
    def _on_done(self):
        """线程结束：恢复按钮。"""
        self.btn_refresh.setEnabled(True)

    def _status(self, msg):
        """状态栏写一行，同时转发给外部 log。"""
        self.lb_status.setText(str(msg))
        if callable(self._log):
            try:
                self._log(str(msg))
            except Exception:
                pass

    def stop(self, msec=3000):
        """停掉后台线程（关面板/退出时调）。"""
        w = self._worker
        if w is not None and w.isRunning():
            try:
                w.requestInterruption()
                w.wait(msec)
            except Exception:
                pass
        self._worker = None

    def closeEvent(self, ev):
        """关窗先停线程。"""
        self.stop()
        super(HomeGuildWarPanel, self).closeEvent(ev)


# ======================================================================
# 演示数据 / 自检 / 独立运行
# ======================================================================
def demo_data():
    """造一份演示数据（结构 1:1 对齐真服回包）。"""
    home = {
        "figure": {"use_id": 3, "max_soft": 1320,
                   "list": [{"id": 1}, {"id": 3}], "is_finish": 1},
        "room": {"name": "demo_user的小屋", "soft": 1320, "worship": 88,
                 "wall_bid": 1001, "land_bid": 2001,
                 "list": [{"bid": 3001, "index": 1, "dir": 0},
                          {"bid": 3002, "index": 2, "dir": 1}],
                 "visitors": []},
        "suit": {"list": [
            # 套装1：集齐 4 件 → 101(需3) 已领；102(需6) 差 2 件
            {"set_id": 1, "reward": [{"id": 101}],
             "collect": [{"bid": 1}, {"bid": 2}, {"bid": 3}, {"bid": 4}]},
            # 套装2：集齐 7 件 → 201(需3)/202(需6) 可领；203(需10) 差 3 件
            {"set_id": 2, "reward": [],
             "collect": [{"bid": 11}, {"bid": 12}, {"bid": 13}, {"bid": 14},
                         {"bid": 15}, {"bid": 16}, {"bid": 17}]},
        ]},
        "worship": {"list": [{"rid": 1, "srv_id": "ns_1"}]},
        "rank": {"my_rank": 42, "my_score": 1560, "rank_list": []},
    }
    guild = {
        "status": {"status": 4, "flag": 1, "start_time": 1792382400,
                   "end_time": 1792411200},
        "detail": {"count": 2, "result": 0,
                   "ranks": [{"rank": 1, "name": "demo_user"}],
                   "gname1": "那那这这", "hp1": 19, "buff_lev1": 0,
                   "gname2": "熬夜修仙", "g_id": 50, "g_sid": "ns_414",
                   "hp2": 44,
                   "defense": [
                       {"pos": 18, "name": "某某", "power": 3079745,
                        "hp": 0, "hp_max": 3, "status": 0},
                       {"pos": 17, "name": "戰魂六無憂", "power": 5790738,
                        "hp": 3, "hp_max": 3, "status": 0},
                   ]},
        "mypos": {"hp": 19, "defense": [
            {"pos": 16, "name": "demo_user", "power": 5433442,
             "hp": 0, "hp_max": 3, "status": 0},
            {"pos": 15, "name": "demo_user二一", "power": 6167259,
             "hp": 1, "hp_max": 3, "status": 1},
        ]},
        "rank": {"ranks": [
            {"rank": 1, "name": "demo_user", "war_score": 277, "star": 6, "lev": 241},
            {"rank": 2, "name": "抢宝石是狗杂", "war_score": 210, "star": 6,
             "lev": 202},
        ]},
        "box": {"result": 1, "end_time": 1792180800, "status": 1,
                "guild_war_box": [
                    {"order": 16, "name": "淫姬狐", "item_id": 10,
                     "item_num": 600},
                    {"order": 15, "name": "抢宝石是狗杂", "item_id": 10,
                     "item_num": 600},
                ]},
    }
    return home, guild


def selftest():
    """不开 GUI 自检：档位判定 / 产出换算 / 演示数据形状。"""
    ok = True

    # 1) 档位表：5 套 × 4 档 = 20 档，id 101~504
    ids = [c["id"] for s in SUIT_AWARD_CFG.values() for c in s]
    assert len(ids) == 20, ids
    assert min(ids) == 101 and max(ids) == 504, ids
    print("① 套装档位表 20 档 101~504  OK")

    # 2) 可领判定：需要 3 件，现有 4 件，未领 → 可领
    r = suit_todo(1, [{"bid": 1}, {"bid": 2}, {"bid": 3}, {"bid": 4}], [])
    assert r[0] == (101, 3, 4, False), r
    assert r[1] == (102, 6, 4, False), r
    print("② suit_todo 101 可领(4>=3) / 102 差2件  OK")

    # 3) 已领就不再算可领
    r = suit_todo(1, [{"bid": 1}, {"bid": 2}, {"bid": 3}], [{"id": 101}])
    assert r[0][3] is True, r
    print("③ 已领档位 got=True  OK")

    # 4) 家园币产出换算（表来自 home_data.lua home_value_rule，已逐档核对）
    assert home_coin_rate(0) == 0
    assert home_coin_rate(199) == 0
    assert home_coin_rate(200) == 16
    assert home_coin_rate(1200) == 36
    assert home_coin_rate(1320) == 36        # 1200~1399 都是 36
    assert home_coin_rate(1400) == 40
    assert home_coin_rate(9999) == 92        # 上限 5000 → 92
    print("④ home_coin_rate 0/199/200/1200/1320/1400/9999 "
          "= 0/0/16/36/36/40/92  OK")

    # 5) 枚举齐全
    assert sorted(GUILDWAR_STATUS) == [1, 2, 3, 4, 5]
    assert sorted(GUILDWAR_POS_STATUS) == [0, 1, 2]
    assert sorted(GUILDWAR_RESULT) == [0, 1, 2, 3]
    print("⑤ 公会战枚举 状态5档/据点3档/战果4档  OK")

    # 6) 演示数据结构
    home, guild = demo_data()
    for k in ("figure", "room", "suit", "worship", "rank"):
        assert k in home, k
    for k in ("status", "detail", "mypos", "rank", "box"):
        assert k in guild, k
    print("⑥ demo_data 家园 5 键 / 公会战 5 键  OK")

    print("\n★ selftest 全部通过" if ok else "\n★ selftest 失败")
    return 0 if ok else 1


def main():
    """命令行入口：--selftest / -a -p 真登录 / 默认演示。"""
    argv = sys.argv[1:]
    if "--selftest" in argv:
        return selftest()

    acc = pw = None
    if "-a" in argv:
        i = argv.index("-a")
        acc = argv[i + 1] if i + 1 < len(argv) else None
    if "-p" in argv:
        i = argv.index("-p")
        pw = argv[i + 1] if i + 1 < len(argv) else None

    app = QtWidgets.QApplication.instance() or QtWidgets.QApplication(argv)

    bot_getter = None
    holder = {}

    if acc and pw:
        try:
            from offline_login3 import OfflineLogin
            ol = OfflineLogin(acc, pw, log=print)
            roles = ol.fetch_roles()
            if roles:
                role = max(roles, key=lambda x: x.get("lev") or 0)
                holder["bot"] = ol.connect(role)
                print("★ 已登录 %s lev=%s" % (role.get("name"),
                                              role.get("lev")))
                bot_getter = lambda: holder.get("bot")
            else:
                print("★ 登录失败：%s" % ol.last_error)
        except Exception as e:
            print("★ 登录异常 %s: %s" % (type(e).__name__, e))

    w = HomeGuildWarPanel(bot_getter=bot_getter)
    w.setWindowTitle("家园 + 公会战（只读）")
    w.resize(1000, 720)
    if bot_getter is None:
        home, guild = demo_data()
        w.set_data(home=home, guild=guild)
        w.lb_status.setText("演示数据（未登录）")
    else:
        QtCore.QTimer.singleShot(400, w.refresh)
    w.show()
    return app.exec_()


if __name__ == "__main__":
    sys.exit(main())
