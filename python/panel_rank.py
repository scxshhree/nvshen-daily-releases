#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""panel_rank"""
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

# ======================================================================
# 命令号
# ======================================================================
CMD_LADDER_RANK = 24309     # ★ 跨服天梯榜（256 条）
CMD_LADDER_INFO = 24300     # ★ 天梯基础信息（rank / best_rank / 次数）
CMD_ARENA_LIST = 25601      # ★ 跨服竞技对手
CMD_ARENA_INFO = 25600      # 跨服竞技信息（rank / score / 次数）
CMD_ARENA_AWARD = 25607     # 次数奖励进度（本面板只读，暂不查）
CMD_RANK_INFO = 25400       # 某个排行（预留，本面板未用）
CMD_RANK_DETAIL = 25401     # 某个排行奖励信息（预留，本面板未用）
CMD_PLAYER_INFO = 10315     # ★ 玩家详情（可查任意玩家）

#: 表格列（用户指定顺序，两个 Tab 共用）
COLUMNS = ["名次", "名字", "等级", "战力", "公会", "区服", "rid"]

#: 详情弹窗里的中文字段名（10315 的 33 个字段优先按这张表翻）
FIELD_CN = {
    "rid": "角色 rid",
    "srv_id": "区服",
    "name": "名字",
    "gname": "公会",
    "lev": "等级",
    "power": "战力",
    "elite_lev": "精英等级",
    "face_id": "头像 id",
    "face_file": "头像文件",
    "face_update_time": "头像更新时间",
    "avatar_bid": "头像框 id",
    "sex": "性别",
    "vip_lev": "VIP 等级",
    "is_show_vip": "显示 VIP",
    "career": "职业",
    "gid": "公会 id",
    "gsrv_id": "公会区服",
    "honor": "荣誉值",
    "honor_list": "荣誉列表",
    "fans_num": "粉丝数",
    "fans_rank": "粉丝排名",
    "sprite_lev": "精灵等级",
    "sprites": "精灵列表",
    "is_friend": "是好友",
    "is_fanse": "我关注他",
    "is_be_fanse": "他关注我",
    "signature": "签名",
    "city": "城市",
    "city_id": "城市 id",
    "backdrop_id": "背景 id",
    "is_open_home": "开放家园",
    "room_bbs_set": "家园留言设置",
    "partner_list": "伙伴列表",
    "room_partner_list": "助战伙伴",
    "use_badges": "佩戴徽章",
}

#: 详情弹窗「概览」里字段的展示顺序（不在里面的走字典原顺序）
FIELD_ORDER = [
    "name", "rid", "srv_id", "lev", "power", "elite_lev", "gname",
    "gid", "gsrv_id", "vip_lev", "is_show_vip", "sex", "career",
    "face_id", "avatar_bid", "honor", "fans_num", "fans_rank",
    "sprite_lev", "is_friend", "is_fanse", "is_be_fanse",
    "signature", "city", "city_id", "backdrop_id", "is_open_home",
    "room_bbs_set", "use_badges",
]

#: 这些键是列表 ⇒ 不进「概览」的标量表单，单独进「伙伴」页
LIST_KEYS = ("partner_list", "room_partner_list", "sprites", "honor_list",
             "use_badges")

SEX_CN = {1: "男", 2: "女"}

#: 这些字段是 **id**，展示时不加千分位（加了复制出去就不能用）
ID_KEYS = ("rid", "gid", "face_id", "avatar_bid", "backdrop_id", "city_id")

#: 这些字段是 **unix 时间戳**，展示时转成 `YYYY-mm-dd HH:MM:SS`
TIME_KEYS = ("face_update_time", "end_time", "start_time", "combat_time")


# ======================================================================
# 小工具
# ======================================================================
def _g(d, *keys, default=None):
    """从字典里取**第一个存在且不为 None** 的键（多字段名兜底）。"""
    if not isinstance(d, dict):
        return default
    for k in keys:
        if k in d and d[k] is not None:
            return d[k]
    return default


def _i(v, default=0):
    """把任意值转成 int（失败给 default，别抛）。"""
    try:
        if v is None or v == "":
            return default
        return int(v)
    except (TypeError, ValueError):
        return default


def _s(v, default=""):
    """把任意值转成 str（None → default）。"""
    if v is None:
        return default
    return str(v)


def _fmt_num(v):
    """数字显示：`1234567` → `1,234,567`；空值 → `—`。"""
    n = _i(v, None)
    if n is None:
        return "—"
    return f"{n:,}"


def _cell_num(v):
    """表格单元的数字（0 显示成 `—`）。

    ★ 真服实测：`25601` 的 `f_list` 是**机器人对手**，
      回包长这样 —— `{"idx":3,"rid":0,"srv_id":"","name":"流浪x喬",
      "lev":0,"power":722519,"score":1000,"look":140404}`
      ⇒ `rid/lev` 是 0、`srv_id` 是空串。显示成 `0` 会让人以为
      「这是个 0 级 0 号玩家」；显示成 `—` 才符合事实（是机器人 / 无资料）。
    """
    n = _i(v, None)
    if not n:
        return "—"
    return f"{n:,}"


def _send(r, cmd, vals=None, secs=10.0, log=None):
    """发一条命令并收目标回包；**任何异常都吞成 None**。

    ★ 为什么吞：面板是只读的展示层，
      单个命令没回包（服务端不响应 / 短暂断线）不该把整个面板炸掉；
      真要排查时看 `task_feature._TRANSPORT_ERRORS` / `_ENCODE_ERRORS`。
    """
    if r is None:
        return None
    try:
        d = r.send(cmd, vals or {}, secs=secs)
    except Exception as e:                      # noqa: BLE001
        if log:
            log(f"[排行榜] {cmd} 失败 {type(e).__name__}: {e}")
        return None
    if d is None and log:
        log(f"[排行榜] {cmd} 无回包")
    return d


