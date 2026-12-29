#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""panel_bag"""
import os
import re
import sys

# ★ 与仓内其它模块一致的路径处理（EXE 冻结环境也能用）
try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
_SRC_DIR = os.path.dirname(os.path.abspath(__file__))
for _p in (HERE, _SRC_DIR):
    if _p and _p not in sys.path:
        if not getattr(sys, "frozen", False):
            sys.path.insert(0, _p)

try:
    sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE windowed 下 stdout 可能是 None
except Exception:
    pass

from PyQt5 import QtCore, QtGui, QtWidgets  # noqa: E402

try:                                     # 主题（有就用，没有也能跑）
    import theme as TH
except Exception:
    TH = None


def _c(key, default):
    """取主题色，取不到就用默认色。"""
    try:
        return TH.C.get(key, default) if TH else default
    except Exception:
        return default


# ======================================================================
# ① 道具名表
# ======================================================================
# 兜底表：万一 config 目录缺失 / 解析失败，至少这些常用 ID 有中文名。
# 名一律用**客户端 item_data 里的真名**（已逐个核对）。
ITEM_NAME_FALLBACK = {
    1: "金幣",              # 货币：金币（对应 10302.coin）
    3: "鑽石",              # 货币：钻石（对应 10302.gold）
    9: "活躍度",            # 对应 10302.activity
    14: "友情點",
    15: "藍（紅）鑽（棄用）",
    22: "夥伴經驗",         # ★ 不是金币
    30: "勇者印記",
    23: "招募積分",
    10002: "情報收集器",
    10003: "副本掃蕩券",
    10004: "快速作戰券",
    10103: "競技場入場券",
    10401: "基礎芯核",      # ★ 不是普招券
    10403: "高級芯核",      # ★ 不是高招券
    10409: "幸運冒險招募卷",
    10001: "進階石",
    10450: "芯片數據",
}

# 兼容任务书里给的字面 hash 格式（其它 config 文件确实长这样）
_RE_HASH = re.compile(r'\[(\d+)\]\s*=\s*\{bid=\d+,\s*name="([^"]+)"')
# 真实数组格式：  [113413] = [[{113413, "緋櫻S型", …}]],
_RE_ARR = re.compile(r'^\s*\[(\d+)\]\s*=\s*\[\[\{(\d+),\s*"([^"]*)"',
                     re.MULTILINE)

# 解析缓存：{目录绝对路径: {bid: name}}
_NAME_CACHE = {}
# 上次解析的统计（供报表 / 状态栏显示）
_NAME_STAT = {"dir": "", "files": 0, "count": 0, "error": ""}


def item_config_dir():
    """返回道具配置目录（`src_lua/config`）。

    优先级：环境变量 `NVSEN_CONFIG_DIR` > 本模块目录的 `../src_lua/config`
    > 本模块目录的 `src_lua/config`（EXE 冻结环境：`APP_DIR/src_lua/config`
    或 `RES_DIR/src_lua/config`）。都不存在时返回第一候选（调用方可判空）。
    """
    env = os.environ.get("NVSEN_CONFIG_DIR", "").strip()
    cands = []
    if env:
        cands.append(env)
    for root in (HERE, _SRC_DIR):
        cands.append(os.path.normpath(os.path.join(root, "..", "src_lua",
                                                   "config")))
        cands.append(os.path.normpath(os.path.join(root, "src_lua",
                                                   "config")))
    cands.append(os.path.normpath(os.path.join(_SRC_DIR, "..", "src_lua",
                                               "config")))
    for p in cands:
        if os.path.isdir(p):
            return p
    return cands[0]


def load_item_names(path=None):
    """扫描 `item_data*.lua`，合并成 `{bid: 名称}`。

    Args:
        path: 配置目录；None = 自动探测（见 `item_config_dir()`）。

    Returns:
        dict[int, str]。目录不存在时返回**兜底表副本**（不会是空 dict），
        保证面板永远能显示名字。结果按目录缓存，重复调用不重扫。
    """
    d = os.path.abspath(path or item_config_dir())
    if d in _NAME_CACHE:
        return dict(_NAME_CACHE[d])

    names = dict(ITEM_NAME_FALLBACK)
    _NAME_STAT.update({"dir": d, "files": 0, "count": 0, "error": ""})
    if not os.path.isdir(d):
        _NAME_STAT["error"] = "配置目录不存在：%s" % d
        _NAME_CACHE[d] = names
        return dict(names)

    n_file = 0
    parsed = {}
    try:
        files = sorted(f for f in os.listdir(d)
                       if f.startswith("item_data") and f.endswith(".lua"))
    except OSError as e:
        _NAME_STAT["error"] = "列目录失败：%s" % e
        _NAME_CACHE[d] = names
        return dict(names)

    for fn in files:
        try:
            with open(os.path.join(d, fn), encoding="utf-8",
                      errors="replace") as fp:
                text = fp.read()
        except OSError:
            continue
        n_file += 1
        # 数组式（本项目真实格式）
        for key, _bid, nm in _RE_ARR.findall(text):
            if nm:
                parsed.setdefault(int(key), nm)
        # hash 式（兼容，命中就补漏）
        for key, nm in _RE_HASH.findall(text):
            if nm:
                parsed.setdefault(int(key), nm)

    names.update(parsed)
    _NAME_STAT.update({"files": n_file, "count": len(parsed)})
    _NAME_CACHE[d] = names
    return dict(names)


