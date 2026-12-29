#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""伙伴查询面板（只读）—— 拉 11000 伙伴列表 + 合并配置表名字/阵营 + Qt 表格展示。

## 协议依据（已实测确认）
    11000 {} -> {sort_type, num, buy_num, partners:[...]}
        partners 每条字段：
            partner_id, bid, lev, star, skills[{pos,skill_bid}], break_lev,
            power, is_lock[], use_skin, end_time, resonate_lev, resonate_break_lev
    11025 {} -> 结构同上（probe_dispatch.Dispatch.partners() 走的就是这条）
    11002 {} -> 单个伙伴详情，共 29 字段（本面板不拉，只做字段参照）

    ★ 关键坑：11000/11025 回包里**没有 name / camp 字段**，只有 bid。
      名字和阵营必须用本地配置表 `data_partner_base` 反查，否则只能显示 bid。

## 配置原文（权威）
    文件：src_lua/config/partner_data.lua（热更新后 470196B / 当前 551688B）
    段落：data_partner_base = {
        [10101] = {bid=10101, name="實習列兵", type=..., pos_type=..., camp_type=1,
                   break_id=..., init_star=1, hero_pos="...", ...},
        [40501] = {bid=40501, name="懲戒天使", type=3, pos_type=2, camp_type=4,
                   break_id=502, init_star=5, hero_pos="連擊降療", ...},
        ...
    }
    全表 119 条，正则一次捞完：
        re.findall(r'\\[(\\d+)\\]\\s*=\\s*\\{bid=\\d+,\\s*name="([^"]+)"[^}]*?camp_type=(\\d)')
    camp_type 语义（配置表 + 客户端常量一致）：
        1 = 冰海軍   2 = 熔岩團   3 = 暴風隊   4 = 光   5 = 暗

## 用法
    python panel_partner.py                 # 打开 Qt 面板（内置假 bot 演示数据）
    python panel_partner.py --headless      # 不开窗，直接打印文本表格（自测用）
    python panel_partner.py --headless -n 20  # 只看前 20 条

## 集成到主界面
    from panel_partner import PartnerPanel
    panel = PartnerPanel(bot_getter=lambda: self.bot)   # bot_getter 返回当前 bot 或 None