# ======================================================================
# 协议层（三个对外函数）
# ======================================================================
def fetch_ladder_rank(r):
    """24309 跨服天梯榜 -> {rank, best_rank, list:[...]}

    Args:
        r: `task_feature.make_r(bot, log)` 造出来的收发对象。

    Returns:
        dict:
            `rank`           我的名次（24309 优先，取不到用 24300 补）
            `best_rank`      历史最好名次
            `can_combat_num` 还能打几次
            `buy_combat_num` 已买次数
            `list`           榜单项列表，每项
                             `{rank, name, lev, power, gname, srv_id, rid}`
            `raw` / `info`   原始回包（排查用）

    ★ 榜单项字段名兜底：`name` / `lev` / `power` / `gname` 都可能缺、
      机器人（`srv_id == "robot"`）没有公会 ⇒ 统一在 `_norm_ladder` 里补。
    """
    out = {"rank": None, "best_rank": None, "can_combat_num": 0,
           "buy_combat_num": 0, "combat_time": None,
           "list": [], "raw": {}, "info": {}}
    d = _send(r, CMD_LADDER_RANK, {}, secs=12) or {}
    p = _send(r, CMD_LADDER_INFO, {}, secs=10) or {}
    out["raw"], out["info"] = d, p

    raw_list = d.get("rank_list")
    if raw_list is None:
        raw_list = d.get("list")
    if isinstance(raw_list, list):
        out["list"] = [_norm_ladder(x) for x in raw_list
                       if isinstance(x, dict)]
    # ★ rank / best_rank 用 `is None` 判断（0 是合法值：未上榜/最好第 0）
    out["rank"] = _g(d, "rank") if _g(d, "rank") is not None \
        else _g(p, "rank")
    out["best_rank"] = _g(d, "best_rank") \
        if _g(d, "best_rank") is not None else _g(p, "best_rank")
    out["can_combat_num"] = _i(_g(p, "can_combat_num",
                                  default=d.get("can_combat_num")))
    out["buy_combat_num"] = _i(_g(p, "buy_combat_num",
                                  default=d.get("buy_combat_num")))
    out["combat_time"] = _g(p, "combat_time", "ref_time")
    return out


def _norm_ladder(x):
    """把 24309 的一条榜单项规整成面板用的 7 个字段。"""
    return {
        "rank": _i(_g(x, "rank", "idx", "order")),
        "name": _s(_g(x, "name", default="")),
        "lev": _i(_g(x, "lev", "level")),
        "power": _i(_g(x, "power", "fight_power")),
        "gname": _s(_g(x, "gname", "guild_name", default="")),
        "srv_id": _s(_g(x, "srv_id", "srv", "server", default="")),
        "rid": _i(_g(x, "rid", "role_id")),
    }


def fetch_cross_arena(r):
    """25601 跨服竞技对手 -> {rank, best_rank, score, list:[...]}

    Args:
        r: 收发对象（同 `fetch_ladder_rank`）。

    Returns:
        dict:
            `rank`      竞技排名（25600 的 `rank`）
            `best_rank` 历史最高（25600 的 `max_rank`）
            `score`     积分
            `can_combat_num` / `buy_combat_num` 次数
            `list`      对手列表，每项
                        `{rank, name, lev, power, gname, srv_id, rid}`
                        ★ 25601 的 `f_list` **没有名次字段**，这里把
                          `idx`（对手位次）当「名次」列，`gname` 留空。
            `raw` / `info` 原始回包（排查用）
    """
    out = {"rank": None, "best_rank": None, "score": None,
           "can_combat_num": 0, "buy_combat_num": 0, "ref_time": None,
           "list": [], "raw": {}, "info": {}}
    d = _send(r, CMD_ARENA_LIST, {}, secs=11) or {}
    p = _send(r, CMD_ARENA_INFO, {}, secs=10) or {}
    out["raw"], out["info"] = d, p

    fl = d.get("f_list")
    if fl is None:
        fl = d.get("list")
    if isinstance(fl, list):
        out["list"] = [_norm_arena(x) for x in fl if isinstance(x, dict)]
    out["rank"] = _g(p, "rank", "my_rank")
    out["best_rank"] = _g(p, "max_rank", "best_rank")
    out["score"] = _g(p, "score")
    out["can_combat_num"] = _i(_g(p, "can_combat_num"))
    out["buy_combat_num"] = _i(_g(p, "buy_combat_num"))
    out["ref_time"] = _g(p, "ref_time")
    return out


def _norm_arena(x):
    """把 25601 的一条对手项规整成面板用的 7 个字段。

    ★ `f_list` 项 = `{rid, srv_id, idx, name, lev, power}`
      ⇒ 「名次」列用 `idx`；没有公会字段 ⇒ `gname` 空串。
    """
    return {
        "rank": _i(_g(x, "idx", "rank", "order")),
        "name": _s(_g(x, "name", default="")),
        "lev": _i(_g(x, "lev", "level")),
        "power": _i(_g(x, "power", "fight_power")),
        "gname": _s(_g(x, "gname", "guild_name", default="")),
        "srv_id": _s(_g(x, "srv_id", "srv", default="")),
        "rid": _i(_g(x, "rid", "role_id")),
    }


def fetch_player_info(r, rid, srv_id):
    """10315 玩家详情 -> 33 个字段的 dict（查任意玩家）。

    Args:
        r: 收发对象。
        rid: 目标角色 id（内部转 int）。
        srv_id: 目标区服（如 `"ns_472"`，内部转 str）。

    Returns:
        dict: 服务端原样回包；失败给 `{}`（**不抛异常**）。
              常见键：`rid/srv_id/name/gname/lev/power/elite_lev/face_id/
              partner_list/room_partner_list/gid/gsrv_id/vip_lev/
              honor_list/fans_num/sprite_lev …`
    """
    rid_i = _i(rid)
    srv_s = _s(srv_id)
    if not rid_i or not srv_s:
        return {}
    d = _send(r, CMD_PLAYER_INFO, {"rid": rid_i, "srv_id": srv_s}, secs=11)
    if not isinstance(d, dict) or not d:
        return {}
    d.setdefault("rid", rid_i)
    d.setdefault("srv_id", srv_s)
    return d