def item_name(bid, names=None):
    """按 `bid` 取道具中文名，取不到返回空串。"""
    try:
        b = int(bid)
    except (TypeError, ValueError):
        return ""
    tb = names if names is not None else load_item_names()
    return tb.get(b, "") or ITEM_NAME_FALLBACK.get(b, "")


def item_name_stat():
    """返回上次名表解析的统计（目录 / 文件数 / 条数 / 错误），只读副本。"""
    return dict(_NAME_STAT)


# ======================================================================
# ② 协议层：资产 / 背包
# ======================================================================
CMD_ASSETS = 10302
CMD_BAG = {"bag": 10500, "store1": 10501, "store2": 10502, "pet": 10503}
BAG_ORDER = ("bag", "store1", "store2", "pet")
BAG_TITLES = {"bag": "背包", "store1": "裝備", "store2": "家園", "pet": "寵物道具背包"}

# 在跑的拉取线程（模块级保活，防止 QThread 被 GC 后 abort）
_LIVE_WORKERS = set()


def wait_workers(msec=3000):
    """等所有在跑的拉取线程结束（宿主窗口退出前调用一次即可）。

    ★ 为什么必须有：`closeEvent` 只对顶层窗口触发，面板作为**子控件**
      被连带销毁时收不到，线程还活着 → 解释器退出时
      `QThread: Destroyed while thread is still running` → 进程
      abort（Windows 上是 0xC0000409）。所以把「保活 + 收尾」放在模块级，
      宿主调一次 `panel_bag.wait_workers()` 就够。

    Args:
        msec: 每个线程最长等待毫秒数。

    Returns:
        int：仍在跑的线程数（0 = 全干净）。
    """
    for w in list(_LIVE_WORKERS):
        try:
            if w.isRunning():
                w.wait(int(msec))
        except Exception:
            pass
        if not w.isRunning():
            _LIVE_WORKERS.discard(w)
    try:
        app = QtWidgets.QApplication.instance()
        if app is not None:
            app.processEvents()      # 把排队的结果信号放出来
    except Exception:
        pass
    return len(_LIVE_WORKERS)


_QUIT_HOOKED = [False]


def _hook_quit():
    """挂退出钩子，保证后台线程在进程退出前收干净。

    挂两条：
      ① `QApplication.aboutToQuit` —— 正常走事件循环退出时触发；
      ② `atexit` —— 没进事件循环就直接结束（脚本 / 异常退出）时兜底。

    ★ 宿主（panel_window.py / 别的 GUI）不一定会记得调 `wait_workers()`，
      这里挂了钩子就够。
    """
    if _QUIT_HOOKED[0]:
        return
    try:
        import atexit
        atexit.register(lambda: wait_workers(3000))
        _QUIT_HOOKED[0] = True
    except Exception:
        return
    try:
        app = QtWidgets.QApplication.instance()
        if app is not None:
            app.aboutToQuit.connect(lambda: wait_workers(3000))
    except Exception:
        pass


def _as_dict(x):
    """把回包强制成 dict（None / 非 dict 一律给空 dict）。"""
    return x if isinstance(x, dict) else {}


def _scan_frames(r):
    """从连接缓冲里捞最近一条 10302 帧（10302 常是服务端主动推送）。

    Args:
        r: `task_feature.make_r()` 造的 R 对象。

    Returns:
        dict：解出来的资产包；捞不到返回空 dict。
    """
    bot = getattr(r, "bot", None)
    cli = getattr(bot, "cli", None) or getattr(r, "cli", None)
    frames = getattr(cli, "frames", None)
    if not frames:
        return {}
    codec = (getattr(cli, "codec", None) or getattr(bot, "codec", None)
             or getattr(r, "codec", None))
    for cmd, body in reversed(list(frames)):
        if cmd != CMD_ASSETS:
            continue
        if isinstance(body, dict):
            return body
        if codec is None:
            continue
        try:
            d = codec.decode(CMD_ASSETS, body)
        except Exception:
            continue
        if isinstance(d, dict) and d:
            return d
    return {}


def fetch_assets(r, secs=10):
    """拉资产 / 资源面板（10302）。

    Args:
        r: `task_feature.make_r(bot, log)` 造的 R 对象（有 `.send(cmd, body, secs)`）。
        secs: 等回包秒数。

    Returns:
        dict：`{lev, exp, gold, coin, red_gold, energy, energy_max,
        activity, arena_cent, guild, hero_soul, …}`（现有协议44字段）。
        读取当前连接最新有效推送，缺失时复用R.assets；不发送推送型命令，
        最新坏包不回退旧余额。全失败返回空 dict（不抛）。
    """
    from panel_role import fetch_assets as role_assets
    try:
        return role_assets(r, secs=min(2.5, secs))
    except Exception:
        return {}


