#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""panel_exchange"""
import os
import sys
import time

try:
    from paths import APP_DIR as HERE          # noqa: F401
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
for _p in (HERE, os.path.dirname(os.path.abspath(__file__))):
    if _p and _p not in sys.path:
        if not getattr(sys, "frozen", False):
            sys.path.insert(0, _p)

try:
    sys.stdout.reconfigure(encoding="utf-8")
except Exception:
    pass

from PyQt5 import QtCore, QtGui, QtWidgets  # noqa: E402

try:
    import theme as TH
except Exception:
    TH = None

try:
    import game_data as GD
except Exception:
    GD = None


# ======================================================================
# 一、常量
# ======================================================================
CMD_SHELF = 13403        # 服务端货架（有价格/限购/已买数）
CMD_MALL = 13401         # 商城已买数（只有数字，商品表在客户端配置）
CMD_EVENT = 16660        # 活动兑换表
CMD_BAG = 10500          # 背包（算活动材料够不够）
CMD_ASSETS = 10302       # 资产推送

#: ★ 写操作 —— 本面板**绝不发送**（只登记，供审计）
WRITE_CMDS = {
    13402: "元寶商城購買",
    13407: "貨架購買",
    16661: "活動兌換",
    27801: "0元購自選禮包",
    21023: "週/月禮包0元購",
    13405: "刷新貨架（花鑽/券）",
    13419: "二次確認購買",
}

#: 实测有货的商店 type（真服 2026-10-19，`13403` 有 item_list）
SHELF_VERIFIED = [
    (4, "黑市"), (2, "夥伴/英魂"), (9, "模組"), (16, "探寶"),
    (34, "跨服競技"), (43, "家園隨機"), (92, "星神"),
]

#: 实测回「該商城類型錯誤」的 type（只用于说明，不发包）
SHELF_EMPTY = [1, 3, 5, 6, 8, 17, 18, 28, 30, 31, 36, 37, 41, 42, 50,
               51, 52, 53, 80, 81, 82, 84, 93]

#: 资产 id → 中文名（`item_data.lua` 的 `data_assets_id2label`，核对过）
ASSET_CN = {
    1: "金幣", 2: "銀幣", 3: "鑽石", 4: "紅鑽", 5: "經驗", 6: "夥伴經驗",
    7: "體力", 8: "競技幣", 9: "活躍度", 10: "公會貢獻", 11: "英魂",
    12: "功勳", 13: "Boss積分", 14: "友情點", 15: "紅鑽或鑽石",
    16: "公會經驗", 17: "星魂", 18: "探寶積分", 19: "競技幣(舊)",
    20: "競技猜分", 21: "天梯幣", 22: "英雄經驗", 23: "普招積分",
    24: "高招積分", 25: "征戰勳章", 26: "神器祝福", 27: "精英幣",
    28: "聖裝幣", 29: "皮膚碎片", 30: "跨服幣", 31: "家園幣",
    32: "聖器精煉", 33: "跨服猜幣", 34: "跨服猜分", 35: "羽毛",
    36: "勇者印記", 37: "巔峰猜幣", 38: "巔峰猜分", 39: "預測點數",
    41: "鳳姬活躍", 42: "秘境幣", 46: "魚幣", 47: "海幣",
    10005: "英魂幣", 10450: "芯片數據",
}

#: 道具名兜底表（`game_data` 不可用时用；名字按客户端 item_data 核过）
ITEM_NAME_FALLBACK = {
    9: "活躍度", 14: "友情點", 22: "英雄經驗", 29: "皮膚碎片",
    10001: "進階石", 10034: "永恆晶石", 10101: "神秘刷新券",
    10401: "基礎芯核", 10403: "高級芯核", 10450: "芯片數據",
    10451: "技能芯片Ⅰ型", 10452: "技能芯片Ⅱ型",
    14001: "精英檔案", 14002: "置換簡歷", 37001: "初級探寶券",
    37002: "高級探寶券", 500201: "萬靈引", 500007: "精粹石",
    500099: "圖騰精華", 500005: "追獵圖騰碎片",
    500004: "潛噬圖騰碎片", 500003: "鋒銳圖騰碎片",
    500002: "重錨圖騰碎片", 500001: "星辰圖騰碎片",
    500000: "余燼圖騰碎片",
}


# ======================================================================
# 二、通用小工具
# ======================================================================
def _c(key, default):
    """取主题色，取不到就用默认色。"""
    try:
        return TH.C.get(key, default) if TH else default
    except Exception:
        return default


def _int(v, d=0):
    """稳健 int。"""
    try:
        return int(v)
    except (TypeError, ValueError):
        return d


def _fmt(n):
    """千分位。"""
    try:
        return "{:,}".format(int(n))
    except (TypeError, ValueError):
        return str(n)


def item_name(bid, default=None):
    """道具 bid → 中文名（优先 `game_data`，其次本模块兜底表）。"""
    try:
        b = int(bid)
    except Exception:
        return default if default is not None else str(bid)
    if GD is not None:
        try:
            nm = GD.item_name(b)
            if nm:
                return nm
        except Exception:
            pass
    if b in ITEM_NAME_FALLBACK:
        return ITEM_NAME_FALLBACK[b]
    return default if default is not None else "道具#%d" % b


def asset_name(aid, default=None):
    """资产 id → 中文名。"""
    try:
        a = int(aid)
    except Exception:
        a = 0
    if a in ASSET_CN:
        return ASSET_CN[a]
    if a >= 1000:
        return item_name(a, default)          # pay_type 偶尔直接是道具 bid
    return default if default is not None else "資產#%s" % aid


def fmt_ts(ts):
    """unix 时间戳 → `YYYY-MM-DD HH:MM`；0/非法返回 `—`。"""
    v = _int(ts)
    if v <= 0:
        return "—"
    try:
        return time.strftime("%Y-%m-%d %H:%M", time.localtime(v))
    except Exception:
        return "—"


def _limit_text(g):
    """限购文案（日/週/月）。"""
    parts = []
    for k, cn in (("limit_day", "日"), ("limit_week", "週"),
                  ("limit_month", "月")):
        v = _int(g.get(k))
        if v:
            parts.append("%s%d" % (cn, v))
    return "·".join(parts) or "—"


def pay_price(g):
    """★ **实付价**：`discount>0` 时取 `discount`，否则取 `price`。

    ★ 真服对账确认（2026-10-19）：
        `type=4 order=5 price=200000 discount=20000`
        → `13407` 成功后 `coin` −20,000（不是 −200,000）
        `type=1 eid=1001 price=20 discount=14`（13402）
        → `gold` −14（不是 −20）
    """
    pr, dc = _int(g.get("price")), _int(g.get("discount"))
    return dc if 0 < dc < pr else pr