# ======================================================================
# 详情弹窗
# ======================================================================
class PlayerDetailDialog(QtWidgets.QDialog):
    """玩家详情弹窗（10315 的 33 个字段）。

    Tab：
      · 概览 —— 标量字段（名字 / 等级 / 战力 / 公会 / 荣誉 / 粉丝 …）
      · 伙伴 —— `partner_list` + `room_partner_list`（助战单独标来源）
      · 原始 —— 完整 JSON（33 个字段一个不漏，复制走人）
    """

    def __init__(self, info, parent=None, title=None):
        """info 为 `fetch_player_info` 的回包；空 dict 也能开（显示「无数据」）。"""
        super().__init__(parent)
        self.info = info if isinstance(info, dict) else {}
        nm = _s(self.info.get("name"), "?")
        rid = _i(self.info.get("rid"))
        srv = _s(self.info.get("srv_id"))
        self.setWindowTitle(title or f"玩家详情 · {nm}")
        self.resize(760, 600)
        self._build(nm, rid, srv)

    # ---------------------------------------------------------------- UI
    def _build(self, nm, rid, srv):
        """搭界面：标题 + 三个 Tab + 底部按钮。"""
        v = QtWidgets.QVBoxLayout(self)
        v.setSpacing(8)

        head = QtWidgets.QLabel(
            f"<b style='font-size:15px;'>{nm}</b>"
            f"<span style='color:#8b949e;'>　rid={rid or '—'}"
            f"　区服={srv or '—'}　字段数={len(self.info)}</span>")
        head.setTextFormat(QtCore.Qt.RichText)
        head.setTextInteractionFlags(QtCore.Qt.TextSelectableByMouse)
        v.addWidget(head)

        tabs = QtWidgets.QTabWidget()
        tabs.addTab(self._tab_overview(), "概览")
        tabs.addTab(self._tab_partners(), "伙伴")
        tabs.addTab(self._tab_raw(), "原始字段")
        v.addWidget(tabs, 1)

        hb = QtWidgets.QHBoxLayout()
        hb.addStretch(1)
        b_copy = QtWidgets.QPushButton("复制 rid")
        b_copy.setToolTip("把 rid 复制到剪贴板（发给别人 / 写进任务参数）")
        b_copy.clicked.connect(
            lambda: QtWidgets.QApplication.clipboard().setText(str(rid)))
        hb.addWidget(b_copy)
        b_ok = QtWidgets.QPushButton("关闭")
        b_ok.clicked.connect(self.accept)
        hb.addWidget(b_ok)
        v.addLayout(hb)

    def _tab_overview(self):
        """「概览」页：标量字段的 QFormLayout（可滚动）。"""
        w = QtWidgets.QWidget()
        outer = QtWidgets.QVBoxLayout(w)
        outer.setContentsMargins(6, 6, 6, 6)

        if not self.info:
            lb = QtWidgets.QLabel("⚠️ 没有拿到 10315 回包（服务端无响应 / 已离线）")
            lb.setWordWrap(True)
            outer.addWidget(lb)
            outer.addStretch(1)
            return w

        form = QtWidgets.QFormLayout()
        form.setLabelAlignment(QtCore.Qt.AlignRight)
        form.setHorizontalSpacing(12)
        form.setVerticalSpacing(4)
        done = set()
        for k in FIELD_ORDER:
            if k in self.info:
                self._add_row(form, k, self.info[k])
                done.add(k)
        for k, val in self.info.items():        # 剩下没列到的字段兜底
            if k in done or k in LIST_KEYS:
                continue
            self._add_row(form, k, val)

        box = QtWidgets.QWidget()
        box.setLayout(form)
        sa = QtWidgets.QScrollArea()
        sa.setWidgetResizable(True)
        sa.setWidget(box)
        sa.setFrameShape(QtWidgets.QFrame.NoFrame)
        outer.addWidget(sa, 1)
        return w

    def _add_row(self, form, key, val):
        """往表单里加一行（值带中文翻译 + 数字千分位）。"""
        label = FIELD_CN.get(key, key)
        text = self._show_val(key, val)
        it = QtWidgets.QLabel(text)
        it.setTextInteractionFlags(QtCore.Qt.TextSelectableByMouse)
        it.setWordWrap(True)
        form.addRow(f"{label}：", it)

    def _show_val(self, key, val):
        """字段值 → 展示字符串（性别 / 布尔 / 大数字 / 时间戳做人话处理）。"""
        if key == "sex":
            return SEX_CN.get(_i(val), _s(val))
        if key in TIME_KEYS:                    # ★ 时间戳 → 可读时间
            n = _i(val)
            if not n:
                return "0"
            try:
                return time.strftime("%Y-%m-%d %H:%M:%S",
                                     time.localtime(n))
            except (ValueError, OSError):
                return _s(val)
        if isinstance(val, bool):
            return "是" if val else "否"
        if isinstance(val, (int, float)) and not isinstance(val, bool):
            if key in ID_KEYS:                  # ★ id 不加千分位（复制出去会废）
                return _s(val)
            if isinstance(val, float) and not float(val).is_integer():
                return _s(val)
            return f"{int(val):,}"
        if isinstance(val, list):
            return f"[{len(val)} 项]"
        if isinstance(val, dict):
            return json.dumps(val, ensure_ascii=False)[:200]
        return _s(val)

    def _tab_partners(self):
        """「伙伴」页：`partner_list` + `room_partner_list` 合并成一张表。"""
        w = QtWidgets.QWidget()
        v = QtWidgets.QVBoxLayout(w)
        v.setContentsMargins(6, 6, 6, 6)
        tb = QtWidgets.QTableWidget(0, 8)
        tb.setHorizontalHeaderLabels(
            ["来源", "id", "bid", "等级", "星级", "觉醒", "共鸣", "位置"])
        tb.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        tb.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        tb.verticalHeader().setDefaultSectionSize(20)
        hh = tb.horizontalHeader()
        hh.setSectionResizeMode(QtWidgets.QHeaderView.ResizeToContents)
        hh.setStretchLastSection(True)

        rows = []
        for key, tag in (("partner_list", "出战"),
                         ("room_partner_list", "助战")):
            for p in (self.info.get(key) or []):
                if isinstance(p, dict):
                    rows.append((tag, p))
        # ★ 战力排序没意义（伙伴没有 power 字段）⇒ 按 等级↓ / 星级↓
        rows.sort(key=lambda x: (-_i(x[1].get("lev")),
                                 -_i(x[1].get("star"))))
        tb.setRowCount(len(rows))
        for r, (tag, p) in enumerate(rows):
            cells = [tag, _s(p.get("id")), _s(p.get("bid")),
                     _s(p.get("lev")), _s(p.get("star")),
                     _s(p.get("awaken_lev")), _s(p.get("resonate_lev")),
                     _s(p.get("pos"))]
            for c, txt in enumerate(cells):
                tb.setItem(r, c, QtWidgets.QTableWidgetItem(txt))
        v.addWidget(tb, 1)
        lb = QtWidgets.QLabel(f"共 {len(rows)} 个伙伴"
                              f"（出战 {len(self.info.get('partner_list') or [])}"
                              f" / 助战 "
                              f"{len(self.info.get('room_partner_list') or [])}）")
        lb.setStyleSheet("color:#8b949e;")
        v.addWidget(lb)
        return w

    def _tab_raw(self):
        """「原始字段」页：10315 完整 JSON（33 个字段一个不漏）。"""
        te = QtWidgets.QPlainTextEdit()
        te.setReadOnly(True)
        te.setLineWrapMode(QtWidgets.QPlainTextEdit.NoWrap)
        f = QtGui.QFont("Consolas")
        f.setStyleHint(QtGui.QFont.Monospace)
        f.setPointSize(9)
        te.setFont(f)
        te.setPlainText(json.dumps(self.info, ensure_ascii=False, indent=2,
                                   default=str))
        return te