def fetch_bag(r, which="bag", secs=10, names=None, stop=None):
    """拉一个背包页的道具列表（10500 / 10501 / 10502）。

    Args:
        r: `task_feature.make_r(bot, log)` 造的 R 对象。
        which: `"bag"`（10500 背包）/ `"store1"`（10501 倉庫1）
            / `"store2"`（10502 倉庫2）。
        secs: 等回包秒数。
        names: 现成的名表；None = 自动 `load_item_names()`。

    Returns:
        list[dict]：`[{"base_id": int, "name": str, "quantity": int,
        "raw": 原始条目}, …]`，数量降序。无回包 / 参数错返回 `[]`（不抛）。

    Raises:
        ValueError: `which` 不在 `bag/store1/store2` 里。
    """
    if which not in CMD_BAG:
        raise ValueError("which 只能是 %s，收到 %r"
                         % ("/".join(BAG_ORDER), which))
    from query_runtime import QueryReader, bag_snapshot_rows
    r = r if isinstance(r, QueryReader) else QueryReader(r, stop)
    tb = names if names is not None else load_item_names()
    items = bag_snapshot_rows(r.send(CMD_BAG[which], {}, secs=secs))
    out = []
    for it in items:
        bid, qty = it["base_id"], it["quantity"]
        out.append({"base_id": bid,
                    "name": item_name(bid, tb),
                    "quantity": qty,
                    "raw": it})
    out.sort(key=lambda x: (-x["quantity"], x["base_id"]))
    return out


def fetch_all_bags(r, secs=10, names=None, stop=None):
    """一次拉三页背包（背包 / 倉庫1 / 倉庫2）。

    Returns:
        dict：`{"bag": [...], "store1": [...], "store2": [...]}`。
    """
    from query_runtime import QueryReader
    r = r if isinstance(r, QueryReader) else QueryReader(r, stop)
    r.check()
    tb = names if names is not None else load_item_names()
    out = {}
    for w in BAG_ORDER:
        out[w] = fetch_bag(r, w, secs=secs, names=tb)
    return out


# ======================================================================
# ③ 格式化
# ======================================================================
def fmt_num(v):
    """数字友好化：≥1亿 用「x.xx億」，否则千分位；非数字原样返回。"""
    try:
        n = int(v)
    except (TypeError, ValueError):
        return "—" if v in (None, "") else str(v)
    if abs(n) >= 100000000:
        return "%.2f億" % (n / 100000000.0)
    return "{:,}".format(n)


def fmt_energy(cur, mx):
    """体力显示：`120/120`（缺一项就只显示有的）。"""
    try:
        a = int(cur)
    except (TypeError, ValueError):
        a = None
    try:
        b = int(mx)
    except (TypeError, ValueError):
        b = None
    if a is None and b is None:
        return "—"
    if b is None:
        return "{:,}".format(a)
    if a is None:
        return "—/%s" % b
    return "%d/%d" % (a, b)


# ======================================================================
# ④ Qt 组件
# ======================================================================
class _NumItem(QtWidgets.QTableWidgetItem):
    """表格单元：显示文本 + 真数值，排序按数值不按字符串。"""

    def __init__(self, text, number):
        """建一个右对齐、带数值的只读单元。"""
        super(_NumItem, self).__init__(text)
        self._num = number
        self.setData(QtCore.Qt.UserRole, number)
        self.setTextAlignment(QtCore.Qt.AlignRight | QtCore.Qt.AlignVCenter)
        self.setFlags(QtCore.Qt.ItemIsEnabled | QtCore.Qt.ItemIsSelectable)

    def __lt__(self, other):
        """排序比较：优先用 UserRole 里的数值比，取不到再退回字符串比。"""
        a = self.data(QtCore.Qt.UserRole)
        b = other.data(QtCore.Qt.UserRole)
        try:
            return float(a) < float(b)
        except (TypeError, ValueError):
            return super(_NumItem, self).__lt__(other)


