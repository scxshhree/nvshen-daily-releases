#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""活动总览面板 —— 只读拉 `16601` 活动清单 + `16602` 任务概览。

## 协议（`protos.json` 权威表 + 实测）

```text
16601 {}   -> recv {holiday_list:[{camp_id, bid, title, title2, remain_sec,
                                   panel_type, sort_val, cli_type, ...}]}
              ★ 实测：`title` 常常是空串/None（服务端不下发）⇒ 名字要另外查表
16602 {}   -> recv {holiday_list:[{bid, can_get_num}]}      ★ 只给「可领数」，没有任务
16603 {bid}-> recv {bid, cli_type, remain_sec, finish,
                     aim_list:[{aim, aim_str, status, item_list, aim_args}]}
              ★ status: 0=未达成 / 1=可领 / 2=已领
16604 {bid, aim, arg} -> 领取                    ★ 本面板**不调用**
```

★★ **关键修正（`protos.json` 对比 `16603`）** ★★
    任务列表**不是** `16602` 回的，而是 `16603 {bid}` 回的（`aim_list`）。
    `16602` 的 recv 表里只有 `{bid, can_get_num}` 两个字段，
    编解码器按字段表顺序解析 ⇒ 拿它当任务表会解出垃圾（或直接解崩）。
    ⇒ `fetch_holiday_tasks()` 走 `16603`（**只读查询**，不发 `16604` 领奖）。

## 活动名从哪来（4 路合并，先到先得）

```text
① action_constants.lua  ActionRankCommonType / ActionChangeCommonType
     `epoint_gold = 97001, --點金`            ← 权威，覆盖最广
② holiday_client_data.lua
     `[8003] = {bid=8003, ..., title="簽到"}` ← 面板类活动标题
③ function_data.lua
     `ids={993105}, name="盛典祈願"`          ← 新版功能入口表
④ holiday_composite_theme_data.lua
     `holiday_id=993066, partner_name="暴風浪花"` ← 英雄主题卡池
```

查不到名字时回退 `活动{bid}`（`name_of()`），**绝不抛异常**。

## 面板

```text
表格：活动ID | 活动名 | 剩余时间 | 任务数 | 可领数
双击某行 -> 异步拉 16603，在下方展开该活动的任务明细
```

★ 只读：全程只发 `16601` / `16603`，**不发** `16604`（领奖），
  也不发 `24812`。

## 用法