# ======================================================================
# 表格单元（数值排序）
# ======================================================================
class _NumCell(QtWidgets.QTableWidgetItem):
    """表格单元：按 `UserRole` 里的**数值**排序（战力/名次才排得对）。

    ★ 为什么：`QTableWidgetItem.__lt__` 默认比 `DisplayRole` 文本，
      `"1,000"` < `"999"` 会排反（字符串比较）⇒ 战力列必须比数值。
      文本列（名字/公会）没有 UserRole ⇒ 退回默认文本比较。
    """

    def __lt__(self, other):
        """Qt 排序入口：两边都有 UserRole 数值就比数值，否则退回文本。"""
        a = self.data(QtCore.Qt.UserRole)
        b = other.data(QtCore.Qt.UserRole) \
            if isinstance(other, QtWidgets.QTableWidgetItem) else None
        if a is not None and b is not None:
            try:
                return float(a) < float(b)
            except (TypeError, ValueError):
                pass
        return super().__lt__(other)


# ======================================================================
# 面板
# ======================================================================
class RankPanel(QtWidgets.QWidget):
    """排行榜查询面板（只读）。

    Tab：跨服天梯 / 跨服竞技对手
    表格列：名次 | 名字 | 等级 | 战力 | 公会 | 区服 | rid
    双击某行 → 弹窗显示该玩家详情（10315）

    用法 A（嵌进主界面）：`RankPanel(owner)`，owner 有 `get_bot()` 即可；
    用法 B（自己塞 bot）：`p = RankPanel(); p.set_bot(bot)`。
    """

    status = QtCore.pyqtSignal(str)

    #: tab 下标
    TAB_LADDER = 0
    TAB_ARENA = 1

    def __init__(self, owner=None, parent=None, bot=None, log=None):
        """owner 可为带 `get_bot()` 的容器；bot/log 可直接注入（独立跑用）。"""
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
        self.ladder = {"rank": None, "best_rank": None, "list": []}
        self.arena = {"rank": None, "best_rank": None, "score": None,
                      "list": []}
        self._build()
        if bot is not None:
            self._set_status("已注入 bot，点「刷新全部」开始查")

    # ---------------------------------------------------------------- UI
    def _build(self):
        """搭面板骨架：顶部名次条 + 工具条 + 两个 Tab。"""
        v = QtWidgets.QVBoxLayout(self)
        v.setContentsMargins(8, 6, 8, 6)
        v.setSpacing(6)

        # ---- 顶部：我的名次 / 最好名次 ----
        h_top = QtWidgets.QHBoxLayout()
        self.lb_me = QtWidgets.QLabel("我的名次：—   最好：—")
        f = self.lb_me.font()
        f.setPointSize(f.pointSize() + 2)
        f.setBold(True)
        self.lb_me.setFont(f)
        self.lb_me.setTextInteractionFlags(QtCore.Qt.TextSelectableByMouse)
        self.lb_me.setToolTip("24300 / 24309 的 rank + best_rank")
        h_top.addWidget(self.lb_me)
        h_top.addStretch(1)
        self.lb_extra = QtWidgets.QLabel("")
        self.lb_extra.setStyleSheet("color:#8b949e;")
        h_top.addWidget(self.lb_extra)
        v.addLayout(h_top)

        # ---- 工具条 ----
        h_bar = QtWidgets.QHBoxLayout()
        self.b_ladder = QtWidgets.QPushButton("刷新天梯 (F5)")
        self.b_ladder.setStyleSheet("font-weight:bold;")
        self.b_ladder.setToolTip("24309 跨服天梯榜 + 24300 名次")
        self.b_ladder.clicked.connect(self.refresh_ladder)
        h_bar.addWidget(self.b_ladder)

        self.b_arena = QtWidgets.QPushButton("刷新竞技对手")
        self.b_arena.setToolTip("25601 跨服竞技对手 + 25600 排名积分")
        self.b_arena.clicked.connect(self.refresh_arena)
        h_bar.addWidget(self.b_arena)

        self.b_all = QtWidgets.QPushButton("刷新全部 (F6)")
        self.b_all.setStyleSheet("font-weight:bold;")
        self.b_all.setToolTip("两个 Tab 一起刷新")
        self.b_all.clicked.connect(self.refresh_all)
        h_bar.addWidget(self.b_all)

        h_bar.addSpacing(12)
        h_bar.addWidget(QtWidgets.QLabel("搜索"))
        self.ed_search = QtWidgets.QLineEdit()
        self.ed_search.setPlaceholderText("名字 / 公会 / rid / 区服 片段")
        self.ed_search.setClearButtonEnabled(True)
        self.ed_search.setMaximumWidth(240)
        self.ed_search.textChanged.connect(self._apply_filter)
        h_bar.addWidget(self.ed_search)

        h_bar.addStretch(1)
        b_copy = QtWidgets.QPushButton("复制选中 rid")
        b_copy.setToolTip("把选中行的 rid 复制到剪贴板")
        b_copy.clicked.connect(self.copy_selected_rid)
        h_bar.addWidget(b_copy)
        v.addLayout(h_bar)

        # ---- Tab ----
        self.tabs = QtWidgets.QTabWidget()
        self.tb_ladder = self._make_table()
        self.tb_arena = self._make_table()
        self.tabs.addTab(self._wrap_tab(self.tb_ladder,
                                        "榜单项：24309（跨服天梯，最多 256 条）"),
                         "跨服天梯")
        self.tabs.addTab(self._wrap_tab(self.tb_arena,
                                        "对手项：25601（没有公会字段，「名次」= idx）"),
                         "跨服竞技对手")
        self.tabs.currentChanged.connect(lambda _i: self._apply_filter(
            self.ed_search.text()))
        v.addWidget(self.tabs, 1)

        # ---- 状态栏 ----
        self.lb_status = QtWidgets.QLabel("未进服：点「刷新天梯」或先登录进服")
        self.lb_status.setStyleSheet("color:#8b949e;")
        self.lb_status.setWordWrap(True)
        v.addWidget(self.lb_status)

    def _make_table(self):
        """造一张标准表（7 列、只读、整行选中、表头可点排序）。"""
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
        hh.setSectionResizeMode(1, QtWidgets.QHeaderView.Stretch)
        for c in (2, 3, 4, 6):
            hh.setSectionResizeMode(c, QtWidgets.QHeaderView.ResizeToContents)
        # ★ 区服列给固定宽：`ns_471` 用 ResizeToContents 会被截成 `ns_4…`
        hh.setSectionResizeMode(5, QtWidgets.QHeaderView.Fixed)
        tb.setColumnWidth(5, 88)
        tb.doubleClicked.connect(lambda _idx, t=tb: self._open_detail(t))
        tb.setToolTip("双击某行 → 10315 查该玩家详情")
        return tb

    def _wrap_tab(self, tb, hint):
        """给表格套一层（顶部一句说明 + 表格），返回 QWidget。"""
        w = QtWidgets.QWidget()
        v = QtWidgets.QVBoxLayout(w)
        v.setContentsMargins(4, 4, 4, 4)
        v.setSpacing(4)
        lb = QtWidgets.QLabel(hint + "　·　双击行看 10315 详情　·　点表头排序")
        lb.setStyleSheet("color:#8b949e;")
        v.addWidget(lb)
        v.addWidget(tb, 1)
        return w

    # ------------------------------------------------------------- bot
    def set_bot(self, bot):
        """外部注入 bot（独立跑 / 主界面换号时用）。"""
        self._ext_bot = bot
        self._rshim = None
        self._rshim_bot = None
        self._set_status("bot 已更新，点「刷新全部」" if bot else "bot 已清空")

    def _bot(self):
        """取当前 bot：注入的优先，其次 `owner.get_bot()` / `owner.bot`。"""
        if self._ext_bot is not None:
            return self._ext_bot
        o = self.owner
        if o is not None:
            getter = getattr(o, "get_bot", None)
            if callable(getter):
                try:
                    b = getter()
                except Exception:               # noqa: BLE001
                    b = None
                if b is not None:
                    return b
            b = getattr(o, "bot", None)
            if b is not None:
                return b
        return None

    def _r(self):
        """造/复用 R 收发对象（bot 换了就重建）。"""
        bot = self._bot()
        if bot is None:
            return None
        if self._rshim is not None and self._rshim_bot is bot:
            return self._rshim
        try:
            import task_feature as TF
            self._rshim = TF.make_r(bot, self._log)
        except Exception as e:                  # noqa: BLE001
            self._set_status(f"❌ make_r 失败 {type(e).__name__}: {e}")
            return None
        self._rshim_bot = bot
        return self._rshim

    # ------------------------------------------------------------ 刷新
    def refresh(self):
        """约定入口（`panel_window.refresh_all()` 优先找这个名字）⇒ 刷新全部。"""
        self.refresh_all()

    def refresh_all(self):
        """两个 Tab 一起刷新（天梯 + 竞技对手）。"""
        if self._busy:
            self._set_status("⏳ 上一次查询还没回来，等一下")
            return
        self.refresh_ladder(quiet=True)
        self.refresh_arena(quiet=True)

    def refresh_ladder(self, quiet=False):
        """查 24309 跨服天梯榜 → 填「跨服天梯」Tab → 更新顶部名次。"""
        r = self._r()
        if r is None:
            self._set_status("⚠️ 未进服：没有 bot（先登录进服，或 set_bot(bot)）")
            return
        if self._busy:
            return
        self._busy = True
        t0 = time.time()
        if not quiet:
            self._set_status("⏳ 查 24309 跨服天梯榜…")
        QtWidgets.QApplication.setOverrideCursor(QtCore.Qt.WaitCursor)
        try:
            d = fetch_ladder_rank(r)
        finally:
            QtWidgets.QApplication.restoreOverrideCursor()
            self._busy = False
        self.ladder = d
        self._fill(self.tb_ladder, d.get("list") or [])
        self._refresh_me()
        n = len(d.get("list") or [])
        if not n:
            self._set_status(f"⚠️ 24309 没拿到榜单（{time.time()-t0:.1f}s），"
                             f"可能非赛季 / 未开放")
        else:
            self._set_status(
                f"✅ 跨服天梯 {n} 条 · 我的名次 {_fmt_num(d.get('rank'))}"
                f" / 最好 {_fmt_num(d.get('best_rank'))}"
                f" · 可打 {_i(d.get('can_combat_num'))} 次"
                f" · {time.strftime('%H:%M:%S')}（{time.time()-t0:.1f}s）")
        self._log(f"[排行榜] 天梯 {n} 条 rank={d.get('rank')} "
                  f"best={d.get('best_rank')}")

    def refresh_arena(self, quiet=False):
        """查 25601 跨服竞技对手 → 填「跨服竞技对手」Tab。"""
        r = self._r()
        if r is None:
            self._set_status("⚠️ 未进服：没有 bot（先登录进服，或 set_bot(bot)）")
            return
        if self._busy:
            return
        self._busy = True
        t0 = time.time()
        if not quiet:
            self._set_status("⏳ 查 25601 跨服竞技对手…")
        QtWidgets.QApplication.setOverrideCursor(QtCore.Qt.WaitCursor)
        try:
            d = fetch_cross_arena(r)
        finally:
            QtWidgets.QApplication.restoreOverrideCursor()
            self._busy = False
        self.arena = d
        self._fill(self.tb_arena, d.get("list") or [])
        n = len(d.get("list") or [])
        if not n:
            self._set_status(f"⚠️ 25601 没拿到对手（{time.time()-t0:.1f}s），"
                             f"可能今天不开放（周二/四/六）")
        else:
            self._set_status(
                f"✅ 竞技对手 {n} 个 · 排名 {_fmt_num(d.get('rank'))}"
                f" · 积分 {_fmt_num(d.get('score'))}"
                f" · 可打 {_i(d.get('can_combat_num'))} 次"
                f" · {time.strftime('%H:%M:%S')}（{time.time()-t0:.1f}s）")
        self._log(f"[排行榜] 竞技 {n} 个 rank={d.get('rank')} "
                  f"score={d.get('score')}")

    def _refresh_me(self):
        """刷新顶部「我的名次：XXX　最好：XXX」（取天梯的值）。"""
        rk = _fmt_num(self.ladder.get("rank"))
        bs = _fmt_num(self.ladder.get("best_rank"))
        self.lb_me.setText(f"我的名次：{rk}   最好：{bs}")
        bits = []
        if self.ladder.get("can_combat_num") is not None:
            bits.append(f"天梯可打 {_i(self.ladder.get('can_combat_num'))} 次")
        if self.arena.get("score") is not None:
            bits.append(f"竞技积分 {_fmt_num(self.arena.get('score'))}")
        self.lb_extra.setText("　·　".join(bits))

    # ------------------------------------------------------------ 填表
    def _fill(self, tb, rows):
        """把 rows 填进表格（填的时候关排序，填完按原排序规则重排）。"""
        hh = tb.horizontalHeader()
        col, order = hh.sortIndicatorSection(), hh.sortIndicatorOrder()
        tb.setSortingEnabled(False)
        tb.setRowCount(0)
        tb.setRowCount(len(rows))
        for i, x in enumerate(rows):
            srv = _s(x.get("srv_id"))
            cells = [
                (_cell_num(x.get("rank")), _i(x.get("rank"))),
                (_s(x.get("name")) or "—", None),
                (_cell_num(x.get("lev")), _i(x.get("lev"))),
                (_cell_num(x.get("power")), _i(x.get("power"))),
                (_s(x.get("gname")) or "—", None),
                (srv or "—", None),
                (_cell_num(x.get("rid")), _i(x.get("rid"))),
            ]
            for c, (txt, num) in enumerate(cells):
                it = _NumCell(txt)
                if num is not None:
                    it.setData(QtCore.Qt.UserRole, num)
                if c == 6:
                    # ★ rid 单元额外挂 srv_id（双击查 10315 要用）
                    it.setData(QtCore.Qt.UserRole + 1, srv)
                if c == 1 and srv == "robot":
                    it.setForeground(QtGui.QColor("#8b949e"))   # 机器人置灰
                    it.setToolTip("机器人（srv_id=robot）")
                if c == 3 and _i(x.get("power")):
                    it.setTextAlignment(QtCore.Qt.AlignRight
                                        | QtCore.Qt.AlignVCenter)
                tb.setItem(i, c, it)
        tb.setSortingEnabled(True)
        try:
            tb.sortItems(col, order)
        except Exception:                       # noqa: BLE001
            pass
        self._apply_filter(self.ed_search.text())

    def _apply_filter(self, text):
        """按搜索框过滤两个 Tab 的行（名字/公会/rid/区服 子串）。"""
        key = _s(text).strip().lower()
        for t in (self.tb_ladder, self.tb_arena):
            for r in range(t.rowCount()):
                if not key:
                    t.setRowHidden(r, False)
                    continue
                buf = []
                for c in (1, 4, 5, 6):
                    it = t.item(r, c)
                    if it is not None:
                        buf.append(it.text().lower())
                t.setRowHidden(r, key not in " ".join(buf))

    # ------------------------------------------------------------ 交互
    def _row_target(self, tb):
        """取选中行的 (rid, srv_id, name, power, gname)，没有 → None。"""
        row = tb.currentRow()
        if row < 0:
            return None
        it = tb.item(row, 6)
        if it is None:
            return None
        rid = it.data(QtCore.Qt.UserRole)
        srv = it.data(QtCore.Qt.UserRole + 1)
        if not rid or not srv:
            return None
        name = tb.item(row, 1).text() if tb.item(row, 1) else ""
        power = tb.item(row, 3).text() if tb.item(row, 3) else ""
        gname = tb.item(row, 4).text() if tb.item(row, 4) else ""
        return {"rid": int(rid), "srv_id": _s(srv),
                "name": name, "power": power, "gname": gname}

    def copy_selected_rid(self):
        """把当前选中行的 rid 复制到剪贴板。"""
        tb = self.tb_arena if self.tabs.currentIndex() == self.TAB_ARENA \
            else self.tb_ladder
        t = self._row_target(tb)
        if not t:
            self._set_status("⚠️ 先在表格里选一行")
            return
        QtWidgets.QApplication.clipboard().setText(str(t["rid"]))
        self._set_status(f"✅ 已复制 rid={t['rid']}（{t['name']} @{t['srv_id']}）")

    def _open_detail(self, tb):
        """双击行 → 10315 查详情 → 弹窗。"""
        t = self._row_target(tb)
        if not t:
            self._set_status("⚠️ 这一行没有 rid / 区服，查不了详情")
            return
        r = self._r()
        if r is None:
            self._set_status("⚠️ 未进服，查不了 10315")
            return
        self._set_status(f"⏳ 查 10315 玩家详情 {t['name']}（{t['rid']}）…")
        QtWidgets.QApplication.setOverrideCursor(QtCore.Qt.WaitCursor)
        QtWidgets.QApplication.processEvents()
        try:
            info = fetch_player_info(r, t["rid"], t["srv_id"])
        finally:
            QtWidgets.QApplication.restoreOverrideCursor()
        if not info:
            self._set_status(f"⚠️ 10315 没回包（rid={t['rid']} "
                             f"srv={t['srv_id']}）")
            return
        self._set_status(
            f"✅ 10315 返回 {len(info)} 个字段："
            f"{info.get('name')} Lv.{info.get('lev')} "
            f"战力 {_fmt_num(info.get('power'))}")
        self._log(f"[排行榜] 10315 {t['rid']} -> {len(info)} 字段")
        dlg = PlayerDetailDialog(info, self, title=f"玩家详情 · {t['name']}")
        dlg.exec_()

    # ------------------------------------------------------------ 杂项
    def _set_status(self, s):
        """写状态栏（同时发 status 信号给宿主）。"""
        s = _s(s)
        try:
            self.lb_status.setText(s)
        except Exception:                       # noqa: BLE001
            pass
        try:
            self.status.emit(s)
        except Exception:                       # noqa: BLE001
            pass
        QtWidgets.QApplication.processEvents()

    def _log(self, s):
        """转给宿主日志（没宿主就打到 stdout）。"""
        fn = self._log_fn
        if callable(fn):
            try:
                fn(s)
                return
            except Exception:                   # noqa: BLE001
                pass
        try:
            print(s)
        except Exception:                       # noqa: BLE001
            pass

    def keyPressEvent(self, ev):
        """F5 刷天梯 / F6 刷全部。"""
        k = ev.key()
        if k == QtCore.Qt.Key_F5:
            self.refresh_ladder()
        elif k == QtCore.Qt.Key_F6:
            self.refresh_all()
        else:
            super().keyPressEvent(ev)