class _NumTab(QtWidgets.QTableWidget):
    """背包表格：三列（道具ID / 名称 / 数量）+ 数值排序 + 关键词过滤。"""

    COLS = ("道具ID", "名称", "数量")

    def __init__(self, parent=None):
        """建表、设列头、开排序与只读。"""
        super(_NumTab, self).__init__(0, len(self.COLS), parent)
        self.setHorizontalHeaderLabels(list(self.COLS))
        self.hideColumn(0)
        self.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        self.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        self.setSelectionMode(QtWidgets.QAbstractItemView.ExtendedSelection)
        self.setAlternatingRowColors(True)
        self.setSortingEnabled(True)
        self.verticalHeader().setVisible(False)
        self.setWordWrap(False)
        hh = self.horizontalHeader()
        hh.setSectionResizeMode(0, QtWidgets.QHeaderView.ResizeToContents)
        hh.setSectionResizeMode(1, QtWidgets.QHeaderView.Stretch)
        hh.setSectionResizeMode(2, QtWidgets.QHeaderView.ResizeToContents)
        hh.setStretchLastSection(False)
        self._rows = []          # [(bid, name, qty)] 原始数据（过滤用）

    def fill(self, items):
        """把 `fetch_bag()` 的结果灌进表（会先清空）。

        Args:
            items: `[{"base_id","name","quantity","raw"}, …]`。
        """
        self._rows = []
        for it in (items or []):
            if not isinstance(it, dict):
                continue
            bid = int(it.get("base_id") or 0)
            nm = it.get("name") or (ITEM_NAME_FALLBACK.get(bid)
                                    or "未知道具")
            qty = int(it.get("quantity") or 0)
            self._rows.append((bid, nm, qty))
        self.rebuild()

    def rebuild(self, keyword=""):
        """按关键词重建行（hideRow 会让排序错位，所以整表重填）。

        Args:
            keyword: 过滤词；空 = 全部显示。匹配名称或 ID（含 `#` 前缀写法）。
        """
        kw = (keyword or "").strip().lower()
        rows = self._rows
        if kw:
            rows = [r for r in rows
                    if kw in r[1].lower() or kw in str(r[0])
                    or kw.lstrip("#") in str(r[0])]

        self.setSortingEnabled(False)
        self.setRowCount(0)
        self.setRowCount(len(rows))
        for i, (bid, nm, qty) in enumerate(rows):
            it0 = _NumItem(str(bid), bid)
            it1 = QtWidgets.QTableWidgetItem(nm)
            it1.setFlags(QtCore.Qt.ItemIsEnabled
                         | QtCore.Qt.ItemIsSelectable)
            it2 = _NumItem("{:,}".format(qty), qty)
            self.setItem(i, 0, it0)
            self.setItem(i, 1, it1)
            self.setItem(i, 2, it2)
        self.setSortingEnabled(True)
        # 默认按数量降序（大额在前），用户点表头可改
        if rows:
            self.sortItems(2, QtCore.Qt.DescendingOrder)
        self.visible_rows = len(rows)
        self.total_rows = len(self._rows)

    def total_qty(self):
        """当前表里所有道具的数量总和。"""
        return sum(r[2] for r in self._rows)


class _FetchWorker(QtCore.QThread):
    """后台拉数据线程（避免 10500/1/2/10302 的 RTT 卡住 UI）。"""

    fetched = QtCore.pyqtSignal(object, object)   # (assets, bags)
    failed = QtCore.pyqtSignal(str)
    logged = QtCore.pyqtSignal(str)

    def __init__(self, bot, log=None, parent=None):
        """Snapshot the selected bot on GUI before reserving the host."""
        super(_FetchWorker, self).__init__(parent)
        from query_runtime import QueryReader
        self.bot, self.client = bot, bot.cli
        self.socket = getattr(self.client, "sock", QueryReader.NO_SOCKET)
        self.result = None
        self.error = ""

    def _say(self, msg):
        """往面板日志/状态栏丢一行（线程安全）。"""
        self.logged.emit(str(msg))

    def run(self):
        """线程体：make_r → 10302 资产 → 三页背包 → emit 结果。"""
        from query_runtime import QueryReader
        try:
            import task_feature as TF
            from nvshen_bot import valid_asset_snapshot
            if (self.bot.cli is not self.client
                    or getattr(self.client, "sock", QueryReader.NO_SOCKET) is not self.socket):
                raise RuntimeError("背包查询连接已变化")
            r = QueryReader(TF.make_r(self.bot, self._say), self.isInterruptionRequested)
            r.check()
            names = load_item_names()
            self._say("名表 %d 条（%s）"
                      % (item_name_stat().get("count", 0),
                         os.path.basename(item_config_dir())))
            assets = fetch_assets(r)
            r.check()
            if not valid_asset_snapshot(assets):
                raise ValueError("背包资产未确认，未把旧余额当作本次结果")
            self._say("10302 资产 %d 个字段" % len(assets))
            bags = {}
            for w in BAG_ORDER:
                bags[w] = fetch_bag(r, w, names=names)
                self._say("%s(%d) %d 种 / %d 件"
                          % (BAG_TITLES[w], CMD_BAG[w], len(bags[w]),
                             sum(x["quantity"] for x in bags[w])))
            r.check()
            self.result = (assets, bags)
            self.fetched.emit(assets, bags)
        except Exception as e:
            self.error = (str(e) if isinstance(e, (RuntimeError, ValueError))
                          else type(e).__name__)
            self.failed.emit(self.error)


class _ResCard(QtWidgets.QFrame):
    """资源条里的一张小卡：上面小标题，下面大数字。"""

    def __init__(self, caption, color=None, parent=None):
        """建卡片（caption 小字 + value 大字）。"""
        super(_ResCard, self).__init__(parent)
        self.setObjectName("resCard")
        self.setStyleSheet(
            "QFrame#resCard{background:%s;border:1px solid %s;"
            "border-radius:10px;}"
            % (_c("card", "#1a2029"), _c("border", "#30363d")))
        v = QtWidgets.QVBoxLayout(self)
        v.setContentsMargins(12, 6, 12, 8)
        v.setSpacing(0)
        self.lb_cap = QtWidgets.QLabel(caption)
        self.lb_cap.setStyleSheet(
            "color:%s;background:transparent;border:none;font-size:11px;"
            % _c("text_dim", "#8b949e"))
        self.lb_val = QtWidgets.QLabel("—")
        f = self.lb_val.font()
        f.setPointSize(16)
        f.setBold(True)
        self.lb_val.setFont(f)
        self.lb_val.setStyleSheet(
            "color:%s;background:transparent;border:none;"
            % (color or _c("accent", "#58a6ff")))
        v.addWidget(self.lb_cap)
        v.addWidget(self.lb_val)

    def set_value(self, text, tip=None):
        """设置大数字文本；`tip` 会挂成鼠标悬停提示。"""
        self.lb_val.setText(str(text))
        if tip:
            self.setToolTip(str(tip))