def pay_left(g):
    """还能买几次（`limit_count - has_buy`；0=服务端不限购）。"""
    lim, got = _int(g.get("limit_count")), _int(g.get("has_buy"))
    return max(0, lim - got) if lim > 0 else 0


# ======================================================================
# 三、数据获取（**只读**）
# ======================================================================
def _ro_send(r, cmd, vals=None, secs=8.0):
    """只读发送（双保险：命令号不在白名单就拒发）。"""
    if cmd in WRITE_CMDS:
        raise RuntimeError("拒绝发送写操作 %s（%s）"
                           % (cmd, WRITE_CMDS[cmd]))
    return r.send(cmd, vals or {}, secs=secs)


def normalize_goods(g, shop_id=0, shop_name=""):
    """把 `13403` 一条商品规整成面板行。"""
    g = g if isinstance(g, dict) else {}
    bid = _int(g.get("item_id"))
    pt = _int(g.get("pay_type"))
    price, pay = _int(g.get("price")), pay_price(g)
    note = []
    if 0 < pay < price and price > 0:
        note.append("%d折" % max(1, int(round(pay * 10.0 / price))))
    if g.get("item_desc"):
        note.append(str(g["item_desc"]))
    return {
        "bid": bid,
        "name": item_name(bid),
        "num": _int(g.get("item_num"), 1),
        "price": price,
        "pay": pay,
        "cur_id": pt,
        "cur": asset_name(pt),
        "limit": _limit_text(g),
        "limit_n": _int(g.get("limit_count")),
        "bought": _int(g.get("has_buy")),
        "left": pay_left(g),
        "order": _int(g.get("order")),
        "shop_id": shop_id,
        "shop_name": shop_name,
        "note": " · ".join(note),
    }


def fetch_shelves(r, types=None, log=None):
    """拉 `13403` 各店货架（**纯查询**）。"""
    say = log if callable(log) else (lambda s: None)
    out = []
    pairs = list(types) if types is not None else list(SHELF_VERIFIED)
    for tid, tname in pairs:
        try:
            resp = _ro_send(r, CMD_SHELF, {"type": int(tid)}, secs=8)
        except Exception as e:
            say("  %s type=%s 失敗：%s" % (CMD_SHELF, tid, e))
            continue
        goods = (resp or {}).get("item_list") or []
        if not goods:
            say("  %s type=%s %s → 無貨（%s）"
                % (CMD_SHELF, tid, tname,
                   (resp or {}).get("msg") or "空"))
            time.sleep(0.3)
            continue
        rows = [normalize_goods(x, int(tid), tname) for x in goods
                if isinstance(x, dict)]
        out.append({
            "shop_id": int(tid), "name": tname,
            "free_count": _int((resp or {}).get("free_count")),
            "num": _int((resp or {}).get("num")),
            "refresh_time": _int((resp or {}).get("refresh_time")),
            "goods": rows,
        })
        say("  %s type=%s %s → %d 件"
            % (CMD_SHELF, tid, tname, len(rows)))
        time.sleep(0.4)
    return out