# ======================================================================
# 独立运行
# ======================================================================
def _pick_account():
    """从 `all_roles.json` + `account_list.json` 挑一个号（等级最高的）。

    Returns:
        (account, password, srv_id, channel) 或 None。
    """
    p_acc = os.path.join(HERE, "account_list.json")
    p_roles = os.path.join(HERE, "all_roles.json")
    if not (os.path.exists(p_acc) and os.path.exists(p_roles)):
        return None
    try:
        pwd = json.load(open(p_acc, encoding="utf-8"))
        allr = json.load(open(p_roles, encoding="utf-8"))
    except Exception:                           # noqa: BLE001
        return None
    best = None
    for acc, ent in (allr or {}).items():
        if acc not in pwd:
            continue
        ch = _s((ent or {}).get("channel"), "gjx")
        for r in ((ent or {}).get("roles") or []):
            lev = _i(r.get("lev"))
            if best is None or lev > best[0]:
                best = (lev, acc, pwd[acc], _s(r.get("srv")), ch)
    if not best:
        return None
    return best[1], best[2], best[3], best[4]


def _login(acc, pwd, srv, ch, log):
    """脱机登录 + 进服 → bot（失败给 None）。"""
    try:
        from offline_login3 import OfflineLogin
    except Exception as e:                      # noqa: BLE001
        log(f"[登录] 导入 offline_login3 失败：{type(e).__name__}: {e}")
        return None
    try:
        ol = OfflineLogin(acc, pwd, log=log, channel=ch)
        roles = ol.fetch_roles(srv or "ns_472") or []
        if not roles:
            log(f"[登录] 没拿到角色：{ol.last_error or '未知'}")
            return None
        role = None
        if srv:
            role = next((x for x in roles
                         if _s(x.get("srv_id")) == srv), None)
        if role is None:
            role = max(roles, key=lambda x: _i(x.get("lev")))
        log(f"[登录] 用角色 {role.get('name')} Lv.{role.get('lev')} "
            f"@{role.get('srv_id')}")
        bot = ol.connect(role)
        if bot is None:
            log("[登录] 进服失败（可能已在别处登录）")
            return None
        log("[登录] ✅ 已进服")
        return bot
    except Exception as e:                      # noqa: BLE001
        log(f"[登录] 异常 {type(e).__name__}: {e}")
        return None