```python
import panel_activity

panel_activity.load_holiday_names()          # {bid: 活动名}
panel_activity.fmt_remain(1032750)           # '11天22小时'

# 有 bot 时
w = panel_activity.ActivityPanel(bot_getter=lambda: my_bot)
w.refresh()

# 独立跑（演示数据 / 真实登录）
python panel_activity.py                      # 演示数据窗口
python panel_activity.py -a 账号 -p 密码 --srv ns_471
python panel_activity.py --selftest           # 只验名表解析，不开窗口
```
"""
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
sys.stdout.reconfigure(encoding="utf-8")

from PyQt5 import QtCore, QtGui, QtWidgets  # noqa: E402

# ---------------- 协议号 ----------------
CMD_LIST = 16601        # 活动清单
CMD_CLAIMABLE = 16602   # 每活动「可领数」概览
CMD_TASKS = 16603       # 单活动任务列表（只读查询；领取是 16604，本面板不发）
CMD_CLAIM = 16604       # ★ 领奖（仅用于文档标注，本面板**不调用**）

# ---------------- 配置目录 ----------------
CFG_CANDS = [
    os.path.join(HERE, "src_lua", "config"),
    os.path.join(os.path.dirname(HERE), "src_lua", "config"),
    os.path.join(os.path.dirname(os.path.dirname(HERE)), "src_lua", "config"),
    r"..\src_lua\config",
]

# 活动名来源文件（按优先级）
F_CONST = "action_constants.lua"
F_CLIENT = "holiday_client_data.lua"
F_FUNC = "function_data.lua"
F_THEME = "holiday_composite_theme_data.lua"

# 任务状态 -> 文案（`ActionStatus`，见 action_constants.lua）
STATUS_CN = {0: "未达成", 1: "可领", 2: "已领"}


# ======================================================================
# 配置目录 / 读文件
# ======================================================================
# ★ 判定「这是个能用的活动配置目录」的最小证据文件集合
CFG_MARKERS = (F_CONST, F_CLIENT, F_FUNC, F_THEME)


def _has_markers(p):
    """该目录里是否真有活动配置文件（避免选中空壳目录）。"""
    try:
        return any(os.path.isfile(os.path.join(p, fn)) for fn in CFG_MARKERS)
    except Exception:
        return False


def cfg_dir():
    """返回活动配置所在目录（找不到返回空串）。

    顺序：`NVSEN_CONFIG_DIR` 环境变量 > 本目录 `src_lua/config` >
    上级 `src_lua/config` > 已知绝对路径。

    ★★ 必须验「目录里有活动配置文件」再采用 ★★
        `bot/src_lua/config` 这个壳目录**存在但没有 holiday 系列文件**
        （只有 16 个 `item_data*.lua`），纯按 `isdir()` 选会把
        所有活动名都解析成 0 条。
        真配置在 `_lab_nvshen/src_lua/config`（上一级）。
        注意 `dec/config` 里的同名文件是**加密的**，不能用于解析。
    """
    env = os.environ.get("NVSEN_CONFIG_DIR", "").strip()
    cands = [env] + CFG_CANDS if env else list(CFG_CANDS)
    for p in cands:
        if p and os.path.isdir(p) and _has_markers(p):
            return p
    # ★ 退路：报一个存在的目录（供日志显示），解析结果会是空
    for p in cands:
        if p and os.path.isdir(p):
            return p
    return ""


def _read(path):
    """容错读一个 Lua 文本文件（读不到返回空串，不抛）。"""
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            return f.read()
    except Exception:
        return ""


# ======================================================================
# 活动名表
# ======================================================================
def _add(out, bid, name):
    """往名表里塞一条（先到先得；bid/name 非法则忽略）。"""
    try:
        b = int(bid)
    except (TypeError, ValueError):
        return
    nm = str(name or "").strip()
    if not b or not nm:
        return
    if b not in out:
        out[b] = nm


def _parse_constants(text, out):
    """解析 `action_constants.lua` 的 `= <bid>, -- 名字` 条目。

    覆盖 `ActionRankCommonType` / `ActionChangeCommonType` 两张表，
    形如 `epoint_gold = 97001, --點金`。
    """
    for m in re.finditer(r"=\s*(\d{4,9})\s*,\s*--\s*([^\n\r]+)", text):
        _add(out, m.group(1), m.group(2))


def _parse_client(text, out):
    """解析 `holiday_client_data.lua` 的 `bid=.., title=".."` 条目。"""
    for m in re.finditer(
            r"bid\s*=\s*(\d+)[^\n]{0,400}?title\s*=\s*\"([^\"]+)\"", text):
        _add(out, m.group(1), m.group(2))


def _parse_function(text, out):
    """解析 `function_data.lua` 的 `ids={...}, name=".."` 条目。

    一个 `ids` 里可能是逗号分隔的多个 bid（如 `{993206,993207}`），
    会逐个登记同一个名字。
    """
    for m in re.finditer(
            r"ids\s*=\s*\{([\d,\s]+)\}\s*,\s*name\s*=\s*\"([^\"]+)\"", text):
        for b in re.split(r"[,\s]+", m.group(1).strip()):
            _add(out, b, m.group(2))


def _parse_theme(text, out):
    """解析 `holiday_composite_theme_data.lua` 的
    `holiday_id=.., partner_name=".."` 条目（英雄主题卡池）。"""
    for m in re.finditer(
            r"holiday_id\s*=\s*(\d+)[^\n]{0,500}?partner_name\s*=\s*\"([^\"]+)\"",
            text):
        _add(out, m.group(1), m.group(2))


def load_holiday_names(force=False):
    """扫描 holiday_* 配置，提取 `{bid: 活动名}`（进程级缓存）。

    Args:
        force: True 时忽略缓存重新解析。

    Returns:
        dict —— `{bid(int): 活动名(str)}`。配置目录不存在时返回 `{}`。

    四路来源按 `action_constants` > `holiday_client_data` >
    `function_data` > `holiday_composite_theme_data` 的顺序合并，
    **先到先得**（前面的更权威）。
    """
    if _NAMES["data"] is not None and not force:
        return _NAMES["data"]

    out = {}
    d = cfg_dir()
    if not d:
        _NAMES["data"] = out
        _NAMES["stat"] = {"dir": "", "files": 0, "count": 0,
                          "error": "找不到配置目录"}
        return out

    parsers = [
        (F_CONST, _parse_constants),
        (F_CLIENT, _parse_client),
        (F_FUNC, _parse_function),
        (F_THEME, _parse_theme),
    ]
    files = 0
    per_file = {}
    for fn, fn_parse in parsers:
        p = os.path.join(d, fn)
        if not os.path.isfile(p):
            per_file[fn] = 0
            continue
        t = _read(p)
        if not t:
            per_file[fn] = 0
            continue
        before = len(out)
        try:
            fn_parse(t, out)
        except Exception as e:                  # ★ 单个文件坏掉不影响整体
            per_file[fn] = -1
            _NAMES["stat"] = {"dir": d, "files": files, "count": len(out),
                              "error": "%s: %s" % (fn, e)}
            continue
        per_file[fn] = len(out) - before
        files += 1

    _NAMES["data"] = out
    _NAMES["stat"] = {"dir": d, "files": files, "count": len(out),
                      "per_file": per_file, "error": ""}
    return out


# 名表缓存：`data` = {bid: 名}，`stat` = 解析统计（自检用）
_NAMES = {"data": None, "stat": {}}


def name_stat():
    """返回名表解析统计（自检 / 报告用）。

    Returns:
        dict —— `{"dir", "files", "count", "per_file", "error"}`。
    """
    if _NAMES["data"] is None:
        load_holiday_names()
    return dict(_NAMES["stat"] or {})


def name_of(bid, names=None):
    """`bid` -> 活动名；查不到返回 `活动{bid}`（**不抛异常**）。

    Args:
        bid: 活动 id（int / str 都吃）。
        names: 可选，预取的名表；None 时用缓存。
    """
    nm = names if names is not None else load_holiday_names()
    try:
        b = int(bid)
    except (TypeError, ValueError):
        return "活动%s" % (bid,)
    v = nm.get(b)
    if v:
        return v
    return "活动%d" % b


# ======================================================================
# 剩余时间格式化
# ======================================================================
def fmt_remain(sec):
    """把剩余秒格式化成可读中文。

    规则：
        `<= 0`        -> `已结束`
        `>= 1 天`     -> `12天3小时`（`12天` 整时省掉小时）
        `>= 1 小时`   -> `3小时20分`（`3小时` 整时省掉分钟）
        `>= 1 分钟`   -> `20分30秒`（`20分` 整时省掉秒）
        其余           -> `45秒`

    Args:
        sec: 剩余秒（None / 负值 / 非数字都按 `已结束` 处理）。
    """
    try:
        s = int(sec or 0)
    except (TypeError, ValueError):
        return "已结束"
    if s <= 0:
        return "已结束"
    day, rest = divmod(s, 86400)
    hour, rest = divmod(rest, 3600)
    minute, second = divmod(rest, 60)
    if day:
        return "%d天%d小时" % (day, hour) if hour else "%d天" % day
    if hour:
        return "%d小时%d分" % (hour, minute) if minute else "%d小时" % hour
    if minute:
        return "%d分%d秒" % (minute, second) if second else "%d分" % minute
    return "%d秒" % second


# ======================================================================
# 协议：拉数据（只读）
# ======================================================================
def _send(r, cmd, vals=None, secs=10.0):
    """发一条命令并收目标回包；任何异常都吞成 None（面板不能崩）。"""
    try:
        return r.send(cmd, vals or {}, secs=secs)
    except Exception:
        return None


def fetch_holidays(r):
    """`16601` 拉当前全部活动，合并名字，按剩余时间降序。

    Args:
        r: 有 `send(cmd, vals, secs=)` 的收发对象（`task_feature.make_r`）。

    Returns:
        list —— 每项 `{bid, name, remain_sec, remain_str, title, panel_type,
        camp_id, cli_type, end_at}`，按 `remain_sec` 从大到小排。
        回包为空时返回 `[]`。
    """
    d = _send(r, CMD_LIST, {}, secs=12.0)
    if not isinstance(d, dict):
        return []
    raw = d.get("holiday_list") or []
    if not isinstance(raw, list):
        return []
    names = load_holiday_names()
    out = []
    for it in raw:
        if not isinstance(it, dict):
            continue
        bid = it.get("bid")
        if not bid:
            continue
        try:
            remain = int(it.get("remain_sec") or 0)
        except (TypeError, ValueError):
            remain = 0
        # ★ 名字优先级：服务端 title（真·当期活动名）> 配置表 > 活动{bid}
        #   实测服务端 title 常为空 ⇒ 绝大多数情况落到配置表。
        srv_title = str(it.get("title") or "").strip()
        nm = srv_title or names.get(int(bid)) or name_of(bid, names)
        out.append({
            "bid": int(bid),
            "name": nm,
            "remain_sec": remain,
            "remain_str": fmt_remain(remain),
            "title": srv_title,
            "panel_type": it.get("panel_type"),
            "camp_id": it.get("camp_id"),
            "cli_type": it.get("cli_type"),
            "end_at": (QtCore.QDateTime.currentDateTime().toSecsSinceEpoch()
                       + remain) if remain else 0,
        })
    out.sort(key=lambda x: (-x["remain_sec"], x["bid"]))
    return out


def fetch_claimable(r):
    """`16602` 拉「每活动可领数」概览。

    ★ `16602` 的 recv 只有 `{bid, can_get_num}`，**没有任务列表**
      （任务列表见 `fetch_holiday_tasks`，走 `16603`）。

    Returns:
        dict —— `{bid(int): can_get_num(int)}`；失败返回 `{}`。
    """
    d = _send(r, CMD_CLAIMABLE, {}, secs=12.0)
    if not isinstance(d, dict):
        return {}
    out = {}
    for it in (d.get("holiday_list") or []):
        if not isinstance(it, dict):
            continue
        bid = it.get("bid")
        if not bid:
            continue
        try:
            out[int(bid)] = int(it.get("can_get_num") or 0)
        except (TypeError, ValueError):
            out[int(bid)] = 0
    return out


def fetch_holiday_tasks(r, bid):
    """`16603 {bid}` 拉某活动的任务列表（**只读查询，不领奖**）。

    ★ 实测：任务明细在 `16603` 回包的 `aim_list` 里，
      `16602` 只回 `can_get_num`。
      本函数**不发** `16604`（那是领奖）。

    Args:
        r: 收发对象。
        bid: 活动 id。

    Returns:
        list —— 每项 `{aim, aim_str, status, status_cn, item_list,
        arg_list}`；失败返回 `[]`。
    """
    try:
        b = int(bid)
    except (TypeError, ValueError):
        return []
    d = _send(r, CMD_TASKS, {"bid": b}, secs=10.0)
    if not isinstance(d, dict):
        return []
    out = []
    for a in (d.get("aim_list") or []):
        if not isinstance(a, dict):
            continue
        try:
            st = int(a.get("status") or 0)
        except (TypeError, ValueError):
            st = 0
        items = []
        for it in (a.get("item_list") or []):
            if isinstance(it, dict):
                items.append({"bid": it.get("bid"), "num": it.get("num")})
        args = []
        for it in (a.get("aim_args") or []):
            if isinstance(it, dict):
                args.append({
                    "key": it.get("aim_args_key"),
                    "val": it.get("aim_args_val"),
                    "str": it.get("aim_args_str") or "",
                })
        out.append({
            "aim": a.get("aim"),
            "aim_str": str(a.get("aim_str") or "").strip(),
            "status": st,
            "status_cn": STATUS_CN.get(st, "状态%d" % st),
            "item_list": items,
            "arg_list": args,
        })
    return out


def count_tasks(r, bid):
    """只数任务数量（`fetch_holiday_tasks` 的轻量封装）。

    Returns:
        int —— 任务条数；失败返回 `0`。
    """
    return len(fetch_holiday_tasks(r, bid))


# ======================================================================
# 后台工作线程
# ======================================================================
class _ListWorker(QtCore.QThread):
    """后台跑 `16601` + `16602`，不卡界面。"""

    log_line = QtCore.pyqtSignal(str)
    done = QtCore.pyqtSignal(object)      # [(活动 dict, 可领数 int), ...]
    failed = QtCore.pyqtSignal(str)

    def __init__(self, r, parent=None):
        super().__init__(parent)
        self.r = r

    def run(self):
        """拉清单 + 可领数，逐条发信号。"""
        try:
            self.log_line.emit("拉 16601 活动清单 …")
            acts = fetch_holidays(self.r)
            if not acts:
                self.failed.emit("16601 没有回包（检查连接 / 活动是否开启）")
                return
            self.log_line.emit("活动 %d 个，拉 16602 可领数 …" % len(acts))
            cl = fetch_claimable(self.r)
            rows = [(a, cl.get(a["bid"], 0)) for a in acts]
            self.log_line.emit("完成：%d 个活动" % len(rows))
            self.done.emit(rows)
        except Exception as e:                     # ★ 面板不能因线程崩
            self.failed.emit("%s: %s" % (type(e).__name__, e))


class _TaskWorker(QtCore.QThread):
    """后台跑 `16603 {bid}`（单活动任务明细）。"""

    done = QtCore.pyqtSignal(int, object)         # bid, [任务 dict]
    failed = QtCore.pyqtSignal(int, str)

    def __init__(self, r, bid, parent=None):
        super().__init__(parent)
        self.r = r
        self.bid = int(bid)

    def run(self):
        """拉该活动的任务明细。"""
        try:
            tasks = fetch_holiday_tasks(self.r, self.bid)
            self.done.emit(self.bid, tasks)
        except Exception as e:
            self.failed.emit(self.bid, "%s: %s" % (type(e).__name__, e))


# ======================================================================
# 面板
# ======================================================================
class _ActTable(QtWidgets.QTableWidget):
    """活动表（双击信号带出「行 -> bid」）。"""

    COLS = ("活动ID", "活动名", "剩余时间", "任务数", "可领数")

    def __init__(self, parent=None):
        super().__init__(0, len(self.COLS), parent)
        self.setHorizontalHeaderLabels(list(self.COLS))
        self.verticalHeader().setVisible(False)
        self.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        self.setSelectionMode(QtWidgets.QAbstractItemView.SingleSelection)
        self.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        self.setAlternatingRowColors(True)
        self.setSortingEnabled(True)
        hh = self.horizontalHeader()
        hh.setStretchLastSection(False)
        for i in range(len(self.COLS)):
            hh.setSectionResizeMode(
                i, QtWidgets.QHeaderView.ResizeToContents)
        hh.setSectionResizeMode(1, QtWidgets.QHeaderView.Stretch)

    def row_bid(self, row):
        """取某行的活动 id（取不到返回 None）。"""
        try:
            it = self.item(row, 0)
            return int(it.text()) if it else None
        except (TypeError, ValueError):
            return None


class ActivityPanel(QtWidgets.QWidget):
    """活动总览面板（只读）。

    表格列：`活动ID | 活动名 | 剩余时间 | 任务数 | 可领数`。
    双击某行 -> 拉 `16603`，在下方展开该活动的任务明细。

    Args:
        bot_getter: 无参函数，返回带 `.cli` 的 bot；None = 演示模式。
        parent: 父控件。
        log: 日志回调（缺省写状态栏）。
    """

    def __init__(self, bot_getter=None, parent=None, log=None):
        super().__init__(parent)
        self._bot_getter = bot_getter
        self._log = log
        self._rows = []          # [(活动 dict, 可领数), ...] 权威数据
        self._workers = []
        self._cur_bid = None
        self._build_ui()

    # ---------------- UI ----------------
    def _build_ui(self):
        """搭界面。"""
        lay = QtWidgets.QVBoxLayout(self)
        lay.setContentsMargins(8, 8, 8, 8)
        lay.setSpacing(6)

        # 顶栏
        bar = QtWidgets.QHBoxLayout()
        self.btn_refresh = QtWidgets.QPushButton("刷新（16601）")
        self.btn_refresh.clicked.connect(self.refresh)
        self.chk_tasks = QtWidgets.QCheckBox("刷新时顺带数任务（慢，逐条 16603）")
        self.chk_tasks.setChecked(False)
        self.lab_info = QtWidgets.QLabel("未加载")
        bar.addWidget(self.btn_refresh)
        bar.addWidget(self.chk_tasks)
        bar.addSpacing(12)
        bar.addWidget(self.lab_info, 1)
        lay.addLayout(bar)

        # 主表 + 任务明细（上下分割）
        split = QtWidgets.QSplitter(QtCore.Qt.Vertical)
        self.table = _ActTable()
        self.table.doubleClicked.connect(
            lambda idx: self._open_tasks(self.table.row_bid(idx.row())))
        split.addWidget(self.table)

        box = QtWidgets.QWidget()
        vb = QtWidgets.QVBoxLayout(box)
        vb.setContentsMargins(0, 4, 0, 0)
        vb.setSpacing(4)
        self.lab_task = QtWidgets.QLabel("双击上方某行 → 展开任务明细")
        f = self.lab_task.font()
        f.setBold(True)
        self.lab_task.setFont(f)
        vb.addWidget(self.lab_task)

        self.task_table = QtWidgets.QTableWidget(0, 5)
        self.task_table.setHorizontalHeaderLabels(
            ["档位", "说明", "状态", "道具", "参数"])
        self.task_table.verticalHeader().setVisible(False)
        self.task_table.setSelectionBehavior(
            QtWidgets.QAbstractItemView.SelectRows)
        self.task_table.setEditTriggers(
            QtWidgets.QAbstractItemView.NoEditTriggers)
        self.task_table.setAlternatingRowColors(True)
        th = self.task_table.horizontalHeader()
        th.setSectionResizeMode(1, QtWidgets.QHeaderView.Stretch)
        vb.addWidget(self.task_table)
        split.addWidget(box)
        split.setStretchFactor(0, 3)
        split.setStretchFactor(1, 2)
        lay.addWidget(split, 1)

        # 状态栏
        self.lab_status = QtWidgets.QLabel("就绪（只读：不发 16604 领奖）")
        self.lab_status.setWordWrap(True)
        lay.addWidget(self.lab_status)

    # ---------------- 基础 ----------------
    def _status(self, msg):
        """写状态栏 + 外部日志回调。"""
        self.lab_status.setText(str(msg))
        if callable(self._log):
            try:
                self._log(str(msg))
            except Exception:
                pass

    def _make_r(self):
        """从 `bot_getter` 造一个 `r`；拿不到返回 None。"""
        if not callable(self._bot_getter):
            return None
        try:
            bot = self._bot_getter()
        except Exception as e:
            self._status("取 bot 失败：%s" % e)
            return None
        if bot is None:
            return None
        try:
            import task_feature as TF
            return TF.make_r(bot, self._log or print)
        except Exception:
            # ★ 退路：直接用 bot.cli 造最小 shim（task_feature 不可用时）
            return _MiniR(getattr(bot, "cli", None))

    def _track(self, w):
        """登记工作线程并在结束后清理（防 QThread 析构 abort）。"""
        self._workers.append(w)
        w.finished.connect(lambda: self._workers.remove(w)
                           if w in self._workers else None)

    def stop(self):
        """停掉所有后台线程（关闭窗口前调用）。"""
        for w in list(self._workers):
            try:
                w.requestInterruption()
                w.quit()
                w.wait(1500)
            except Exception:
                pass
        self._workers = []

    # ---------------- 刷新 ----------------
    def refresh(self):
        """刷新活动清单（异步；`16601` → `16602`）。"""
        r = self._make_r()
        if r is None:
            self._status("没有可用 bot —— 只显示已有数据"
                         "（独立运行请带 -a/-p 或看演示数据）")
            return
        self.btn_refresh.setEnabled(False)
        self._status("刷新中 …")
        w = _ListWorker(r, self)
        w.log_line.connect(self._status)
        w.done.connect(self._on_list_done)
        w.failed.connect(self._on_list_failed)
        w.finished.connect(lambda: self.btn_refresh.setEnabled(True))
        self._track(w)
        w.start()

    def _on_list_failed(self, msg):
        """清单拉取失败。"""
        self._status("刷新失败：%s" % msg)

    def _on_list_done(self, rows):
        """清单到手 -> 填表。"""
        self.set_data(rows)
        n_cl = sum(1 for _a, c in rows if c)
        self._status("已加载 %d 个活动，其中 %d 个有可领奖励（只读，未领取）"
                     % (len(rows), n_cl))
        if self.chk_tasks.isChecked():
            self._count_tasks_async()

    def _count_tasks_async(self):
        """逐个活动数任务条数（串行后台线程里跑，避免打断连接）。"""
        if not self._rows:
            return
        r = self._make_r()
        if r is None:
            return
        self._status("数任务中（%d 个活动，逐条 16603）…" % len(self._rows))
        bids = [a["bid"] for a, _c in self._rows]
        box = {"n": 0, "total": len(bids)}

        w = _CountWorker(r, bids, self)
        w.one.connect(lambda bid, n: self._set_task_count(bid, n))
        w.progress.connect(
            lambda i, t: self._status("数任务 %d/%d …" % (i, t)))
        w.finished.connect(
            lambda: self._status("任务数统计完成（%d 个活动）"
                                 % box["total"]))
        self._track(w)
        w.start()

    def _set_task_count(self, bid, n):
        """把某个活动的任务数写回表格。"""
        for row in range(self.table.rowCount()):
            if self.table.row_bid(row) == bid:
                it = self.table.item(row, 3)
                if it is None:
                    it = QtWidgets.QTableWidgetItem()
                    self.table.setItem(row, 3, it)
                it.setText(str(n))
                break
        for rec, _c in self._rows:
            if rec.get("bid") == bid:
                rec["task_count"] = n
                break

    # ---------------- 数据 ----------------
    def set_data(self, rows):
        """直接灌数据（演示 / 自检用，不发协议）。

        Args:
            rows: `[(活动 dict, 可领数), ...]` 或 `[活动 dict, ...]`。
        """
        norm = []
        for it in (rows or []):
            if isinstance(it, tuple) and len(it) == 2:
                rec, cl = it
            else:
                rec, cl = it, None
            if not isinstance(rec, dict) or not rec.get("bid"):
                continue
            if cl is None:
                cl = rec.get("can_get_num", 0)
            try:
                cl = int(cl or 0)
            except (TypeError, ValueError):
                cl = 0
            norm.append((rec, cl))
        self._rows = norm

        tb = self.table
        tb.setSortingEnabled(False)
        tb.setRowCount(0)
        tb.setRowCount(len(norm))
        for i, (rec, cl) in enumerate(norm):
            bid = int(rec["bid"])
            remain = rec.get("remain_sec") or 0
            vals = [
                str(bid),
                rec.get("name") or name_of(bid),
                rec.get("remain_str") or fmt_remain(remain),
                str(rec.get("task_count") or ""),
                str(cl),
            ]
            for j, v in enumerate(vals):
                item = QtWidgets.QTableWidgetItem(v)
                if j in (0, 3, 4):
                    item.setTextAlignment(QtCore.Qt.AlignRight
                                          | QtCore.Qt.AlignVCenter)
                # ★ 结束的活动灰掉，一眼能看出来
                if j == 2 and remain <= 0:
                    item.setForeground(QtGui.QBrush(QtGui.QColor("#888888")))
                if j == 4 and cl > 0:
                    item.setForeground(QtGui.QBrush(QtGui.QColor("#1a7f37")))
                tb.setItem(i, j, item)
        tb.setSortingEnabled(True)
        self.lab_info.setText("活动 %d 个" % len(norm))

    # ---------------- 任务明细 ----------------
    def _open_tasks(self, bid):
        """双击某行 -> 拉该活动的任务明细（`16603`，只读）。"""
        if not bid:
            return
        self._cur_bid = bid
        self.lab_task.setText("活动 %s 的任务明细 —— 拉取中 …"
                              % name_of(bid))
        self.task_table.setRowCount(0)
        r = self._make_r()
        if r is None:
            self.lab_task.setText("活动 %s —— 没有可用 bot，无法拉明细"
                                  % name_of(bid))
            return
        w = _TaskWorker(r, bid, self)
        w.done.connect(self._on_tasks_done)
        w.failed.connect(
            lambda b, e: self.lab_task.setText("活动 %s 拉取失败：%s"
                                               % (name_of(b), e)))
        self._track(w)
        w.start()

    def _on_tasks_done(self, bid, tasks):
        """任务明细到手 -> 填下表。"""
        if bid != self._cur_bid:
            return                       # ★ 用户已经点了别的行，丢弃旧结果
        nm = name_of(bid)
        if not tasks:
            self.lab_task.setText("活动 %s（%s）—— 没有任务（或 16603 无回包）"
                                  % (nm, bid))
            self.task_table.setRowCount(0)
            return
        n_cl = sum(1 for t in tasks if t.get("status") == 1)
        self.lab_task.setText("活动 %s（%s）—— 任务 %d 个，可领 %d 个"
                              % (nm, bid, len(tasks), n_cl))
        self._set_task_count(bid, len(tasks))

        tb = self.task_table
        tb.setRowCount(0)
        tb.setRowCount(len(tasks))
        for i, t in enumerate(tasks):
            items = ", ".join(
                "%s x%s" % (it.get("bid"), it.get("num"))
                for it in t.get("item_list") or [])
            args = ", ".join(
                "k%s=%s%s" % (a.get("key"), a.get("val"),
                              ("/" + a["str"]) if a.get("str") else "")
                for a in t.get("arg_list") or [])
            vals = [str(t.get("aim")), t.get("aim_str") or "",
                    t.get("status_cn") or "", items, args]
            for j, v in enumerate(vals):
                item = QtWidgets.QTableWidgetItem(str(v))
                if j == 2:
                    c = {1: "#1a7f37", 2: "#888888"}.get(t.get("status"))
                    if c:
                        item.setForeground(QtGui.QBrush(QtGui.QColor(c)))
                tb.setItem(i, j, item)
        tb.resizeColumnsToContents()
        tb.horizontalHeader().setSectionResizeMode(
            1, QtWidgets.QHeaderView.Stretch)


class _CountWorker(QtCore.QThread):
    """逐活动数任务（串行；避免高频发包被服务端断线）。"""

    one = QtCore.pyqtSignal(int, int)          # bid, 任务数
    progress = QtCore.pyqtSignal(int, int)     # 已完成, 总数
    failed = QtCore.pyqtSignal(str)

    def __init__(self, r, bids, parent=None, gap=0.25):
        super().__init__(parent)
        self.r = r
        self.bids = list(bids)
        self.gap = gap

    def run(self):
        """逐个发 16603 数任务。"""
        import time
        total = len(self.bids)
        for i, bid in enumerate(self.bids, 1):
            if self.isInterruptionRequested():
                return
            try:
                n = count_tasks(self.r, bid)
            except Exception as e:
                self.failed.emit("%s: %s" % (type(e).__name__, e))
                n = 0
            self.one.emit(int(bid), n)
            self.progress.emit(i, total)
            time.sleep(self.gap)      # ★ 限速：连发会被断线


class _MiniR:
    """极小收发兜底（`task_feature` 不可用、只有裸 `cli` 时用）。"""

    def __init__(self, cli):
        self.cli = cli

    def send(self, cmd, vals=None, secs=10.0):
        """发一帧并收同号回包（超时返回 None）。"""
        import time
        cli = self.cli
        if cli is None:
            return None
        try:
            cli.send(cmd, vals or {})
        except Exception:
            return None
        t0 = time.time()
        out = None
        while time.time() - t0 < secs:
            try:
                for c, d in cli.pump(seconds=0.3):
                    if c == cmd:
                        out = d
            except Exception:
                break
            if out is not None:
                break
        return out


# ======================================================================
# 演示数据 / 自检
# ======================================================================
def _demo_rows():
    """演示数据（不登录时用；取自实测 bid 例子）。"""
    demo = [
        (993066, 1032750), (991027, 259200), (993014, 86400 * 3),
        (993059, 3600 * 5), (993063, 3600 * 2 + 1200), (993065, 900),
        (993103, 0), (993105, 0), (993107, 172800), (997031, 43200),
        (997032, 720,), (91022, 0),
    ]
    names = load_holiday_names()
    return [({"bid": b, "name": name_of(b, names), "remain_sec": s,
              "remain_str": fmt_remain(s)}, 0) for b, s in demo]


def _selftest():
    """自检：只跑名表解析 + 时间格式化，不开窗口。返回退出码。"""
    d = cfg_dir()
    names = load_holiday_names()
    st = name_stat()
    print("[selftest] 配置目录：%s" % (d or "<未找到>"))
    print("[selftest] 解析文件：%d 个" % st.get("files", 0))
    print("[selftest] 活动名条数：%d" % len(names))
    for fn, n in (st.get("per_file") or {}).items():
        print("    %-40s %s" % (fn, n))
    print("[selftest] 表格列名：%s" % " | ".join(_ActTable.COLS))
    print("[selftest] 剩余时间格式化：")
    for k in (1032750, 3600 * 3 + 1200, 1200, 45, 0, -5):
        print("    %-9s -> %s" % (k, fmt_remain(k)))
    miss = [b for b in (993066, 991027, 993014, 993059, 993105, 997031)
            if b not in names]
    print("[selftest] 关键 bid 缺名：%s" % (miss or "无"))
    return 0 if names else 2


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
        log("没拿到角色：%s" % (getattr(ol, "last_error", "") or "未知"))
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
    ap = argparse.ArgumentParser(description="活动总览面板（只读）")
    ap.add_argument("--selftest", action="store_true", help="只跑名表自检")
    ap.add_argument("-a", "--account", default="", help="账号")
    ap.add_argument("-p", "--password", default="", help="密码")
    ap.add_argument("--srv", default="ns_471", help="区服 id（默认 ns_471）")
    ap.add_argument("--channel", default=None, help="渠道（gjx / h365 / …）")
    args = ap.parse_args(argv)

    if args.selftest:
        return _selftest()

    app = QtWidgets.QApplication.instance() or QtWidgets.QApplication(sys.argv)
    try:                                     # 主题有就用
        import theme as TH
        TH.apply(app)
    except Exception:
        pass

    bot_box = {"bot": None}
    if args.account and args.password:
        print("[login] %s @ %s …" % (args.account, args.srv))
        bot_box["bot"] = _login(args.account, args.password, args.srv,
                                args.channel)
    win = QtWidgets.QWidget()
    win.setWindowTitle("活動總覽面板%s"
                       % ("" if bot_box["bot"] else "（演示數據）"))
    win.resize(980, 720)
    lay = QtWidgets.QVBoxLayout(win)
    lay.setContentsMargins(0, 0, 0, 0)
    panel = ActivityPanel(bot_getter=lambda: bot_box["bot"], parent=win)
    lay.addWidget(panel)

    if bot_box["bot"] is not None:
        panel.refresh()
    else:
        panel.set_data(_demo_rows())
        if not (args.account and args.password):
            panel._status("演示數據（不登錄）；要拉真數據用 -a 賬號 -p 密碼")

    win.show()
    code = app.exec_()
    try:                                     # 收线程，避免析构 abort
        panel.stop()
    except Exception:
        pass
    return code


if __name__ == "__main__":
    sys.exit(main())