class BagPanel(QtWidgets.QWidget):
    """背包 + 资源查询面板（只读，Tab 切换：背包 / 倉庫1 / 倉庫2）。

    用法::

        w = BagPanel(bot_getter=lambda: my_bot)   # bot_getter 返回 bot 或 None
        w.refresh()                               # 后台线程拉 10302 + 10500/1/2

    也可以完全离线用：`w.set_data(assets, {"bag": [...], ...})`。
    """

    #: 顶部主资源卡（字段名, 标题, 颜色键）
    refresh_finished = QtCore.pyqtSignal(bool)

    PRIMARY = (
        ("gold", "鑽石", "accent"),
        ("coin", "金幣", "gold"),
        ("energy", "派遣情報", "ok"),
        ("activity", "活躍度", "purple"),
    )
    #: 资源条第二行（小字补充）的字段 → 标题
    SECONDARY = (
        ("red_gold", "紅鑽"),
        ("gold_acc", "累計鑽石"),
        ("arena_cent", "競技幣"),
        ("guild", "公會貢獻"),
        ("hero_soul", "夥伴精魄"),
        ("friend_point", "友情點"),
        ("brave_symbol", "勇者徽記"),
        ("star_point", "星命點"),
        ("lev", "等級"),
        ("exp", "經驗"),
    )

    def __init__(self, bot_getter=None, parent=None, log=None):
        """搭界面；`bot_getter` 是个返回 bot（或 None）的可调用对象。

        Args:
            bot_getter: 无参函数，返回当前 bot（可能为 None）。
            parent: 父控件。
            log: 可选日志函数；拉数据的每步都会回显到状态栏。
        """
        super(BagPanel, self).__init__(parent)
        self._bot_getter = bot_getter
        self._log = log
        self._worker = None
        self._fetch_busy = False
        self._query_host = None
        self._closing = False
        self._getter_generation = 0
        self._refresh_button_enabled = True
        self._pending_result = None
        self._pending_error = ""
        self._confirmed_snapshot = False
        self._assets = {}
        self._bags = {w: [] for w in BAG_ORDER}
        self._build_ui()
        self._apply_theme()
        _hook_quit()             # 退出前自动收后台线程（兜底）

    # ---------------- 构建 ----------------
    def _build_ui(self):
        """搭顶部资源条 + 中间 TabWidget + 底部搜索/刷新。"""
        root = QtWidgets.QVBoxLayout(self)
        root.setContentsMargins(10, 10, 10, 10)
        root.setSpacing(8)

        # ---- 顶部：资源条 ----
        top = QtWidgets.QFrame()
        top.setObjectName("resBar")
        top.setStyleSheet(
            "QFrame#resBar{background:%s;border:1px solid %s;"
            "border-radius:10px;}"
            % (_c("panel", "#161b22"), _c("border", "#30363d")))
        tv = QtWidgets.QVBoxLayout(top)
        tv.setContentsMargins(10, 8, 10, 8)
        tv.setSpacing(6)

        row = QtWidgets.QHBoxLayout()
        row.setSpacing(8)
        self.cards = {}
        for key, cap, ck in self.PRIMARY:
            card = _ResCard(cap, _c(ck, "#58a6ff"))
            self.cards[key] = card
            row.addWidget(card, 1)
        row.addStretch(0)
        tv.addLayout(row)

        self.lb_more = QtWidgets.QLabel("—")
        self.lb_more.setStyleSheet(
            "color:%s;background:transparent;border:none;font-size:11px;"
            % _c("text_dim", "#8b949e"))
        self.lb_more.setWordWrap(True)
        tv.addWidget(self.lb_more)
        root.addWidget(top)

        # ---- 中间：三页表格 ----
        self.tabs = QtWidgets.QTabWidget()
        self.tables = {}
        for w in BAG_ORDER:
            tb = _NumTab()
            self.tables[w] = tb
            self.tabs.addTab(tb, BAG_TITLES[w])
        self.tabs.currentChanged.connect(self._on_tab_changed)
        root.addWidget(self.tabs, 1)

        # ---- 底部：搜索 + 刷新 + 状态 ----
        bot_row = QtWidgets.QHBoxLayout()
        bot_row.setSpacing(8)
        self.ed_search = QtWidgets.QLineEdit()
        self.ed_search.setPlaceholderText("搜索道具名称")
        self.ed_search.setClearButtonEnabled(True)
        self.ed_search.textChanged.connect(self._apply_filter)
        bot_row.addWidget(self.ed_search, 1)

        self.btn_refresh = QtWidgets.QPushButton("刷新")
        self.btn_refresh.setMinimumWidth(84)
        self.btn_refresh.clicked.connect(self.refresh)
        bot_row.addWidget(self.btn_refresh)

        self.lb_status = QtWidgets.QLabel("就绪（未拉数据）")
        self.lb_status.setWordWrap(True)
        self.lb_status.setStyleSheet(
            "color:%s;background:transparent;" % _c("text_dim", "#8b949e"))
        bot_row.addWidget(self.lb_status, 1)
        root.addLayout(bot_row)

    def _apply_theme(self):
        """有 theme 模块就套全局样式；没有就保持 Qt 默认。"""
        if TH is None:
            return
        try:
            if QtWidgets.QApplication.instance() is not None:
                TH.apply(QtWidgets.QApplication.instance())
        except Exception:
            pass

    # ---------------- 数据 ----------------
    def set_bot_getter(self, fn):
        """更换取 bot 的函数（`fn()` 返回 bot 或 None）。"""
        self._bot_getter = fn
        self._getter_generation += 1

    def set_data(self, assets=None, bags=None, verified=False):
        """直接灌数据（离线 / 回放 / 测试用），不碰网络。

        Args:
            assets: 10302 的 dict。
            bags: `{"bag": [...], "store1": [...], "store2": [...]}`。
        """
        if assets is not None:
            self._assets = _as_dict(assets)
            self.update_assets(self._assets)
        if bags:
            self._confirmed_snapshot = verified
            for w in BAG_ORDER:
                if w in bags:
                    self._bags[w] = list(bags.get(w) or [])
            self.update_bags(self._bags)

    def update_assets(self, d):
        """刷新顶部资源条（大数字 + 第二行小字）。"""
        d = _as_dict(d)
        for key, cap, _ck in self.PRIMARY:
            card = self.cards.get(key)
            if card is None:
                continue
            if key == "energy":
                card.set_value(fmt_energy(d.get("energy"),
                                          d.get("energy_max")),
                               "派遣情報 %s / 上限 %s"
                               % (d.get("energy"), d.get("energy_max")))
            else:
                v = d.get(key)
                card.set_value(fmt_num(v) if v is not None else "—",
                               "%s（%s）" % (cap, key if v is None
                                             else fmt_num(v)))
        parts = []
        for key, cap in self.SECONDARY:
            v = d.get(key)
            if v in (None, "", 0):
                continue
            parts.append("%s %s" % (cap, fmt_num(v)))
        self.lb_more.setText(" · ".join(parts) if parts
                             else "—（无次要资源字段）")
        self._status("资产 %d 个字段已更新" % len(d) if d
                     else "没拿到 10302 资产（服务端未推送？）")

    def update_bags(self, bags):
        """刷新三页表格，并更新 Tab 标题上的数量。"""
        bags = bags or {}
        for i, w in enumerate(BAG_ORDER):
            items = list(bags.get(w) or [])
            self._bags[w] = items
            self.tables[w].fill(items)
            self.tabs.setTabText(i, "%s (%d)" % (BAG_TITLES[w], len(items)))
        self._apply_filter(self.ed_search.text())

    def _refresh_status(self, kw=""):
        """状态栏文案：当前页行数 + 三页概况 + 可选筛选词。"""
        n_by = {w: len(self._bags.get(w) or []) for w in BAG_ORDER}
        if not any(n_by.values()):
            self._status("四页背包均为空（已确认）" if self._confirmed_snapshot else "尚无背包数据")
            return
        tb = self.tables[self._cur_key()]
        msg = ("当前页 %d / %d 行　·　" % (getattr(tb, "visible_rows", 0),
                                         getattr(tb, "total_rows", 0))
               + " / ".join("%s %d" % (BAG_TITLES[key], n_by[key]) for key in BAG_ORDER)
               + " 种，共 %d 件" % sum(t.total_qty() for t in self.tables.values()))
        k = (kw or "").strip()
        if k:
            msg += "　（筛选：%s）" % k
        self._status(msg)

    def refresh(self):
        """起后台线程拉 10302 + 10500/10501/10502（不卡 UI）。

        Returns:
            bool：True = 已开始拉取；False = 没有 bot 或正在拉。
        """
        if self._closing or getattr(self, "_host_closing", False) or self.has_active_work():
            return False
        host = self.window()
        serialized = (getattr(host, "_refreshing", False)
                      and getattr(host, "_refresh_panel", None) is self)
        if not self.isEnabled() and not serialized:
            return False
        getter = self._bot_getter
        if not callable(getter):
            self._status("没有 bot_getter，无法拉取（可用 set_data 灌数据）")
            return False
        try:
            bot = getter()
            if bot is None or getattr(bot, "cli", None) is None:
                raise RuntimeError("未连接")
        except Exception:
            self._status("未连接，先登录再刷新")
            return False
        acquire = getattr(host, "acquire_panel_operation", None)
        if callable(acquire) and not serialized:
            if not acquire(self):
                return False
            self._query_host = host
        self._refresh_button_enabled = self.btn_refresh.isEnabledTo(self)
        self.btn_refresh.setEnabled(False)
        self._fetch_busy = True
        self._pending_result = None
        self._pending_error = ""
        self._status("拉取中…")
        try:
            w = _FetchWorker(bot, parent=self)
            self._worker = w
            w.generation = self._getter_generation
            _LIVE_WORKERS.add(w)
            w.logged.connect(self._on_worker_line)
            w.fetched.connect(self._on_fetched)
            w.failed.connect(self._on_failed)
            w.finished.connect(self._on_worker_done)
            self._worker = w
            w.start()
        except Exception as error:
            self._on_worker_done("背包查询启动失败：" + type(error).__name__)
            return False
        return True

    # ---------------- 内部 ----------------
    def _on_fetched(self, assets, bags):
        """Publish only; controls and displayed data wait for actual finish."""
        self._pending_result = (assets, bags)

    def _on_failed(self, msg):
        self._pending_error = str(msg)

    @QtCore.pyqtSlot(str)
    def _on_worker_line(self, msg):
        self._status(msg)
        if callable(self._log):
            try:
                self._log(msg)
            except Exception:
                pass

    def _show_failed(self, msg):
        self.lb_status.setStyleSheet(
            "color:%s;background:transparent;" % _c("err", "#f85149"))
        self.lb_status.setText("刷新未确认：%s" % msg)

    def _on_worker_done(self, error=None):
        """Apply validated results and release the host only after true finish."""
        from query_runtime import QueryReader
        worker = self._worker
        ok = False
        try:
            host = self.window()
            current = (getattr(host, "_bot", None) if hasattr(host, "acquire_panel_operation")
                       else self._bot_getter() if callable(self._bot_getter) else None)
            changed = worker is not None and (
                current is not worker.bot or worker.bot.cli is not worker.client
                or getattr(worker.client, "sock", QueryReader.NO_SOCKET) is not worker.socket
                or worker.generation != self._getter_generation)
            if (self._closing or getattr(self, "_host_closing", False)
                    or (worker is not None and worker.isInterruptionRequested())):
                self._status("已停止背包查询；保留上次数据")
            elif changed:
                self._status("连接已变化；未应用查询结果")
            elif error or self._pending_error or (worker is not None and worker.error):
                self._show_failed(error or self._pending_error or worker.error)
            elif worker is not None and worker.result is not None:
                self.set_data(*worker.result, verified=True)
                ok = True
            else:
                self._show_failed("背包查询未返回完整结果")
        except Exception as failure:
            self._show_failed("背包结果未应用：" + type(failure).__name__)
        finally:
            self._worker = None
            self._fetch_busy = False
            self.btn_refresh.setEnabled(self._refresh_button_enabled)
            if self._query_host is not None:
                self._query_host.release_panel_operation(self)
                self._query_host = None
            if worker is not None:
                _LIVE_WORKERS.discard(worker)
                worker.deleteLater()
        self.refresh_finished.emit(ok)
        if self._closing:
            QtCore.QTimer.singleShot(0, self.close)

    def has_active_work(self):
        return self._fetch_busy or (self._worker is not None and self._worker.isRunning())

    def stop(self, msec=3000):
        """Cooperatively stop this query; never block GUI or wait for other panels."""
        if self._worker is not None:
            self._worker.requestInterruption()
        return not self.has_active_work()

    def closeEvent(self, ev):
        """关窗时先把拉取线程收掉，再走正常的关闭流程。"""
        self._closing = True
        self.stop()
        if self.has_active_work():
            ev.ignore()
        else:
            super(BagPanel, self).closeEvent(ev)

    def _apply_filter(self, text=None):
        """把搜索词应用到三页表格（一次过滤全部 Tab）。"""
        kw = self.ed_search.text() if text is None else text
        for w in BAG_ORDER:
            self.tables[w].rebuild(kw)
        self._refresh_status(kw)

    def _cur_key(self):
        """当前选中 Tab 对应的 which 键。"""
        i = self.tabs.currentIndex()
        return BAG_ORDER[i] if 0 <= i < len(BAG_ORDER) else "bag"

    def _on_tab_changed(self, _idx):
        """切 Tab 时刷新状态栏的计数（保持筛选词不变）。"""
        self._refresh_status(self.ed_search.text())

    def _status(self, msg):
        """写状态栏一行（灰字）。"""
        self.lb_status.setStyleSheet(
            "color:%s;background:transparent;" % _c("text_dim", "#8b949e"))
        self.lb_status.setText(str(msg))