"""
import argparse
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)

from paths import lua_config_path
from query_runtime import QueryReader, QueryStopped, partner_reply_groups, merge_partner_groups

PARTNER_LUA = lua_config_path("partner_data.lua")

# ---------------------------------------------------------------- 常量表
# 阵营中文名：直接对应配置表 camp_type 1..5
CAMP_NAME = {1: "冰海軍", 2: "熔岩團", 3: "暴風隊", 4: "登神者", 5: "異化魔"}
# 统计行用的两字简写（冰海N/熔岩N/暴风N/光N/暗N）
CAMP_SHORT = {1: "冰海", 2: "熔岩", 3: "暴風", 4: "光", 5: "暗"}
# 星级别名表：留空，需要时外部塞 {星级: 文案}，面板会优先用它
STAR_NAME = {}

CMD_PARTNER_LIST = 11025     # 当前客户端用于伙伴列表的基本信息快照
CMD_PARTNER_LIST2 = 11000    # 仅未收到主查询回复时尝试一次旧只读查询

_BASE_CACHE = {}


# ======================================================================
# 一、配置表
# ======================================================================
def load_partner_base(path=None, use_cache=True):
    """解析 config/partner_data.lua 的 data_partner_base 段。

    返回：
        {bid: {"name": str, "camp": int, "camp_name": str,
               "star": int, "pos_type": int, "break_id": int,
               "type": int, "hero_pos": str}}

    字段来源（配置原文）：
        [bid] = {bid=40501, name="懲戒天使", type=3, pos_type=2, camp_type=4,
                 break_id=502, init_star=5, hero_pos="連擊降療", ...}
        name     -> 伙伴名（繁体，客户端直接用）
        camp_type-> 阵营 1..5，见 CAMP_NAME
        init_star-> 初始星级
        type / pos_type / break_id / hero_pos -> 预留，面板暂不展示

    说明：11000 回包里没有 name，必须靠本表反查；读不到表就优雅降级成 bidN。
    """
    path = path or PARTNER_LUA
    if use_cache and path in _BASE_CACHE:
        return _BASE_CACHE[path]

    out = {}
    try:
        with open(path, encoding="utf-8", errors="replace") as source:
            text = source.read()
    except Exception as e:                                    # noqa: BLE001
        _BASE_CACHE[path] = out
        return out

    i = text.find("data_partner_base = {")
    seg = text[i:i + 400000] if i >= 0 else text

    # ① 主正则：bid 键 / 名字 / 阵营（已验证 119 条）
    pat = re.compile(r'\[(\d+)\]\s*=\s*\{bid=(\d+),\s*name="([^"]+)"[^}]*?camp_type=(\d)')
    # ② 附属字段：取名字之后的剩余片段，按需再抠
    pat_rest = re.compile(r'\[(\d+)\]\s*=\s*\{bid=\d+,\s*name="[^"]+"([^}]*)\}')

    rest = {}
    for m in pat_rest.finditer(seg):
        rest[int(m.group(1))] = m.group(2)

    def _num(chunk, key, default=0):
        """从片段里抠 key=数字。"""
        mm = re.search(r"\b" + key + r"=(\d+)", chunk or "")
        return int(mm.group(1)) if mm else default

    def _str(chunk, key, default=""):
        """从片段里抠 key="字符串"。"""
        mm = re.search(r"\b" + key + r'="([^"]*)"', chunk or "")
        return mm.group(1) if mm else default

    for m in pat.finditer(seg):
        key = int(m.group(1))
        camp = int(m.group(4))
        chunk = rest.get(key, "")
        out[key] = {
            "name": m.group(3),
            "camp": camp,
            "camp_name": CAMP_NAME.get(camp, "?"),
            "star": _num(chunk, "init_star", 0),
            "pos_type": _num(chunk, "pos_type", 0),
            "break_id": _num(chunk, "break_id", 0),
            "type": _num(chunk, "type", 0),
            "hero_pos": _str(chunk, "hero_pos", ""),
        }
    _BASE_CACHE[path] = out
    return out


# ======================================================================
# 二、协议：拉伙伴 + 合并配置
# ======================================================================
def _norm_one(p, base):
    """把 11000 回包里的一条伙伴记录补成面板用的扁平字典。

    输入字段（协议原文）：partner_id, bid, lev, star, skills[], break_lev,
        power, is_lock[], use_skin, end_time, resonate_lev, resonate_break_lev
    输出额外补：name / camp / camp_name / camp_short（全部来自配置表 data_partner_base）
    """
    p = dict(p or {})
    bid = p.get("bid")
    cfg = base.get(bid) or {}
    camp = cfg.get("camp", 0)
    return {
        "partner_id": p.get("partner_id", 0),
        "bid": bid,
        "name": p.get("name") or cfg.get("name") or ("bid%s" % bid),
        "camp": camp,
        "camp_name": cfg.get("camp_name") or CAMP_NAME.get(camp, "?"),
        "camp_short": CAMP_SHORT.get(camp, "?"),
        "star": p.get("star", 0) or 0,
        "lev": p.get("lev", 0) or 0,
        "power": p.get("power", 0) or 0,
        "break_lev": p.get("break_lev", 0) or 0,
        "resonate_lev": p.get("resonate_lev", 0) or 0,
        "resonate_break_lev": p.get("resonate_break_lev", 0) or 0,
        "skills": p.get("skills") or [],
        "is_lock": p.get("is_lock") or [],
        "use_skin": p.get("use_skin", 0),
        "end_time": p.get("end_time", 0),
        "raw": p,
    }


def fetch_partners(r, log=print, cmd=CMD_PARTNER_LIST, stop=None, evidence=None, secs=10):
    """Read a validated partner snapshot and map names from client config.

    参数：
        r    —— task_feature.make_r(bot, log) 造出来的 R（.send(cmd, body, secs=...)）
        log  —— 日志函数
        cmd  —— 默认11025；只有未收到回复才尝试一次旧11000只读查询

    返回：
        [{"partner_id","bid","name","camp","camp_name","star","lev","power",
          "break_lev","resonate_lev","resonate_break_lev", ...}, ...]
        按power降序；有效空表返回[]，无效回包/取消抛异常，不冒充空表。
    """
    r = r if isinstance(r, QueryReader) else QueryReader(r, stop)
    r.check()
    if type(secs) is not int or not 1 <= secs <= 20:
        raise ValueError("伙伴查询等待必须为 1 至 20 秒")
    if cmd not in (CMD_PARTNER_LIST, CMD_PARTNER_LIST2):
        raise ValueError("伙伴查询类型无效")
    base = load_partner_base()
    payload = None
    used = cmd

    def read(command):
        client = r.cli
        index = len(getattr(client, "frames", []))
        value = r.send(command, {}, secs=secs)
        r.check()
        # HeroModel.updateHeroList upserts each returned group, not only the last.
        frames = list(getattr(client, "frames", []))[index:]
        values = partner_reply_groups(client, command, frames, value)
        r.check()
        return values

    try:
        payload = read(cmd)
    except (QueryStopped, ValueError):
        raise
    except Exception as e:                                    # noqa: BLE001
        log("[伙伴] 查询异常：" + type(e).__name__)
        payload = None

    if payload is None and cmd != CMD_PARTNER_LIST2:
        r.check()
        log("[伙伴] 未收到列表，尝试一次备用只读查询")
        used = CMD_PARTNER_LIST2
        try:
            payload = read(CMD_PARTNER_LIST2)
        except (QueryStopped, ValueError):
            raise
        except Exception as e:                                # noqa: BLE001
            log("[伙伴] 备用查询异常：" + type(e).__name__)
            payload = None

    r.check()
    merged = merge_partner_groups(payload, strict=True)
    if merged is None:
        raise ValueError("伙伴列表回包未确认")
    if evidence is not None:
        evidence.update(command=used, frames=len(payload), distinctPartners=len(merged["partners"]))
    out = [_norm_one(p, base) for p in merged["partners"]]

    def _pk(x):
        """排序键：战力优先，其次星级、等级。"""
        return (-int(x.get("power") or 0),
                -int(x.get("star") or 0),
                -int(x.get("lev") or 0))

    out.sort(key=_pk)
    log("[伙伴] %s 拉到 %d 个伙伴（配置表 %d 条）"
        % (used, len(out), len(base)))
    return out


def summarize(partners):
    """统计伙伴列表：总数 / 总战力 / 阵营分布 / 最高星级。

    返回：
        {"total":N, "power":总战力, "by_camp":{1:n,...}, "by_camp_name":{名:n},
         "max_star":n, "avg_power":int}
    """
    partners = partners or []
    by_camp = {k: 0 for k in CAMP_NAME}
    power = 0
    max_star = 0
    for p in partners:
        c = p.get("camp") or 0
        by_camp[c] = by_camp.get(c, 0) + 1
        try:
            power += int(p.get("power") or 0)
        except (TypeError, ValueError):
            pass
        try:
            max_star = max(max_star, int(p.get("star") or 0))
        except (TypeError, ValueError):
            pass
    total = len(partners)
    return {
        "total": total,
        "power": power,
        "by_camp": by_camp,
        "by_camp_name": {CAMP_NAME.get(k, k): v for k, v in by_camp.items()},
        "max_star": max_star,
        "avg_power": int(power / total) if total else 0,
    }


def format_summary(st):
    """把 summarize() 的结果拼成一行顶部提示文案。

    格式（需求原文）：共 N 个伙伴，总战力 XXX，阵营分布：冰海N/熔岩N/暴风N/光N/暗N
    """
    st = st or {}
    bc = st.get("by_camp") or {}
    dist = "/".join("%s%d" % (CAMP_SHORT[c], bc.get(c, 0)) for c in sorted(CAMP_NAME))
    return "共 %d 个伙伴，总战力 %s，阵营分布：%s" % (
        st.get("total", 0), fmt_num(st.get("power", 0)), dist)


def fmt_num(n):
    """数字千分位（战力看大数方便）。"""
    try:
        return "{:,}".format(int(n))
    except (TypeError, ValueError):
        return str(n)


def run(bot, log=print, stop=None):
    """完整流程：bot -> make_r -> 11000 拉伙伴 -> 统计。

    返回：
        {"ok": bool, "partners": [...], **summarize(), "error": str}
        失败时 ok=False，partners=[]，error 带原因（不抛异常，方便面板直接调）。
    """
    if bot is None:
        return {"ok": False, "partners": [], "error": "bot 为空（未登录？）",
                "total": 0, "power": 0, "by_camp": {}, "max_star": 0, "avg_power": 0}
    try:
        from task_feature import make_r
        r = make_r(bot, log)
    except Exception as e:                                    # noqa: BLE001
        return {"ok": False, "partners": [], "error": "make_r 失败：%s" % e,
                "total": 0, "power": 0, "by_camp": {}, "max_star": 0, "avg_power": 0}

    try:
        evidence = {}
        partners = fetch_partners(r, log=log, stop=stop, evidence=evidence)
    except Exception as e:                                    # noqa: BLE001
        return {"ok": False, "partners": [], "error": "拉取失败：%s" % e,
                "total": 0, "power": 0, "by_camp": {}, "max_star": 0, "avg_power": 0}

    st = summarize(partners)
    st["ok"] = True
    st["partners"] = partners
    st["error"] = ""
    st["query"] = evidence
    st["readerEvidence"] = getattr(r, "partner_reply_evidence", None)
    log("[伙伴] " + format_summary(st))
    return st


# ======================================================================
# 三、Qt 面板
# ======================================================================
TABLE_COLS = ["序号", "名称", "星级", "等级", "战力", "阵营", "突破", "共鸣"]
COL_NUM, COL_NAME, COL_STAR, COL_LEV, COL_POWER, COL_CAMP, COL_BREAK, COL_RESO = range(8)

# 数值列排序角色：让 QTableWidget 按 int 排序（否则 "10,855" 会按字符串排错）
_SORT_ROLE = 0x0100 + 1


def _qt():
    """延迟导入 PyQt5（headless 自测时不需要 Qt）。"""
    from PyQt5 import QtCore, QtGui, QtWidgets
    return QtCore, QtGui, QtWidgets


try:                                    # 有 PyQt5 就正常定义，没有也不炸 import
    _QtCore, _QtGui, _QtWidgets = _qt()

    class _PartnerFetchWorker(_QtCore.QThread):
        line = _QtCore.pyqtSignal(str)

        def __init__(self, bot, parent=None):
            super().__init__(parent)
            self.bot, self.client = bot, bot.cli
            self.socket = getattr(self.client, "sock", QueryReader.NO_SOCKET)
            self.result = None

        def run(self):
            if self.bot.cli is not self.client:
                self.result = {"ok": False, "error": "伙伴查询连接已变化"}
                return
            try:
                self.result = run(self.bot, log=self.line.emit, stop=self.isInterruptionRequested)
            except Exception as error:
                self.result = {"ok": False, "error": type(error).__name__}

    class _NumItem(_QtWidgets.QTableWidgetItem):
        """数值单元格：显示可以带千分位，`<` 一律按 int 比较（表头排序才对）。

        Qt 的排序默认走 QTableWidgetItem.__lt__（比 DisplayRole 字符串），
        "10,855" < "9,333" 会得出 True，战力列就排反了 —— 所以单独开一个子类。
        """

        def __init__(self, value, text=None):
            super(_NumItem, self).__init__()
            self._v = int(value or 0)
            self.setData(_QtCore.Qt.DisplayRole, self._v)
            if text is not None:
                self.setText(str(text))

        def __lt__(self, other):
            """按数值比较；拿不到数值就退回 Qt 默认行为。"""
            try:
                return self._v < int(getattr(other, "_v", None))
            except (TypeError, ValueError):
                return super(_NumItem, self).__lt__(other)

        def data(self, role):
            """额外提供 _SORT_ROLE，方便需要时直接取原值。"""
            if role == _SORT_ROLE:
                return self._v
            return super(_NumItem, self).data(role)

    class PartnerPanel(_QtWidgets.QWidget):
        """伙伴查询面板（只读）。

        构造：
            PartnerPanel(bot_getter=None, parent=None)
            bot_getter —— 无参函数，返回当前 bot（可能 None）；不传则面板无法联网，
                          只能看注入的静态数据。

        功能：
            · 「刷新」按钮 -> refresh()：拿 bot -> fetch_partners(11000) -> 填表
            · 表头点击排序（序号/星级/等级/战力/突破/共鸣 按数值排）
            · 搜索框按名字/阵营过滤
            · 顶部一行统计：共 N 个伙伴，总战力 XXX，阵营分布：冰海N/熔岩N/暴风N/光N/暗N
        """

        refresh_finished = _QtCore.pyqtSignal(bool)

        def __init__(self, bot_getter=None, parent=None):
            super(PartnerPanel, self).__init__(parent)
            self.bot_getter = bot_getter
            self._rows = []          # 当前全量伙伴（未过滤）
            self._stat = {}
            self._worker = None
            self._fetch_busy = False
            self._query_host = None
            self._closing = False
            self._refresh_button_enabled = True
            self.setWindowTitle("伙伴查询面板")
            self.setObjectName("PartnerPanel")
            self._build()
            self.resize(980, 640)

        # ---------------------------------------------------------- 构建
        def _build(self):
            QtWidgets = _QtWidgets
            QtCore = _QtCore
            v = QtWidgets.QVBoxLayout(self)

            # ---- 顶部工具条：刷新 / 搜索 / 面包屑
            top = QtWidgets.QHBoxLayout()
            self.btn_refresh = QtWidgets.QPushButton("刷新")
            self.btn_refresh.setToolTip("重新拉 11000 伙伴列表")
            self.btn_refresh.clicked.connect(self.refresh)
            top.addWidget(self.btn_refresh)

            top.addWidget(QtWidgets.QLabel("搜索："))
            self.ed_search = QtWidgets.QLineEdit()
            self.ed_search.setPlaceholderText("输入名字 / 阵营，实时过滤")
            self.ed_search.setClearButtonEnabled(True)
            self.ed_search.textChanged.connect(self._apply_filter)
            top.addWidget(self.ed_search, 1)

            self.cb_camp = QtWidgets.QComboBox()
            self.cb_camp.addItem("全部阵营", 0)
            for c in sorted(CAMP_NAME):
                self.cb_camp.addItem(CAMP_NAME[c], c)
            self.cb_camp.currentIndexChanged.connect(self._apply_filter)
            top.addWidget(self.cb_camp)
            v.addLayout(top)

            # ---- 统计行
            self.lb_sum = QtWidgets.QLabel("尚未刷新")
            self.lb_sum.setWordWrap(True)
            self.lb_sum.setStyleSheet(
                "color:#8b949e;padding:6px;background:#161b22;"
                "border:1px solid #30363d;border-radius:4px;")
            v.addWidget(self.lb_sum)

            # ---- 表格
            self.table = QtWidgets.QTableWidget(0, len(TABLE_COLS))
            self.table.setHorizontalHeaderLabels(TABLE_COLS)
            self.table.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
            self.table.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
            self.table.setSelectionMode(QtWidgets.QAbstractItemView.SingleSelection)
            self.table.setAlternatingRowColors(True)
            self.table.verticalHeader().setVisible(False)
            hh = self.table.horizontalHeader()
            hh.setStretchLastSection(True)
            hh.setSectionResizeMode(COL_NAME, QtWidgets.QHeaderView.Stretch)
            self.table.setSortingEnabled(True)     # 点表头即排序
            self.table.sortItems(COL_POWER, QtCore.Qt.DescendingOrder)
            v.addWidget(self.table, 1)

            self.lb_tip = QtWidgets.QLabel("")
            self.lb_tip.setStyleSheet("color:#8b949e;padding:2px;")
            v.addWidget(self.lb_tip)

        # ---------------------------------------------------------- 数据
        def set_partners(self, partners, note=""):
            """直接灌入伙伴列表（便于外部/自测注入，不联网）。"""
            self._rows = list(partners or [])
            self._stat = summarize(self._rows)
            self.lb_sum.setText(format_summary(self._stat) if self._rows
                                else "共 0 个伙伴")
            self._fill_table()
            self.lb_tip.setText(note or "")

        def refresh(self):
            """Reserve the host, query off GUI, apply only after actual finish."""
            if self._closing or getattr(self, "_host_closing", False) or self.has_active_work():
                return False
            host = self.window()
            serialized = (getattr(host, "_refreshing", False)
                          and getattr(host, "_refresh_panel", None) is self)
            if not self.isEnabled() and not serialized:
                return False
            try:
                bot = self.bot_getter() if callable(self.bot_getter) else None
                if bot is None or getattr(bot, "cli", None) is None:
                    raise RuntimeError("未连接，先登录再刷新")
            except Exception:
                self.lb_tip.setText("未连接，先登录再刷新")
                return False
            acquire = getattr(host, "acquire_panel_operation", None)
            if callable(acquire) and not serialized:
                if not acquire(self):
                    return False
                self._query_host = host
            self._refresh_button_enabled = self.btn_refresh.isEnabledTo(self)
            self.btn_refresh.setEnabled(False)
            self._fetch_busy = True
            self.lb_tip.setText("伙伴查询中…")
            try:
                self._worker = _PartnerFetchWorker(bot, parent=self)
                self._worker.line.connect(self._log)
                self._worker.finished.connect(self._on_refresh_finished)
                self._worker.start()
            except Exception as error:
                self._on_refresh_finished("伙伴查询启动失败：" + type(error).__name__)
                return False
            return True

        def has_active_work(self):
            return self._fetch_busy or (self._worker is not None and self._worker.isRunning())

        def stop(self):
            if self._worker is not None:
                self._worker.requestInterruption()
            return not self.has_active_work()

        def _on_refresh_finished(self, error=None):
            worker = self._worker
            ok = False
            try:
                host = self.window()
                current = (getattr(host, "_bot", None) if hasattr(host, "acquire_panel_operation")
                           else self.bot_getter() if callable(self.bot_getter) else None)
                if (self._closing or getattr(self, "_host_closing", False)
                        or (worker is not None and worker.isInterruptionRequested())):
                    self.lb_tip.setText("已停止伙伴查询；保留上次数据")
                elif worker is not None and (
                        current is not worker.bot or worker.bot.cli is not worker.client
                        or getattr(worker.client, "sock", QueryReader.NO_SOCKET) is not worker.socket):
                    self.lb_tip.setText("连接已变化；未应用查询结果")
                elif error:
                    self.lb_tip.setText(str(error))
                elif worker is not None and isinstance(worker.result, dict):
                    self._stat = worker.result
                    ok = self._stat.get("ok") is True
                    if ok:
                        self.set_partners(self._stat["partners"])
                        self._stat = worker.result
                        self.lb_tip.setText("已确认刷新，%d 个伙伴" % len(self._rows))
                    else:
                        self.lb_tip.setText(self._stat.get("error") or "伙伴查询未确认")
                else:
                    self.lb_tip.setText("伙伴查询未返回结果")
            except Exception as failure:
                self.lb_tip.setText("伙伴结果未应用：" + type(failure).__name__)
            finally:
                self._worker = None
                self._fetch_busy = False
                self.btn_refresh.setEnabled(self._refresh_button_enabled)
                if self._query_host is not None:
                    self._query_host.release_panel_operation(self)
                    self._query_host = None
                if worker is not None:
                    worker.deleteLater()
            self.refresh_finished.emit(ok)
            if self._closing:
                _QtCore.QTimer.singleShot(0, self.close)

        def closeEvent(self, event):
            self._closing = True
            self.stop()
            if self.has_active_work():
                event.ignore()
            else:
                super().closeEvent(event)

        def _log(self, msg):
            """内部日志：写到 lb_tip 并转发到 stdout（面板里没有 console）。"""
            try:
                self.lb_tip.setText(str(msg))
            except Exception:                                 # noqa: BLE001
                pass
            try:
                print(msg)
            except Exception:                                 # noqa: BLE001
                pass

        # ---------------------------------------------------------- 渲染
        def _fill_table(self):
            """按 self._rows 重建表格（序号随战力降序重新编号）。"""
            QtWidgets = _QtWidgets
            QtCore = _QtCore
            self.table.setSortingEnabled(False)       # 填表期间必须关，否则行错位
            self.table.setRowCount(0)
            for i, p in enumerate(self._rows, 1):
                r = self.table.rowCount()
                self.table.insertRow(r)
                star = p.get("star") or 0
                star_txt = STAR_NAME.get(star) or ("%s星" % star if star else "-")
                items = [
                    self._num_item(i),
                    self._txt_item(p.get("name") or "bid%s" % p.get("bid")),
                    self._num_item(star, star_txt),
                    self._num_item(p.get("lev") or 0),
                    self._num_item(p.get("power") or 0, fmt_num(p.get("power") or 0)),
                    self._txt_item(p.get("camp_name") or "?"),
                    self._num_item(p.get("break_lev") or 0),
                    self._num_item(p.get("resonate_lev") or 0),
                ]
                for c, it in enumerate(items):
                    if c == COL_POWER:
                        it.setTextAlignment(QtCore.Qt.AlignRight | QtCore.Qt.AlignVCenter)
                    if c in (COL_STAR, COL_LEV, COL_BREAK, COL_RESO, COL_CAMP):
                        it.setTextAlignment(QtCore.Qt.AlignCenter)
                    self.table.setItem(r, c, it)
            self.table.setSortingEnabled(True)
            self.table.resizeColumnsToContents()
            self.table.horizontalHeader().setSectionResizeMode(
                COL_NAME, QtWidgets.QHeaderView.Stretch)
            self._apply_filter()

        @staticmethod
        def _num_item(value, text=None):
            """数值列：用 _NumItem（int 排序 + 可自定义显示文案）。"""
            return _NumItem(value, text)

        @staticmethod
        def _txt_item(text):
            """文本列。"""
            return _QtWidgets.QTableWidgetItem("" if text is None else str(text))

        # ---------------------------------------------------------- 过滤
        def _apply_filter(self):
            """按搜索框 + 阵营下拉隐藏不匹配行（不改数据，只 setRowHidden）。"""
            kw = (self.ed_search.text() or "").strip().lower()
            camp = self.cb_camp.currentData() if hasattr(self, "cb_camp") else 0
            shown = 0
            for r in range(self.table.rowCount()):
                it_name = self.table.item(r, COL_NAME)
                it_camp = self.table.item(r, COL_CAMP)
                name = (it_name.text() if it_name else "").lower()
                cname = it_camp.text() if it_camp else ""
                ok = (not kw) or (kw in name) or (kw in cname.lower())
                if camp:
                    ok = ok and (cname == CAMP_NAME.get(camp))
                self.table.setRowHidden(r, not ok)
                shown += 1 if ok else 0
            if self._rows:
                self.lb_tip.setText("显示 %d / %d 条" % (shown, self.table.rowCount()))

        # ---------------------------------------------------------- 便捷
        def export_rows(self):
            """导出当前全量伙伴为 list[dict]（给主界面 / 报告用）。"""
            return list(self._rows)

except Exception as _e:                                          # noqa: BLE001
    # 没有 PyQt5 的环境（纯 CLI 跑协议）只少了面板类，协议函数照样可用
    class PartnerPanel(object):                                  # type: ignore
        """PyQt5 不可用时的占位类（保证 import 不失败）。"""

        def __init__(self, *a, **kw):
            raise RuntimeError("PyQt5 不可用：%s" % _e)


# ======================================================================
# 四、自测：假 bot / 假 R（不开窗也能验证解析与统计）
# ======================================================================
class _FakeR(object):
    """假 R，接口对齐 task_feature.RShim.send(cmd, vals, secs=...)。

    用配置表 data_partner_base 造数据：星级取 init_star，战力按 bid 派生，
    保证每次跑出来的表格数值稳定（不随机会话复现不了）。
    """

    def __init__(self, base, limit=None):
        self.base = base
        self.limit = limit
        self.calls = []
        self.cli = self
        self.sock = object()

    def send(self, cmd, vals=None, secs=8.0, **kw):
        """只实现 11000/11025，其余命令返回 {}。"""
        self.calls.append((cmd, dict(vals or {})))
        if cmd not in (CMD_PARTNER_LIST, CMD_PARTNER_LIST2):
            return {}
        items = sorted(self.base.items())[:self.limit] if self.limit else sorted(self.base.items())
        partners = []
        for idx, (bid, cfg) in enumerate(items, 1):
            star = cfg.get("star") or 1
            # 战力派生：星级权重 + bid 尾数，够真实感也不会撞
            power = star * 1800 + (bid % 100) * 37 + (bid // 10000) * 260
            partners.append({
                "partner_id": 100000 + idx,
                "bid": bid,
                "lev": 40 + (bid % 30),
                "star": star,
                "skills": [{"pos": 1, "skill_bid": bid * 10 + 1}],
                "break_lev": (bid // 100) % 5,
                "power": power,
                "is_lock": [],
                "use_skin": 0,
                "end_time": 0,
                "resonate_lev": (bid % 7),
                "resonate_break_lev": 0,
            })
        return {"sort_type": 1, "num": len(partners), "buy_num": 0,
                "partners": partners}


class _FakeBot(object):
    """假 bot：结构对齐 get_100.Bot —— task_feature.make_r 只用到 `.cli`。

    ★ 关键：`task_feature._ask()` 的真实收包路径是
        cli.send(cmd, vals)  发
        cli.pump(...)        收（yield (cmd, dict)）
      所以假 cli 必须实现 **send + pump 两个方法**，
      只写 send 会让 _ask 吞成 None（一开始踩的就是这个坑）。
    """

    class _Cli(object):
        def __init__(self, fake_r):
            self._r = fake_r
            self._pending = []          # 待被 pump 取走的帧
            self.sock = object()

        def send(self, cmd, vals=None, **kw):
            """发包：把回包挂进队列，等 pump 取。"""
            d = self._r.send(cmd, vals, **kw)
            self._pending.append((cmd, d))
            return d

        def pump(self, seconds=0.25, quiet_break=0.6, until=None):
            """收包：把队列里的帧吐出来（模仿真 cli 的生成器）。"""
            out = self._pending[:]      # ★ 必须先切片复制：切片清空会连带清掉别名
            del self._pending[:]
            for frame in out:
                yield frame

        def send_prev(self, *a, **kw):
            return None

    def __init__(self, fake_r):
        self.cli = self._Cli(fake_r)


def _demo_partners(limit=None):
    """自测数据：读配置表 -> 假 R -> fetch_partners 完整走一遍合并逻辑。"""
    base = load_partner_base()
    r = _FakeR(base, limit=limit)
    return fetch_partners(r, log=lambda m: None)


def _print_table(rows, limit=None):
    """headless 模式下打印文本表格（列名与 Qt 面板一致）。"""
    head = "  ".join(TABLE_COLS)
    print(head)
    print("-" * 92)
    for i, p in enumerate(rows[:limit] if limit else rows, 1):
        print("%4d  %-14s %4s %6s %10s  %-6s %4s %4s" % (
            i, p["name"], p["star"], p["lev"], fmt_num(p["power"]),
            p["camp_name"], p["break_lev"], p["resonate_lev"]))


def main(argv=None):
    """独立运行入口：默认开 Qt 面板，--headless 只打文本表格。"""
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")

    ap = argparse.ArgumentParser(description="伙伴查询面板（只读）")
    ap.add_argument("--headless", action="store_true", help="不开窗，只打印文本表格")
    ap.add_argument("-n", "--limit", type=int, default=0, help="只看前 N 条（0=全部）")
    args = ap.parse_args(argv)

    base = load_partner_base()
    print("[配置] %s" % PARTNER_LUA)
    print("[配置] data_partner_base 解析到 %d 个伙伴" % len(base))
    if not base:
        print("[配置] 配置表读取失败，后续只能显示 bid")
        return 1

    rows = _demo_partners(limit=args.limit or None)
    st = summarize(rows)
    print("[协议] 11000 假回包 -> 合并后 %d 条" % len(rows))
    print("[统计] " + format_summary(st))
    print("[统计] 最高星级 %s / 平均战力 %s" % (st["max_star"], fmt_num(st["avg_power"])))
    print("")
    _print_table(rows, limit=args.limit or None)

    if args.headless:
        return 0

    # ---- 开窗模式：用假数据源演示（真机把 bot_getter 换成返回当前 bot）
    app = _QtWidgets.QApplication.instance() or _QtWidgets.QApplication(sys.argv[:1])
    panel = PartnerPanel(bot_getter=None)
    panel.set_partners(rows, note="演示数据（配置表 + 假 R），接真机后点「刷新」")
    panel.show()
    return app.exec_()


if __name__ == "__main__":
    sys.exit(main())