def _selftest_rows(n=20):
    """造 n 条假榜单项（不联网，只看界面用）。"""
    names = ["demo_user", "demo_user", "demo_user", "demo_user", "雷霆超小少爺",
             "demo_user", "愛坤本坤", "優雅ii米菲", "永恆v弗納爾", "大雷老湿"]
    out = []
    for i in range(n):
        out.append({
            "rank": i + 1,
            "name": f"{names[i % len(names)]}{i // len(names) or ''}",
            "lev": 300 - i * 7,
            "power": 9000000 - i * 210000,
            "gname": ("那那这这" if i % 3 else ""),
            "srv_id": "robot" if i % 5 == 4 else f"ns_{471 + i % 3}",
            "rid": 327046 + i * 13,
        })
    return out


def _selftest_info():
    """造一份 10315 的假回包（详情弹窗自检用）。"""
    return {
        "rid": 319037, "srv_id": "ns_472", "name": "demo_user",
        "gname": "那那这这", "lev": 178, "face_id": 10305,
        "power": 5433442, "elite_lev": 13, "gid": 129, "gsrv_id": "ns_471",
        "avatar_bid": 7100, "sex": 1, "vip_lev": 2, "is_show_vip": 0,
        "honor": 99056, "fans_num": 7, "fans_rank": 0, "sprite_lev": 139,
        "is_friend": 0, "is_fanse": 0, "is_be_fanse": 0,
        "partner_list": [
            {"id": 9663, "bid": 50404, "lev": 100, "star": 5,
             "awaken_lev": 0, "resonate_lev": 1},
            {"id": 4587, "bid": 10505, "lev": 310, "star": 12,
             "awaken_lev": 0, "resonate_lev": 0},
        ],
        "room_partner_list": [
            {"id": 11443, "bid": 50506, "lev": 1, "star": 5, "pos": 1,
             "awaken_lev": 0, "resonate_lev": 0},
        ],
        "honor_list": [{"type": 5, "val": 822, "rank": 42}],
    }