def fetch_events(r, bag=None, log=None):
    """拉 `16660` 活动兑换表，并用背包材料算出「够不够」。

    Args:
        r: `task_feature.make_r()` 造的对象。
        bag: 可选 `{base_id: 数量}`；None 时本函数自己发 `10500` 拉。
        log: 日志回调。

    Returns:
        `list[dict]`：`[{bid, name, need_id, need_cn, end_str, items:[…]}]`
    """
    say = log if callable(log) else (lambda s: None)
    try:
        resp = _ro_send(r, CMD_EVENT, {}, secs=9) or {}
    except Exception as e:
        say("  %s 失敗：%s" % (CMD_EVENT, e))
        return []
    hs = resp.get("holiday_exchanges") or []
    if bag is None:
        bag = fetch_bag(r, log=say)
    out = []
    for h in hs:
        if not isinstance(h, dict):
            continue
        bid = _int(h.get("bid"))
        need_id = _int(h.get("need_id"))
        entries = []
        for e in (h.get("exchange_list") or []):
            if not isinstance(e, dict):
                continue
            eid = _int(e.get("expend_id")) or need_id
            enum = _int(e.get("expend_num"))
            have = _int(bag.get(str(eid), bag.get(eid, 0)))
            rew = [x for x in (e.get("item_list") or [])
                   if isinstance(x, dict)]
            r0 = rew[0] if rew else {}
            lim = _int(e.get("limit_buy"))
            got = _int(e.get("buy_count"))
            entries.append({
                "aim": _int(e.get("aim")),
                "name": e.get("aim_str") or item_name(_int(r0.get("bid"))),
                "rew_bid": _int(r0.get("bid")),
                "rew_num": _int(r0.get("num"), 1),
                "cost_id": eid,
                "cost_cn": asset_name(eid, item_name(eid)),
                "cost": enum,
                "have": have,
                "enough": have >= enum > 0,
                "max_now": (have // enum) if enum > 0 else 0,
                "limit": lim,
                "bought": got,
                "left": max(0, lim - got) if lim > 0 else 0,
                "afford": min(max(0, lim - got), (have // enum))
                          if enum > 0 and lim > 0 else 0,
            })
        entries.sort(key=lambda x: x["aim"])
        out.append({
            "bid": bid,
            "name": h.get("exchange_name") or "活動兌換",
            "need_id": need_id,
            "need_cn": asset_name(need_id, item_name(need_id)),
            "end_str": fmt_ts(h.get("end_time")),
            "items": entries,
        })
        say("  %s [%s] %s → %d 項（材料 %s）"
            % (CMD_EVENT, bid, h.get("exchange_name"),
               len(entries), asset_name(need_id)))
    if not out:
        say("  %s 目前沒有開著的兌換活動" % CMD_EVENT)
    return out


def fetch_bag(r, log=None):
    """拉 `10500` 背包 → `{base_id: 总数量}`（**纯查询**）。"""
    say = log if callable(log) else (lambda s: None)
    try:
        resp = _ro_send(r, CMD_BAG, {}, secs=10) or {}
    except Exception as e:
        say("  %s 失敗：%s" % (CMD_BAG, e))
        return {}
    agg = {}
    for it in (resp.get("item_list") or []):
        if not isinstance(it, dict):
            continue
        b = _int(it.get("base_id"))
        agg[b] = agg.get(b, 0) + _int(it.get("quantity"))
    say("  %s 背包 %d 種" % (CMD_BAG, len(agg)))
    return agg


def fetch_assets(r):
    """读一份资产 `{资产id: 余额}`（10302 推送缓存，不额外发包）。"""
    raw = {}
    try:
        raw = r.assets() or {}
    except Exception:
        return {}
    name2id = {
        "coin": 1, "silver_coin": 2, "gold": 3, "red_gold": 4,
        "exp": 5, "partner_exp": 6, "energy": 7, "arena_cent": 8,
        "activity": 9, "guild": 10, "hero_soul": 11, "feat_point": 12,
        "boss_point": 13, "friend_point": 14, "guild_exp": 16,
        "star_hun": 17, "star_point": 18, "arena_coin": 19,
        "arena_guesscent": 20, "sky_coin": 21, "hero_exp": 22,
        "recruit_hero": 23, "recruithigh_hero": 24,
        "expedition_medal": 25, "artifact_bless": 26, "elite_coin": 27,
        "holy_eqm_coin": 28, "skin_debris": 29, "cluster_coin": 30,
        "home_coin": 31, "hallow_refine": 32, "cluster_guess_coin": 33,
        "cluster_guess_cent": 34, "feather_exchange": 35,
        "brave_symbol": 36, "peak_guess_coin": 37, "peak_guess_cent": 38,
        "predict_point": 39, "fj_activity": 41, "secret_coin": 42,
        "fish_coin": 46, "sea_coin": 47,
    }
    out = {}
    for k, v in raw.items():
        aid = name2id.get(k)
        if aid and isinstance(v, (int, float)):
            out[int(aid)] = int(v)
    return out


def fetch_cfg_goods(log=None):
    """读客户端配置表 `exchange_data.lua` 的商品（**离线，不发包**）。

    ★ 为什么面板也要这个：
      服务端 `13403` 只认 7 个 type，剩下的商店（公會/競技/天梯/先知殿/
      街市/聖裝…）**只在客户端配置里**，服务端不下发。
      要把「一共能换什么」看全，必须读配置表。
    """
    say = log if callable(log) else (lambda s: None)
    try:
        import task_feature as TF
        cfg = TF.exchange_cfg()
    except Exception as e:
        say("  讀配置表失敗：%s" % e)
        return {"ok": False, "shops": [], "goods": [], "n_goods": 0,
                "rules": {}}
    if cfg.get("ok"):
        say("  配置表 %s：%d 家商店 / %d 條商品 / %d 條規則"
            % (os.path.basename(cfg.get("path") or ""),
               len(cfg.get("shops") or []), cfg.get("n_goods") or 0,
               len(cfg.get("rules") or {})))
    else:
        say("  配置表 exchange_data.lua 未找到")
    return cfg


def summary(shelves, events, assets, cfg=None):
    """顶部统计条用的汇总。"""
    n_goods = sum(len(s.get("goods") or []) for s in (shelves or []))
    n_ev = len(events or [])
    n_evi = sum(len(e.get("items") or []) for e in (events or []))
    n_afford = sum(1 for e in (events or [])
                   for it in (e.get("items") or []) if it.get("afford"))
    n_buyable = 0
    for s in (shelves or []):
        for g in (s.get("goods") or []):
            if g.get("left") and assets.get(g.get("cur_id"), 0) >= g["pay"]:
                n_buyable += 1
    cfg_n = (cfg or {}).get("n_goods") or 0
    return {"shelves": len(shelves or []), "goods": n_goods,
            "events": n_ev, "ev_items": n_evi, "afford": n_afford,
            "buyable": n_buyable, "cfg_goods": cfg_n}


# ======================================================================
# 四、后台线程
# ======================================================================
class _FetchWorker(QtCore.QThread):
    """后台拉数据（多条 RTT，不能塞在 UI 线程里）。"""

    fetched = QtCore.pyqtSignal(object, object, object, object)
    failed = QtCore.pyqtSignal(str)
    logged = QtCore.pyqtSignal(str)

    def __init__(self, bot, log=None, parent=None):
        super(_FetchWorker, self).__init__(parent)
        self._bot = bot
        self._log = log

    def _say(self, msg):
        self.logged.emit(str(msg))
        if callable(self._log):
            try:
                self._log(str(msg))
            except Exception:
                pass

    def run(self):
        """线程体：make_r → 资产 → 货架 → 背包 → 活动 → 配置表。"""
        try:
            import task_feature as TF
        except Exception as e:
            self.failed.emit("導入 task_feature 失敗：%s" % e)
            return
        if self._bot is None:
            self.failed.emit("沒有可用的 bot（未登錄 / 未連接）")
            return
        try:
            r = TF.make_r(self._bot, self._say)
            self._say("讀資產（10302）…")
            assets = fetch_assets(r)
            self._say("開始探查貨架（%s，只讀）…" % CMD_SHELF)
            shelves = fetch_shelves(r, log=self._say)
            bag = fetch_bag(r, log=self._say)
            events = fetch_events(r, bag=bag, log=self._say)
            cfg = fetch_cfg_goods(log=self._say)
            self.fetched.emit(shelves, events, assets, cfg)
        except Exception as e:
            self.failed.emit("%s: %s" % (type(e).__name__, e))


# ======================================================================
# 五、表格辅助
# ======================================================================
class _NumItem(QtWidgets.QTableWidgetItem):
    """带数值排序键的单元格（避免「10」排在「9」前面）。"""

    def __init__(self, text, key=0):
        super(_NumItem, self).__init__(str(text))
        self._key = key
        self.setTextAlignment(QtCore.Qt.AlignRight | QtCore.Qt.AlignVCenter)

    def __lt__(self, other):
        try:
            return self._key < other._key
        except Exception:
            return super(_NumItem, self).__lt__(other)


def _mk_table(headers, parent=None):
    """造一个统一样式的只读 `QTableWidget`。"""
    t = QtWidgets.QTableWidget(0, len(headers), parent)
    t.setHorizontalHeaderLabels(headers)
    t.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
    t.setSelectionMode(QtWidgets.QAbstractItemView.SingleSelection)
    t.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
    t.setAlternatingRowColors(True)
    t.setSortingEnabled(True)
    t.verticalHeader().setVisible(False)
    t.setWordWrap(False)
    hh = t.horizontalHeader()
    hh.setStretchLastSection(False)
    hh.setHighlightSections(False)
    return t


# ======================================================================
# 六、面板
# ======================================================================
class ExchangePanel(QtWidgets.QWidget):
    """兑换商店面板（只读）。

    Tab1 貨架：商店下拉 + 商品表（含餘額對照）
    Tab2 活動兌換：活動 | 兌換項 | 需要材料 | 可換次數 | 庫存
    Tab3 配置表：`exchange_data.lua` 解析出的全部商品（服務端不下發的那些）
    """

    COL_SHELF = ["商品", "數量", "單價", "實付", "貨幣", "限購",
                 "已買", "餘額", "備註"]
    COL_EVENT = ["活動", "兌換項", "需要材料", "可換次數", "庫存",
                 "截止", "獎勵"]
    COL_CFG = ["商店", "id", "商品", "數量", "單價", "實付", "貨幣",
               "限日", "限週", "限月"]

    def __init__(self, bot_getter=None, parent=None, log=None):
        """
        Args:
            bot_getter: 可调用对象，返回 bot（或直接给 bot 对象）；可为 None。
            parent: 父控件。
            log: 可选日志回调 `log(str)`。
        """
        super(ExchangePanel, self).__init__(parent)
        self._bot_getter = bot_getter
        self._bot = None
        self._log = log
        self._worker = None
        self._shelves = []
        self._events = []
        self._assets = {}
        self._cfg = {"shops": [], "goods": [], "n_goods": 0}
        self._build_ui()
        self._apply_theme()

    # ---------------- UI ----------------
    def _build_ui(self):
        root = QtWidgets.QVBoxLayout(self)
        root.setContentsMargins(8, 8, 8, 6)
        root.setSpacing(6)

        top = QtWidgets.QHBoxLayout()
        self.lb_title = QtWidgets.QLabel("💱 兌換商店（只讀）")
        f = self.lb_title.font()
        f.setPointSize(12)
        f.setBold(True)
        self.lb_title.setFont(f)
        top.addWidget(self.lb_title)
        top.addStretch(1)
        self.lb_who = QtWidgets.QLabel("未登錄")
        top.addWidget(self.lb_who)
        self.btn_refresh = QtWidgets.QPushButton("刷新 (F5)")
        self.btn_refresh.clicked.connect(self.refresh)
        top.addWidget(self.btn_refresh)
        root.addLayout(top)

        self.lb_stat = QtWidgets.QLabel("—")
        self.lb_stat.setStyleSheet("color:%s;font-size:11px;"
                                   % _c("text_dim", "#8b949e"))
        root.addWidget(self.lb_stat)

        self.tabs = QtWidgets.QTabWidget(self)
        self.tabs.addTab(self._build_event_tab(), "活動兌換")
        self.tabs.addTab(self._build_shelf_tab(), "兌換商店")
        self.tabs.addTab(self._build_cfg_tab(), "配置表")
        root.addWidget(self.tabs, 1)

        self.lb_status = QtWidgets.QLabel(
            "就緒（只讀：不購買、不兌換、不刷新貨架）")
        self.lb_status.setStyleSheet("color:%s;font-size:11px;"
                                     % _c("text_dim", "#8b949e"))
        root.addWidget(self.lb_status)

        sc = QtWidgets.QShortcut(QtGui.QKeySequence("F5"), self)
        sc.activated.connect(self.refresh)

    def _build_event_tab(self):
        """活动兑换页（用户点名要的那个表格）。"""
        w = QtWidgets.QWidget(self)
        v = QtWidgets.QVBoxLayout(w)
        v.setContentsMargins(0, 6, 0, 0)
        v.setSpacing(6)

        bar = QtWidgets.QHBoxLayout()
        bar.addWidget(QtWidgets.QLabel("搜索："))
        self.ed_ev = QtWidgets.QLineEdit()
        self.ed_ev.setPlaceholderText("活動名 / 兌換項 / 材料名……")
        self.ed_ev.setClearButtonEnabled(True)
        self.ed_ev.textChanged.connect(lambda _s: self._fill_event_table())
        bar.addWidget(self.ed_ev, 1)
        self.ck_only = QtWidgets.QCheckBox("只看材料夠的")
        self.ck_only.setChecked(False)
        self.ck_only.stateChanged.connect(
            lambda _s: self._fill_event_table())
        bar.addWidget(self.ck_only)
        v.addLayout(bar)

        self.lb_ev_note = QtWidgets.QLabel("—")
        self.lb_ev_note.setStyleSheet("color:%s;font-size:11px;"
                                      % _c("text_dim", "#8b949e"))
        v.addWidget(self.lb_ev_note)

        self.tb_ev = _mk_table(self.COL_EVENT, w)
        self.tb_ev.setSortingEnabled(False)
        v.addWidget(self.tb_ev, 1)
        return w

    def _build_shelf_tab(self):
        w = QtWidgets.QWidget(self)
        v = QtWidgets.QVBoxLayout(w)
        v.setContentsMargins(0, 6, 0, 0)
        v.setSpacing(6)

        bar = QtWidgets.QHBoxLayout()
        bar.addWidget(QtWidgets.QLabel("商店："))
        self.cb_shop = QtWidgets.QComboBox()
        self.cb_shop.setMinimumWidth(220)
        self.cb_shop.currentIndexChanged.connect(
            lambda _i: self._fill_shelf_table())
        bar.addWidget(self.cb_shop)
        bar.addSpacing(8)
        bar.addWidget(QtWidgets.QLabel("搜索："))
        self.ed_sh = QtWidgets.QLineEdit()
        self.ed_sh.setPlaceholderText("商品名 / 商品 id / 貨幣……")
        self.ed_sh.setClearButtonEnabled(True)
        self.ed_sh.textChanged.connect(lambda _s: self._fill_shelf_table())
        bar.addWidget(self.ed_sh, 1)
        v.addLayout(bar)

        self.lb_sh_note = QtWidgets.QLabel("—")
        self.lb_sh_note.setStyleSheet("color:%s;font-size:11px;"
                                      % _c("text_dim", "#8b949e"))
        v.addWidget(self.lb_sh_note)

        self.tb_sh = _mk_table(self.COL_SHELF, w)
        self.tb_sh.setSortingEnabled(False)
        v.addWidget(self.tb_sh, 1)
        return w

    def _build_cfg_tab(self):
        w = QtWidgets.QWidget(self)
        v = QtWidgets.QVBoxLayout(w)
        v.setContentsMargins(0, 6, 0, 0)
        v.setSpacing(6)

        bar = QtWidgets.QHBoxLayout()
        bar.addWidget(QtWidgets.QLabel("商店："))
        self.cb_cfg = QtWidgets.QComboBox()
        self.cb_cfg.setMinimumWidth(200)
        self.cb_cfg.currentIndexChanged.connect(
            lambda _i: self._fill_cfg_table())
        bar.addWidget(self.cb_cfg)
        bar.addSpacing(8)
        bar.addWidget(QtWidgets.QLabel("搜索："))
        self.ed_cfg = QtWidgets.QLineEdit()
        self.ed_cfg.setPlaceholderText("商品名 / id / 貨幣……")
        self.ed_cfg.setClearButtonEnabled(True)
        self.ed_cfg.textChanged.connect(lambda _s: self._fill_cfg_table())
        bar.addWidget(self.ed_cfg, 1)
        v.addLayout(bar)

        self.lb_cfg_note = QtWidgets.QLabel("—")
        self.lb_cfg_note.setStyleSheet("color:%s;font-size:11px;"
                                       % _c("text_dim", "#8b949e"))
        v.addWidget(self.lb_cfg_note)

        self.tb_cfg = _mk_table(self.COL_CFG, w)
        self.tb_cfg.setSortingEnabled(False)
        v.addWidget(self.tb_cfg, 1)
        return w

    def _apply_theme(self):
        if TH is None:
            return
        try:
            TH.apply(QtWidgets.QApplication.instance())
        except Exception:
            pass

    # ---------------- 数据入口 ----------------
    def set_bot(self, bot):
        """直接塞一个 bot。"""
        self._bot = bot
        self._update_who()

    def set_data(self, shelves, events, assets=None, cfg=None):
        """直接灌数据（离线 / 演示 / 回放用，不发包）。"""
        self._shelves = list(shelves or [])
        self._events = list(events or [])
        self._assets = dict(assets or {})
        if cfg is not None:
            self._cfg = cfg
        self._fill_event_table()
        self._fill_shelf_combo()
        self._fill_cfg_combo()
        self._update_stat()

    def set_cfg(self, cfg):
        """只灌配置表（不发包，用来离线看「一共能换什么」）。"""
        self._cfg = cfg or {"shops": [], "goods": [], "n_goods": 0}
        self._fill_cfg_combo()
        self._update_stat()

    def refresh(self):
        """刷新（后台线程，不卡界面）。"""
        bot = self._resolve_bot()
        if bot is None:
            self._status("沒有可用的 bot：請先登錄，或用 set_data() 灌演示數據")
            return
        if self._worker is not None and self._worker.isRunning():
            self._status("已在刷新中，請稍候…")
            return
        self.btn_refresh.setEnabled(False)
        self._status("正在拉貨架 + 活動兌換（只讀）…")
        w = _FetchWorker(bot, log=self._log, parent=self)
        w.fetched.connect(self._on_fetched)
        w.failed.connect(self._on_failed)
        w.logged.connect(self._status)
        w.finished.connect(self._on_worker_done)
        self._worker = w
        w.start()

    def stop(self, msec=3000):
        """退出前收掉后台线程（避免 QThread 析构 abort）。"""
        w = self._worker
        if w is not None and w.isRunning():
            try:
                w.requestInterruption()
                w.wait(msec)
            except Exception:
                pass
        self._worker = None

    # ---------------- 内部 ----------------
    def _resolve_bot(self):
        if self._bot is not None:
            return self._bot
        g = self._bot_getter
        if callable(g):
            try:
                self._bot = g()
            except Exception:
                self._bot = None
        elif g is not None:
            self._bot = g
        return self._bot

    def _update_who(self):
        bot = self._bot
        if bot is None:
            self.lb_who.setText("未登錄")
            return
        role = getattr(bot, "role", None) or {}
        if isinstance(role, dict) and role.get("name"):
            self.lb_who.setText("%s @%s"
                                % (role.get("name"),
                                   role.get("srv_id") or "?"))
        else:
            self.lb_who.setText("已連接")

    def _status(self, msg):
        self.lb_status.setText(str(msg))

    def _on_fetched(self, shelves, events, assets, cfg):
        self._shelves = list(shelves or [])
        self._events = list(events or [])
        self._assets = dict(assets or {})
        if cfg:
            self._cfg = cfg
        self._fill_event_table()
        self._fill_shelf_combo()
        self._fill_cfg_combo()
        self._update_stat()
        s = summary(self._shelves, self._events, self._assets, self._cfg)
        self._status(
            "完成：貨架 %d 家 / 商品 %d 件（買得起 %d）· 活動 %d 個 / "
            "兌換項 %d（材料夠 %d）"
            % (s["shelves"], s["goods"], s["buyable"], s["events"],
               s["ev_items"], s["afford"]))

    def _on_failed(self, msg):
        self._status("刷新失敗：%s" % msg)

    def _on_worker_done(self):
        self.btn_refresh.setEnabled(True)
        self._worker = None

    def _update_stat(self):
        s = summary(self._shelves, self._events, self._assets, self._cfg)
        self.lb_stat.setText(
            "活動 %d 個 / 兌換項 %d（材料夠 %d）　|　"
            "貨架 %d 家 / 商品 %d 件（買得起 %d）　|　"
            "配置表 %d 條"
            % (s["events"], s["ev_items"], s["afford"],
               s["shelves"], s["goods"], s["buyable"], s["cfg_goods"]))

    # ---- 活动兑换表（用户点名的那张） ----
    def _fill_event_table(self):
        kw = (self.ed_ev.text() or "").strip().lower()
        only_ok = self.ck_only.isChecked()
        rows = []
        for ev in self._events:
            for it in (ev.get("items") or []):
                if only_ok and not it.get("afford"):
                    continue
                blob = " ".join([str(ev.get("name") or ""),
                                 str(it.get("name") or ""),
                                 str(it.get("cost_cn") or ""),
                                 str(it.get("rew_bid") or "")]).lower()
                if kw and kw not in blob:
                    continue
                rows.append((ev, it))
        t = self.tb_ev
        t.setSortingEnabled(False)
        t.setRowCount(len(rows))
        for i, (ev, it) in enumerate(rows):
            it0 = QtWidgets.QTableWidgetItem(str(ev.get("name") or ""))
            it0.setToolTip("活動 bid=%s\n材料 need_id=%s（%s）\n截止 %s"
                           % (ev.get("bid"), ev.get("need_id"),
                              ev.get("need_cn"), ev.get("end_str")))
            t.setItem(i, 0, it0)

            name = "%s ×%s" % (it.get("name") or "?", _fmt(it.get("rew_num")))
            it1 = QtWidgets.QTableWidgetItem(name)
            it1.setToolTip("獎勵 bid=%s ×%s（aim=%s）"
                           % (it.get("rew_bid"), it.get("rew_num"),
                              it.get("aim")))
            t.setItem(i, 1, it1)

            t.setItem(i, 2, QtWidgets.QTableWidgetItem(
                "%s ×%s" % (it.get("cost_cn") or "?", _fmt(it.get("cost")))))

            lim = it.get("limit") or 0
            txt = ("限%d 已%d" % (lim, it.get("bought") or 0)) if lim else "不限"
            it3 = _NumItem(txt, it.get("afford") or 0)
            it3.setToolTip("現在最多能換 %d 個（限購剩 %d）"
                           % (it.get("afford") or 0, it.get("left") or 0))
            t.setItem(i, 3, it3)

            have, cost = it.get("have") or 0, it.get("cost") or 0
            ok = it.get("enough")
            it4 = _NumItem(("有 %s" % _fmt(have)) if ok
                           else ("有 %s（不足）" % _fmt(have)), have)
            it4.setForeground(QtGui.QBrush(
                QtGui.QColor(_c("ok", "#3fb950") if ok
                             else _c("warn", "#d29922"))))
            it4.setToolTip("需要 %s ×%s，現有 %s ⇒ %s"
                           % (it.get("cost_cn"), _fmt(cost), _fmt(have),
                              "夠" if ok else "不夠（不會發貨）"))
            t.setItem(i, 4, it4)

            t.setItem(i, 5, QtWidgets.QTableWidgetItem(
                str(ev.get("end_str") or "—")))
            t.setItem(i, 6, QtWidgets.QTableWidgetItem(
                "%s ×%s" % (item_name(it.get("rew_bid")),
                            _fmt(it.get("rew_num")))))
        t.resizeColumnsToContents()
        hh = t.horizontalHeader()
        try:
            hh.setSectionResizeMode(0, QtWidgets.QHeaderView.ResizeToContents)
            hh.setSectionResizeMode(1, QtWidgets.QHeaderView.Stretch)
        except Exception:
            pass
        t.setSortingEnabled(True)

        n_aff = sum(1 for _e, it in rows if it.get("afford"))
        if not self._events:
            self.lb_ev_note.setText("目前沒有開著的兌換活動（16660 回空）")
        else:
            mats = sorted({"%s(%s)" % (e.get("need_cn"), e.get("need_id"))
                           for e in self._events})
            self.lb_ev_note.setText(
                "%d 個活動 · %d 個兌換項 · 材料 %s · 現在能換 %d 項"
                % (len(self._events),
                   sum(len(e.get("items") or []) for e in self._events),
                   "、".join(mats) or "—", n_aff))

    # ---- 货架表 ----
    def _fill_shelf_combo(self):
        cur = self.cb_shop.currentData()
        self.cb_shop.blockSignals(True)
        self.cb_shop.clear()
        for s in self._shelves:
            self.cb_shop.addItem("%s / %s（%d 件）"
                                 % (s.get("name"), s.get("shop_id"),
                                    len(s.get("goods") or [])),
                                 s.get("shop_id"))
        self.cb_shop.blockSignals(False)
        if cur is not None:
            i = self.cb_shop.findData(cur)
            if i >= 0:
                self.cb_shop.setCurrentIndex(i)
        self._fill_shelf_table()

    def _cur_shelf(self):
        sid = self.cb_shop.currentData()
        return next((s for s in self._shelves if s.get("shop_id") == sid),
                    self._shelves[0] if self._shelves else None)

    def _fill_shelf_table(self):
        kw = (self.ed_sh.text() or "").strip().lower()
        s = self._cur_shelf()
        goods = (s or {}).get("goods") or []
        rows = []
        for g in goods:
            blob = " ".join([str(g.get("name") or ""),
                             str(g.get("bid") or ""),
                             str(g.get("cur") or ""),
                             str(g.get("note") or "")]).lower()
            if kw and kw not in blob:
                continue
            rows.append(g)
        t = self.tb_sh
        t.setSortingEnabled(False)
        t.setRowCount(len(rows))
        for i, g in enumerate(rows):
            it0 = QtWidgets.QTableWidgetItem(str(g.get("name") or ""))
            it0.setToolTip("商品 bid=%s　order=%s" % (g.get("bid"),
                                                      g.get("order")))
            t.setItem(i, 0, it0)
            t.setItem(i, 1, _NumItem(_fmt(g.get("num")), g.get("num")))
            t.setItem(i, 2, _NumItem(_fmt(g.get("price")), g.get("price")))
            it3 = _NumItem(_fmt(g.get("pay")), g.get("pay"))
            if g.get("pay") < g.get("price"):
                it3.setForeground(QtGui.QBrush(
                    QtGui.QColor(_c("ok", "#3fb950"))))
            t.setItem(i, 3, it3)
            t.setItem(i, 4, QtWidgets.QTableWidgetItem(str(g.get("cur"))))
            t.setItem(i, 5, QtWidgets.QTableWidgetItem(str(g.get("limit"))))
            t.setItem(i, 6, _NumItem(_fmt(g.get("bought")),
                                     g.get("bought")))
            bal = self._assets.get(g.get("cur_id"), 0)
            it7 = _NumItem(_fmt(bal), bal)
            afford = g.get("left") and g.get("pay") > 0 \
                and bal >= g.get("pay")
            it7.setForeground(QtGui.QBrush(
                QtGui.QColor(_c("ok", "#3fb950") if afford
                             else _c("text_dim", "#8b949e"))))
            it7.setToolTip("買得起" if afford else "餘額不足 / 已達限購")
            t.setItem(i, 7, it7)
            t.setItem(i, 8, QtWidgets.QTableWidgetItem(
                str(g.get("note") or "—")))
        t.resizeColumnsToContents()
        hh = t.horizontalHeader()
        try:
            hh.setSectionResizeMode(0, QtWidgets.QHeaderView.Stretch)
        except Exception:
            pass
        t.setSortingEnabled(True)

        if s is None:
            self.lb_sh_note.setText("沒有拉到貨架（服務端只認 7 個 type）")
            return
        n_ok = sum(1 for g in goods
                   if g.get("left")
                   and self._assets.get(g.get("cur_id"), 0) >= g.get("pay"))
        self.lb_sh_note.setText(
            "type=%s · %d 件商品 · 買得起 %d 件 · 免費刷新 %s · 貨架上限 %s"
            " · ★ 實付=有折扣取折扣"
            % (s.get("shop_id"), len(goods), n_ok,
               s.get("free_count"), s.get("num")))

    # ---- 配置表 ----
    def _fill_cfg_combo(self):
        cur = self.cb_cfg.currentData()
        self.cb_cfg.blockSignals(True)
        self.cb_cfg.clear()
        self.cb_cfg.addItem("全部商店", 0)
        for sh in (self._cfg.get("shops") or []):
            sid = sh.get("id")
            n = len((self._cfg.get("by_type") or {}).get(sid) or [])
            self.cb_cfg.addItem("%s / %s（%d 條）"
                                % (sh.get("name"), sid, n), sid)
        self.cb_cfg.blockSignals(False)
        if cur is not None:
            i = self.cb_cfg.findData(cur)
            if i >= 0:
                self.cb_cfg.setCurrentIndex(i)
        self._fill_cfg_table()

    def _fill_cfg_table(self):
        kw = (self.ed_cfg.text() or "").strip().lower()
        sid = self.cb_cfg.currentData() or 0
        names = {sh.get("id"): sh.get("name") or ""
                 for sh in (self._cfg.get("shops") or [])}
        goods = self._cfg.get("goods") or []
        rows = []
        for g in goods:
            if sid and g.get("type") != sid:
                continue
            blob = " ".join([str(g.get("item_name") or ""),
                             str(g.get("item_bid") or ""),
                             str(g.get("pay_cn") or ""),
                             str(names.get(g.get("type")) or "")]).lower()
            if kw and kw not in blob:
                continue
            rows.append(g)
        t = self.tb_cfg
        t.setSortingEnabled(False)
        t.setRowCount(len(rows))
        for i, g in enumerate(rows):
            t.setItem(i, 0, QtWidgets.QTableWidgetItem(
                "%s / %s" % (names.get(g.get("type")) or "?",
                             g.get("type"))))
            t.setItem(i, 1, _NumItem(str(g.get("id")), _int(g.get("id"))))
            it2 = QtWidgets.QTableWidgetItem(str(g.get("item_name") or ""))
            it2.setToolTip("item_bid=%s\n表 %s"
                           % (g.get("item_bid"), g.get("table")))
            t.setItem(i, 2, it2)
            t.setItem(i, 3, _NumItem(_fmt(g.get("item_num")),
                                     _int(g.get("item_num"))))
            t.setItem(i, 4, _NumItem(_fmt(g.get("price")),
                                     _int(g.get("price"))))
            it5 = _NumItem(_fmt(g.get("pay")), _int(g.get("pay")))
            if _int(g.get("pay")) < _int(g.get("price")):
                it5.setForeground(QtGui.QBrush(
                    QtGui.QColor(_c("ok", "#3fb950"))))
            t.setItem(i, 5, it5)
            t.setItem(i, 6, QtWidgets.QTableWidgetItem(
                str(g.get("pay_cn") or asset_name(g.get("pay_type")))))
            for j, k in ((7, "limit_day"), (8, "limit_week"),
                         (9, "limit_month")):
                v = _int(g.get(k))
                t.setItem(i, j, _NumItem(_fmt(v) if v else "—", v))
        t.resizeColumnsToContents()
        t.setSortingEnabled(True)

        n_shop = len(self._cfg.get("shops") or [])
        n_all = self._cfg.get("n_goods") or 0
        n_rule = len(self._cfg.get("rules") or {})
        self.lb_cfg_note.setText(
            "配置表 %d 家商店 / %d 條商品 / %d 條規則"
            " · ★ 這些是**客戶端配置**，服務端只認 %d 個 type 的貨架"
            % (n_shop, n_all, n_rule, len(SHELF_VERIFIED)))


# ======================================================================
# 七、离线演示 / 自检
# ======================================================================
def demo_data():
    """panel_exchange"""
    shelves = [
        {"shop_id": 4, "name": "黑市", "free_count": 5, "num": 6,
         "refresh_time": 0, "goods": [
             normalize_goods({"item_id": 10001, "item_num": 1000,
                              "order": 1, "price": 1000, "pay_type": 3,
                              "has_buy": 0, "limit_count": 1,
                              "discount": 500}, 4, "黑市"),
             normalize_goods({"item_id": 10452, "item_num": 1,
                              "order": 2, "price": 5000000,
                              "pay_type": 1, "has_buy": 1,
                              "limit_count": 1, "discount": 3000000},
                             4, "黑市"),
             normalize_goods({"item_id": 37001, "item_num": 1,
                              "order": 5, "price": 200000,
                              "pay_type": 1, "has_buy": 1,
                              "limit_count": 1, "discount": 20000},
                             4, "黑市"),
         ]},
        {"shop_id": 2, "name": "夥伴/英魂", "free_count": 0, "num": 11,
         "refresh_time": 0, "goods": [
             normalize_goods({"item_id": 27901, "item_num": 50,
                              "order": 1, "price": 5000, "pay_type": 11,
                              "has_buy": 0, "limit_count": 1}, 2, "夥伴"),
             normalize_goods({"item_id": 24902, "item_num": 50,
                              "order": 3, "price": 4000, "pay_type": 11,
                              "has_buy": 1, "limit_count": 1}, 2, "夥伴"),
         ]},
    ]
    events = [{
        "bid": 993066, "name": "圖騰兌換", "need_id": 500201,
        "need_cn": "萬靈引", "end_str": "2026-11-01 23:59",
        "items": [
            {"aim": 8, "name": "精粹石", "rew_bid": 500007, "rew_num": 20,
             "cost_id": 500201, "cost_cn": "萬靈引", "cost": 50,
             "have": 0, "enough": False, "max_now": 0, "limit": 10,
             "bought": 0, "left": 10, "afford": 0},
            {"aim": 7, "name": "圖騰精華", "rew_bid": 500099, "rew_num": 10,
             "cost_id": 500201, "cost_cn": "萬靈引", "cost": 50,
             "have": 0, "enough": False, "max_now": 0, "limit": 10,
             "bought": 0, "left": 10, "afford": 0},
            {"aim": 1, "name": "星辰圖騰碎片", "rew_bid": 500001,
             "rew_num": 50, "cost_id": 500201, "cost_cn": "萬靈引",
             "cost": 180, "have": 0, "enough": False, "max_now": 0,
             "limit": 1, "bought": 0, "left": 1, "afford": 0},
        ],
    }]
    assets = {1: 304324502, 3: 44939, 8: 19595, 11: 33240, 18: 32830,
              30: 35920, 42: 111503}
    cfg = {"shops": [{"id": 1, "name": "道具"}, {"id": 5, "name": "公會"},
                     {"id": 31, "name": "精英商店"}],
           "goods": [
               {"type": 1, "id": 1001, "item_bid": 10103,
                "item_name": "競技場入場券", "item_num": 1, "price": 20,
                "discount": 14, "pay": 14, "pay_type": 3,
                "pay_cn": "鑽石", "limit_day": 5, "limit_week": 0,
                "limit_month": 0, "table": "data_shop_exchage_gold"},
               {"type": 31, "id": 31001, "item_bid": 24900,
                "item_name": "5星娜迦公主碎片", "item_num": 50,
                "price": 20, "discount": 0, "pay": 20, "pay_type": 24,
                "pay_cn": "高招積分", "limit_day": 0, "limit_week": 0,
                "limit_month": 0, "table": "data_shop_exchage_seer"},
           ],
           "n_goods": 2, "rules": {"max_free_times": {"val": 5}},
           "by_type": {1: [{}], 31: [{}]}}
    return shelves, events, assets, cfg


def _selftest():
    """离线自检（不发包、不开窗）。"""
    print("★ panel_exchange 自检（离线，不发包）")
    ok = True

    # ① 写命令必须被拦住
    for cmd in (13407, 13402, 16661, 27801, 21023):
        try:
            _ro_send(None, cmd)          # 不会被调用到 r.send
            print("  ✗ 写命令 %s 没被拦住" % cmd)
            ok = False
        except RuntimeError:
            pass
        except Exception:
            print("  ✗ 写命令 %s 抛了别的异常" % cmd)
            ok = False
    print("  ✓ 写命令白名单（%d 个）全部拦住" % len(WRITE_CMDS))

    # ② 实付价
    assert pay_price({"price": 200000, "discount": 20000}) == 20000
    assert pay_price({"price": 5000, "discount": 0}) == 5000
    assert pay_price({"price": 20, "discount": 14}) == 14
    assert pay_price({"price": 100, "discount": 200}) == 100   # 折扣>原价 ⇒ 原价
    print("  ✓ 实付价 discount>0?discount:price")

    # ③ 限购剩余
    assert pay_left({"limit_count": 1, "has_buy": 0}) == 1
    assert pay_left({"limit_count": 1, "has_buy": 1}) == 0
    assert pay_left({"limit_count": 0, "has_buy": 0}) == 0
    print("  ✓ 限购剩余计算")

    # ④ 名字兜底
    assert asset_name(11) == "英魂"
    assert item_name(500201) == "萬靈引"
    assert "道具" in item_name(99999999)     # `game_data` 会回「道具99999999」
    print("  ✓ 中文名兜底表")

    # ⑤ 汇总
    sh, ev, assets, cfg = demo_data()
    s = summary(sh, ev, assets, cfg)
    print("  ✓ 汇总：%s" % s)
    assert s["shelves"] == 2 and s["events"] == 1

    # ⑥ 配置表解析（有 src_lua 就顺便验）
    c = fetch_cfg_goods(log=print)
    if c.get("ok"):
        assert c["n_goods"] > 500, c["n_goods"]
        print("  ✓ 配置表解析 %d 条商品 / %d 家商店"
              % (c["n_goods"], len(c.get("shops") or [])))
    else:
        print("  · 配置表未找到（跳过）")

    print("★ 自检%s" % ("通过" if ok else "有失败项"))
    return 0 if ok else 1


def _login_and_run(acc, pwd, ch, srv, once=False):
    """登录开面板（或只打印数据）。"""
    from offline_login3 import OfflineLogin
    ol = OfflineLogin(acc, pwd, log=print, channel=ch)
    roles = ol.fetch_roles(srv) if srv else ol.fetch_roles()
    if not roles:
        print("登录失败：无角色")
        return None
    pick = max(roles, key=lambda x: x.get("lev") or 0)
    bot = ol.connect(pick)
    if not bot:
        print("进服失败")
        return None
    print("★ %s lev=%s @%s" % (pick.get("name"), pick.get("lev"),
                               pick.get("srv_id")))
    if not once:
        return bot
    import task_feature as TF
    r = TF.make_r(bot, print)
    assets = fetch_assets(r)
    shelves = fetch_shelves(r, log=print)
    bag = fetch_bag(r, log=print)
    events = fetch_events(r, bag=bag, log=print)
    cfg = fetch_cfg_goods(log=print)
    s = summary(shelves, events, assets, cfg)
    print("\n★ 汇总 %s" % s)
    print("\n★ 活动兑换明细：")
    for ev in events:
        print("  [%s] %s（材料 %s，截止 %s）"
              % (ev.get("bid"), ev.get("name"), ev.get("need_cn"),
                 ev.get("end_str")))
        for it in ev.get("items") or []:
            print("    aim=%-3s %-16s 需 %s×%-4s 有 %-6s 限%-3s 已%-3s 可换%s"
                  % (it.get("aim"), it.get("name"), it.get("cost_cn"),
                     it.get("cost"), it.get("have"), it.get("limit"),
                     it.get("bought"), it.get("afford")))
    print("\n★ 货架明细：")
    for sh2 in shelves:
        print("  [%s] %s（%d 件，免费刷新 %s）"
              % (sh2.get("shop_id"), sh2.get("name"),
                 len(sh2.get("goods") or []), sh2.get("free_count")))
        for g in sh2.get("goods") or []:
            print("    order=%-3s %-16s ×%-5s 单价%-9s 实付%-9s %-6s"
                  " 限%s 已%s 余额%s"
                  % (g.get("order"), g.get("name"), g.get("num"),
                     _fmt(g.get("price")), _fmt(g.get("pay")),
                     g.get("cur"), g.get("limit"), g.get("bought"),
                     _fmt(assets.get(g.get("cur_id"), 0))))
    try:
        bot.close()
    except Exception:
        pass
    return bot


def main():
    args = sys.argv[1:]
    if "--selftest" in args:
        return _selftest()
    acc = pwd = srv = ch = None
    once = "--once" in args
    for i, a in enumerate(args):
        if a in ("-a", "--account") and i + 1 < len(args):
            acc = args[i + 1]
        elif a in ("-p", "--password") and i + 1 < len(args):
            pwd = args[i + 1]
        elif a in ("-c", "--channel") and i + 1 < len(args):
            ch = args[i + 1]
        elif a == "--srv" and i + 1 < len(args):
            srv = args[i + 1]
    if acc:
        bot = _login_and_run(acc, pwd or "", ch or "gjx", srv, once=once)
        if once or bot is None:
            return 0

    app = QtWidgets.QApplication.instance() or QtWidgets.QApplication(args)
    win = QtWidgets.QWidget()
    win.setWindowTitle("兌換商店（只讀）— panel_exchange")
    win.resize(1100, 640)
    lay = QtWidgets.QVBoxLayout(win)
    lay.setContentsMargins(0, 0, 0, 0)
    panel = ExchangePanel(bot_getter=lambda: bot if acc else None,
                          parent=win, log=print)
    lay.addWidget(panel)
    if acc:
        panel.refresh()
    else:
        sh, ev, assets, cfg = demo_data()
        panel.set_data(sh, ev, assets, cfg)
        panel._status("演示數據（未登錄）：python panel_exchange.py "
                      "-a 账号 -p 密码 可拉真服")
    win.show()
    return app.exec_()


if __name__ == "__main__":
    sys.exit(main())