# ======================================================================
# ⑤ 独立运行
# ======================================================================
def _demo_data(n=40):
    """造一份演示数据（不联网），让 `python panel_bag.py` 直接能看到界面。

    Args:
        n: 大约造多少种道具（不足时按名表长度截断）。

    Returns:
        `(assets, bags)`：10302 资产 dict + `{"bag"/"store1"/"store2": [...]}`。
    """
    import random
    rnd = random.Random(20261012)
    names = load_item_names()
    pool = []
    for bid in sorted(ITEM_NAME_FALLBACK):
        pool.append(bid)
    for bid in sorted(names):
        if len(pool) >= max(n, len(ITEM_NAME_FALLBACK)):
            break
        if bid not in ITEM_NAME_FALLBACK and bid > 1000:
            pool.append(bid)

    items, seen = [], set()
    for bid in pool:
        if bid in seen:
            continue
        seen.add(bid)
        items.append({"base_id": bid,
                      "name": names.get(bid) or "未知道具",
                      "quantity": rnd.choice([1, 3, 12, 47, 120, 9999,
                                              91473]),
                      "raw": {}})
    items.sort(key=lambda x: (-x["quantity"], x["base_id"]))
    bags = {"bag": items,
            "store1": items[:max(1, len(items) // 3)],
            "store2": items[:max(1, len(items) // 5)]}
    assets = {"gold": 44341, "coin": 190000000, "red_gold": 0,
              "gold_acc": 128400, "energy": 120, "energy_max": 120,
              "activity": 100, "arena_cent": 1280, "guild": 3400,
              "hero_soul": 26, "friend_point": 480, "brave_symbol": 12,
              "star_point": 7, "lev": 103, "exp": 88420}
    return assets, bags


def _selftest():
    """自检：只跑名表解析，不开 GUI。返回退出码。"""
    d = item_config_dir()
    names = load_item_names()
    st = item_name_stat()
    print("[selftest] 配置目录：%s" % d)
    print("[selftest] 扫描文件：%d 个" % st.get("files", 0))
    print("[selftest] 解析出名表：%d 条（另有兜底 %d 条）"
          % (st.get("count", 0), len(ITEM_NAME_FALLBACK)))
    if st.get("error"):
        print("[selftest] 错误：%s" % st["error"])
    miss = [k for k in ITEM_NAME_FALLBACK if k not in names]
    print("[selftest] 兜底表缺失：%s" % (miss or "无"))
    for k in (1, 3, 9, 22, 10401, 10403, 10450):
        print("    %-6s %s" % (k, item_name(k, names)))
    print("[selftest] 表格列名：%s" % " | ".join(_NumTab.COLS))
    return 0 if st.get("count", 0) > 0 else 2


def _login(account, password, srv, channel, log=print):
    """真实登录并返回 bot（失败返回 None）。"""
    try:
        from offline_login3 import OfflineLogin
    except Exception as e:
        log("导入 offline_login3 失败：%s" % e)
        return None
    ol = OfflineLogin(account, password, log=log, channel=channel)
    roles = ol.fetch_roles(srv)
    if not roles:
        log("没拿到角色：%s" % (ol.last_error or "未知"))
        return None
    log("角色 %d 个，用第一个：%s"
        % (len(roles), roles[0].get("name") or roles[0].get("rid")))
    bot = ol.connect(roles[0])
    if bot is None:
        log("进服失败")
    return bot


def main(argv=None):
    """命令行入口：演示 / 自检 / 真实登录三种模式。返回退出码。"""
    import argparse
    ap = argparse.ArgumentParser(description="背包 + 资源查询面板")
    ap.add_argument("--selftest", action="store_true", help="只跑名表自检")
    ap.add_argument("-a", "--account", default="", help="账号")
    ap.add_argument("-p", "--password", default="", help="密码")
    ap.add_argument("--srv", default="ns_471", help="区服 id（默认 ns_471）")
    ap.add_argument("--channel", default=None, help="渠道（gjx / h365 / …）")
    ap.add_argument("--item-dir", default="", help="item_data*.lua 所在目录")
    args = ap.parse_args(argv)

    if args.item_dir:
        os.environ["NVSEN_CONFIG_DIR"] = args.item_dir
    if args.selftest:
        return _selftest()

    app = QtWidgets.QApplication.instance() or QtWidgets.QApplication(sys.argv)
    if TH is not None:
        try:
            TH.apply(app)
        except Exception:
            pass

    bot_box = {"bot": None}
    if args.account and args.password:
        print("[login] %s @ %s …" % (args.account, args.srv))
        bot_box["bot"] = _login(args.account, args.password, args.srv,
                               args.channel)
    win = QtWidgets.QWidget()
    win.setWindowTitle("背包 + 資源查詢面板%s"
                       % ("" if bot_box["bot"] else "（演示數據）"))
    win.resize(920, 660)
    lay = QtWidgets.QVBoxLayout(win)
    lay.setContentsMargins(0, 0, 0, 0)
    panel = BagPanel(bot_getter=lambda: bot_box["bot"], parent=win)
    lay.addWidget(panel)

    if bot_box["bot"] is not None:
        panel.refresh()
    else:
        assets, bags = _demo_data()
        panel.set_data(assets, bags)
        if not (args.account and args.password):
            panel._status("演示數據（不登錄）；要拉真數據用 -a 賬號 -p 密碼")

    win.show()
    code = app.exec_()
    try:                       # 退出前收掉后台线程，避免 QThread 析构 abort
        panel.stop()
    except Exception:
        pass
    return code


if __name__ == "__main__":
    sys.exit(main())