def main(argv=None):
    """独立运行入口：解析参数 → （可选）登录 → 开面板 / 打印数据。"""
    import argparse
    ap = argparse.ArgumentParser(
        description="排行榜查询面板（跨服天梯 / 跨服竞技对手，只读）")
    ap.add_argument("--acc", help="账号（默认从 all_roles.json 挑等级最高的）")
    ap.add_argument("--pwd", help="密码")
    ap.add_argument("--srv", help="区服，如 ns_472")
    ap.add_argument("--channel", default=None, help="渠道 gjx / h365 / plus18")
    ap.add_argument("--selftest", action="store_true",
                    help="不联网，填假数据看界面")
    ap.add_argument("--once", action="store_true",
                    help="不弹窗：只打印三个协议函数的返回（自检）")
    ap.add_argument("--no-login", action="store_true",
                    help="不登录，只开空面板（验证 UI 用）")
    a = ap.parse_args(argv)

    def log(s):
        """独立运行的日志出口（直接刷到 stdout，管道里也能实时看到）。"""
        print(str(s), flush=True)

    bot = None
    if not (a.selftest or a.no_login):
        acc, pwd, srv, ch = a.acc, a.pwd, a.srv, a.channel
        if not acc:
            pick = _pick_account()
            if pick:
                acc, pwd, srv0, ch0 = pick
                pwd = pwd or a.pwd
                srv = srv or srv0
                ch = ch or ch0
                log(f"[登录] 自动选号 {acc} @{srv}（{ch}）")
        if not acc or not pwd:
            log("[登录] 缺账号密码（用 --acc/--pwd，或先准备好 "
                "account_list.json + all_roles.json）⇒ 只开空面板")
        else:
            bot = _login(acc, pwd, srv, ch or "gjx", log)

    # ---------------- --once：不开窗口，直接打三份数据 ----------------
    if a.once:
        if bot is None:
            log("[once] 没有 bot，退出")
            return 1
        import task_feature as TF
        r = TF.make_r(bot, log)
        print("=" * 68)
        print("① 24309 跨服天梯榜")
        d = fetch_ladder_rank(r)
        print(f"   我的名次={d['rank']} 最好={d['best_rank']} "
              f"可打={d['can_combat_num']} 榜单={len(d['list'])} 条")
        for x in d["list"][:10]:
            print(f"   {x['rank']:>4} {x['name'][:12]:<14} "
                  f"Lv.{x['lev']:<4} 战力 {x['power']:>10,} "
                  f"{x['gname'][:8]:<10} {x['srv_id']:<8} rid={x['rid']}")
        print("=" * 68)
        print("② 25601 跨服竞技对手")
        arena = fetch_cross_arena(r)
        print(f"   排名={arena['rank']} 最高={arena['best_rank']} "
              f"积分={arena['score']} 对手={len(arena['list'])} 个")
        for x in arena["list"][:10]:
            print(f"   idx{x['rank']:>3} {x['name'][:12]:<14} "
                  f"Lv.{x['lev']:<4} 战力 {x['power']:>10,} "
                  f"{x['srv_id'] or '—':<8} rid={x['rid'] or '—'}")
        print("=" * 68)
        print("③ 10315 玩家详情")
        # ★ 实测：25601 的 f_list 是**机器人**（rid=0 / srv_id=""）⇒ 查不了
        #   10315。所以挑目标时按「rid 有效 + srv_id 有效」过滤：
        #     天梯那 256 条全都是 robot（rid=1..256）也查不了 ⇒ 跳过
        tgt = None
        for x in (arena["list"] + d["list"]):
            if _i(x.get("rid")) and _s(x.get("srv_id")) \
                    and _s(x.get("srv_id")) != "robot":
                tgt = x
                break
        if tgt is None:
            role = getattr(bot, "role", None) or {}
            tgt = {"rid": _i(role.get("rid")),
                   "srv_id": _s(role.get("srv_id") or a.srv),
                   "name": _s(role.get("name"), "自己")}
            print("   （榜单里没有可查的真实玩家 ⇒ 改查自己）")
        info = fetch_player_info(r, tgt["rid"], tgt["srv_id"])
        print(f"   {tgt['name']}（{tgt['rid']}@{tgt['srv_id']}）"
              f"→ {len(info)} 个字段")
        for k in ("rid", "name", "gname", "lev", "power", "elite_lev",
                  "gid", "gsrv_id", "vip_lev", "partner_list",
                  "room_partner_list"):
            if k in info:
                v = info[k]
                v = f"[{len(v)} 项]" if isinstance(v, list) else v
                print(f"     {k:<20} = {v}")
        print("=" * 68)
        return 0

    # ---------------- GUI ----------------
    app = QtWidgets.QApplication.instance() or QtWidgets.QApplication(argv or [])
    try:
        import theme as TH
        TH.apply(app)
    except Exception:                           # noqa: BLE001
        pass
    win = QtWidgets.QMainWindow()
    win.setWindowTitle("排行榜查询面板（只读）")
    win.resize(1000, 660)
    panel = RankPanel(win, log=log)
    win.setCentralWidget(panel)
    win.show()
    QtWidgets.QApplication.processEvents()

    if a.selftest:
        panel.ladder = {"rank": 42, "best_rank": 17, "can_combat_num": 10,
                        "list": _selftest_rows(20)}
        panel.arena = {"rank": 88, "best_rank": 66, "score": 1234,
                       "can_combat_num": 5,
                       "list": _selftest_rows(8)}
        panel._fill(panel.tb_ladder, panel.ladder["list"])
        panel._fill(panel.tb_arena, panel.arena["list"])
        panel._refresh_me()
        panel._set_status("✅ 自检模式（假数据，不联网）——双击行看 10315 弹窗")
        panel._log = lambda s: print(s, flush=True)
    elif bot is not None:
        panel.set_bot(bot)
        panel.refresh_all()
    else:
        panel._set_status("⚠️ 未进服（登录失败 / 没账号）——"
                          "面板照样能看，进服后再刷新")

    if os.environ.get("PANEL_RANK_SELFTEST_CLOSE"):
        # 无人值守自检：起个定时器自动关（截图用）
        QtCore.QTimer.singleShot(int(os.environ["PANEL_RANK_SELFTEST_CLOSE"]),
                                 app.quit)
        if os.environ.get("PANEL_RANK_SELFTEST_DIALOG"):
            dlg = PlayerDetailDialog(_selftest_info(), panel)
            dlg.show()
            win.resize(1060, 720)
    return app.exec_()


if __name__ == "__main__":
    sys.exit(main())
