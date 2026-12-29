#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★★ 周活動面板 —— 把「按周/按双周/按赛季刷新」的活动打包成一个界面。

## 用户要求（原话）
> 「这种周活动打包到周活动 gui 里面」

## 为什么需要单独一个面板
日常（每天刷新）已经有「★ 操作台」覆盖。但下面这些**不是每天刷**，
混在日常里会「今天点了没反应」或「今天不该点」：

| 刷新周期 | 任务 | 说明 |
|---|---|---|
| **每周** | `act_weekly` | 每周活动（周任务） |
| **每周** | `reset_weekly` | 每周重置项 |
| **每2天** | `reset_2day` | 每 2 天重置 |
| **每3天** | `reset_3day` | 每 3 天重置 |
| **每14天** | `reset_biweekly` | ★ 双周（14 天） |
| **赛季** | `reset_season` | 赛季重置 |

以及「周期性但按活动期开」的：
```
battlepass     战令一键领
eliteclaim     精英赛领奖
festival       ★ 盛典活動
festivalclaim  ★ 活動總領獎
actclaim       活动未领奖励
starup         升星计划
orderact       新订单活动
trial          试炼之境
primus         名人堂
guildbox       公会战/副本/航海
guildsecret    公會秘境
heaven         天界副本
yanfu          阎浮宝树
lucky          幸运转盘
7day           七天登录
yueka          月卡奖励
7goal          七日目标
7goallev       七日等级奖励
vipgift        特权礼包
fund           基金奖励
ts             专属升星免费奖励
gemrealm       宝石秘境
totem          萬靈圖譜（圖騰抽卡）
wish           星神降臨（星願召喚抽卡）
stargodup      星神降临（升级星神）
```

## 面板结构
```
┌─ 周活動 ────────────────────────────────────────────────────┐
│ 账号 [下拉] 密码 [   ] [登录]         [★ 全部跑] [停止]     │
├─ 筛选：[全部分组▼] [搜索]  周期：[全部▼] ──────────────────┤
├────────────────────────────────────────────────────────────┤
│ 按周期分组的卡片网格：                                      │
│  ┌ 每周 ──────┐ ┌ 每2天 ────┐ ┌ 每14天 ───┐ ┌ 赛季 ────┐ │
│  │每周活动 [跑]│ │每2天重置[跑]│ │双周重置[跑]│ │赛季重置[跑]│ │
│  └────────────┘ └───────────┘ └───────────┘ └──────────┘ │
│  ┌ 活动期 ────────────────────────────────────────────────┐ │
│  │ 战令 精英赛 盛典 活动总领奖 升星 新订单 试炼 神殿 ...  │ │
│  └───────────────────────────────────────────────────────┘ │
├─ 实时日志 ──────────────────────────────────────────────────┤
└────────────────────────────────────────────────────────────┘
```

## 实测坑（写进代码，防遗忘）
1. **`act_weekly` 不是每天能跑** —— 周任务只在周一 0 点刷新，周内重复跑会「已领」
2. **`reset_weekly` 是「重置项」，不是「领奖」** —— 它做的是刷新商店/重置副本次数
3. **`festival` 和 `festivalclaim` 不同**：
   - `festival` = 盛典活动本体（`24810` 查 / `24812` 领）
   - `festivalclaim` = 全部活动总领（遍历 `16601` 列表）
4. **`battlepass` 战令要按 `lev` 逐档领**，不是一次全领
"""
import os
import sys
import time

sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)

try:
    from paths import APP_DIR as HERE
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)

from PyQt5 import QtCore, QtGui, QtWidgets

try:
    from theme import C
except Exception:
    C = {"bg": "#1e1e1e", "text": "#dddddd", "text_dim": "#aaaaaa",
         "text_mute": "#777777", "card": "#2a2a2a", "accent": "#4a9eff",
         "ok": "#4caf50", "warn": "#ff9800", "err": "#f44336"}


def _headless():
    try:
        return QtGui.QGuiApplication.platformName() in ("offscreen", "minimal")
    except Exception:
        return True


# ======================================================================
# 一、周活动清单（分组 + 周期）
# ======================================================================
#
# `period` 用于 GUI 筛选和排序：
#   daily=每天（不放这里）  weekly=每周  2day/3day/biweekly/season
#   event=活动期开（不确定具体周期）
WEEKLY_SPECS = [
    # ---- 重置类（周期明确）----
    {"key": "reset_weekly", "name": "每周重置", "period": "weekly",
     "desc": "周一 0 点刷新的重置项（商店/副本次数）"},
    {"key": "act_weekly", "name": "每周活动", "period": "weekly",
     "desc": "周任务（周一 0 点刷新，周内重复跑会「已领」）"},
    {"key": "reset_2day", "name": "每2天重置", "period": "2day",
     "desc": "按当前周期执行星際開拓、隕落迷宮，已完成不重新开局"},
    {"key": "reset_3day", "name": "每3天重置", "period": "3day",
     "desc": "每 3 天刷新"},
    {"key": "reset_biweekly", "name": "★ 每14天重置", "period": "biweekly",
     "desc": "双周（14 天）刷新"},
    {"key": "reset_season", "name": "赛季重置", "period": "season",
     "desc": "赛季刷新"},

    # ---- 活动期开（按活动剩余时间）----
    # ---- 限時世界 Boss（假面舞會等，每周輪換）----
    #   ★★ 2026-10-22 用户要求：「去適配一下假面舞會這個周活動，
    #   寫一個框架出來，以後有類似這種限時世界boos挑戰的都用這個框架」
    {"key": "valentine", "name": "假面舞會", "period": "weekly",
     "desc": "活动开放时使用现有次数和专属阵容，核对真实结算与奖励到账；默认不购买"},
    {"key": "bossrealm", "name": "BOSS秘境", "period": "weekly",
     "desc": "现有次数挑战，核对结算并领取已击败领主奖励\n"
             "3 秘境按星期開，每天 2 次"},
    {"key": "guildboss", "name": "公會Boss", "period": "weekly",
     "desc": "限時世界 Boss 同框架（21300~21317）\n"
             "全公會共享血量，每天 2 次免谹 + 連發掃蕩"},
    {"key": "yanfu", "name": "閻浮寶樹", "period": "weekly",
     "desc": "限時活動（29604/29601）"},

    {"key": "festival", "name": "盛典活躍挑戰", "period": "event",
     "desc": "领取当前活动已完成的免费任务奖励，并复查已领状态"},
    {"key": "festivalclaim", "name": "★ 活動總領獎", "period": "event",
     "desc": "按设置领取已达成的活动奖励；不购买，结果不明不重发"},
    {"key": "battlepass", "name": "战令一键领", "period": "event",
     "desc": "按 lev 逐档领（不是一次全领）"},
    {"key": "eliteclaim", "name": "精英赛领奖", "period": "event",
     "desc": "精英赛 24900~24955"},
    {"key": "actclaim", "name": "活动未领奖励", "period": "event",
     "desc": "扫所有活动的未领项"},
    {"key": "starup", "name": "升星计划", "period": "event",
     "desc": "专属升星"},
    {"key": "orderact", "name": "英靈戰令", "period": "event",
     "desc": "领取已达标的等级奖励"},
    {"key": "trial", "name": "试炼之境", "period": "event",
     "desc": "试炼之境（星际开拓是同模块）"},
    {"key": "primus", "name": "名人堂", "period": "event",
     "desc": "20700"},
    {"key": "guildbox", "name": "公会战/副本/航海", "period": "event",
     "desc": "公会系列（周三/周六开战）"},
    {"key": "guildsecret", "name": "公會秘境", "period": "event",
     "desc": "26800"},
    {"key": "heaven", "name": "天界副本", "period": "event",
     "desc": "25200 同遺跡探索"},
    {"key": "yanfu", "name": "閻浮寶樹", "period": "event",
     "desc": "29604 列表 / 29601 升级"},
    {"key": "lucky", "name": "幸运转盘", "period": "event",
     "desc": "转盘抽奖"},
    {"key": "7day", "name": "七天登录", "period": "event",
     "desc": "7 天签到"},
    {"key": "yueka", "name": "月卡奖励", "period": "event",
     "desc": "月卡每日领"},
    {"key": "7goal", "name": "征戰日誌/魔盒秘密任務", "period": "event",
     "desc": "只领已完成任务，逐项重新查询确认；不代做任务"},
    {"key": "7goallev", "name": "征戰日誌/魔盒秘密等級獎勵", "period": "event",
     "desc": "按当前周期与等级领取未领档位；不重复领取"},
    {"key": "vipgift", "name": "特权礼包", "period": "event",
     "desc": "VIP 礼包"},
    {"key": "fund", "name": "基金奖励", "period": "event",
     "desc": "基金"},
    {"key": "ts", "name": "专属升星免费奖励", "period": "event",
     "desc": "免费升星"},

    # ---- 抽卡/养成（按活动期）----
    {"key": "totem", "name": "萬靈圖譜（圖騰）", "period": "event",
     "desc": "29352 group_id=10 type1=2 type2=2（十连 2700 钻，每天 1 次）"},
    {"key": "wish", "name": "星神降臨（星願召喚）", "period": "event",
     "desc": "29702 type1=2 type2=2（十连 1500 钻）★ 这是卡池不是升级"},
    {"key": "stargodup", "name": "星神殿", "period": "event",
     "desc": "30902 空 body（材料：辉光星石 206100100）"},
    {"key": "gemrealm", "name": "宝石秘境", "period": "event",
     "desc": "30703 占坑（★ 90014 不是它，是公会捐献）"},
]

PERIOD_NAME = {
    "weekly": "每周",
    "2day": "每2天",
    "3day": "每3天",
    "biweekly": "每14天",
    "season": "赛季",
    "event": "活动期",
}
PERIOD_ORDER = ["weekly", "2day", "3day", "biweekly", "season", "event"]


# ======================================================================
# 二、FlowLayout（卡片自适应换行）
# ======================================================================

class FlowLayout(QtWidgets.QLayout):
    """Qt 官方 flowlayout 简化版。"""

    def __init__(self, parent=None, margin=0, hgap=8, vgap=8):
        super().__init__(parent)
        self._items = []
        self._hgap = hgap
        self._vgap = vgap
        if parent is not None:
            self.setContentsMargins(margin, margin, margin, margin)

    def addItem(self, item):
        self._items.append(item)

    def count(self):
        return len(self._items)

    def itemAt(self, i):
        return self._items[i] if 0 <= i < len(self._items) else None

    def takeAt(self, i):
        return self._items.pop(i) if 0 <= i < len(self._items) else None

    def expandingDirections(self):
        return QtCore.Qt.Orientations(QtCore.Qt.Orientation(0))

    def hasHeightForWidth(self):
        return True

    def heightForWidth(self, w):
        return self._do_layout(QtCore.QRect(0, 0, w, 0), True)

    def setGeometry(self, rect):
        super().setGeometry(rect)
        self._do_layout(rect, False)

    def sizeHint(self):
        return self.minimumSize()

    def minimumSize(self):
        s = QtCore.QSize()
        for it in self._items:
            s = s.expandedTo(it.minimumSize())
        m = self.contentsMargins()
        return s + QtCore.QSize(m.left() + m.right(),
                                m.top() + m.bottom())

    def _do_layout(self, rect, test_only):
        m = self.contentsMargins()
        eff = rect.adjusted(m.left(), m.top(), -m.right(), -m.bottom())
        x, y = eff.x(), eff.y()
        line_h = 0
        for it in self._items:
            w = it.sizeHint().width()
            h = it.sizeHint().height()
            if x + w > eff.right() and line_h > 0:
                x = eff.x()
                y += line_h + self._vgap
                line_h = 0
            if not test_only:
                it.setGeometry(QtCore.QRect(x, y, w, h))
            x += w + self._hgap
            line_h = max(line_h, h)
        return y + line_h - rect.y() + m.bottom()


class _FlowHost(QtWidgets.QWidget):
    """QScrollArea 的宿主（按宽度自算高度，防卡片被截）。"""

    def __init__(self, parent=None):
        super().__init__(parent)
        self._flow = FlowLayout(self, margin=8)
        self.setLayout(self._flow)

    def resizeEvent(self, ev):
        super().resizeEvent(ev)
        try:
            h = self._flow.heightForWidth(self.width())
            if h > 0:
                self.setMinimumHeight(h)
        except Exception:
            pass


# ======================================================================
# 三、任务卡片
# ======================================================================

class WeekCard(QtWidgets.QFrame):
    """单个周活动卡片。"""

    def __init__(self, spec, panel=None, parent=None):
        super().__init__(parent)
        self.spec = spec
        self.panel = panel
        self.status = "idle"
        self.result = ""
        self._build()
        self.setFixedWidth(238)

    def _build(self):
        self.setFrameShape(QtWidgets.QFrame.StyledPanel)
        self.setStyleSheet(
            "QFrame{background:%s;border:1px solid #3a3a3a;border-radius:6px;}"
            % C.get("card", "#2a2a2a"))
        v = QtWidgets.QVBoxLayout(self)
        v.setContentsMargins(8, 7, 8, 7)
        v.setSpacing(4)

        # 标题行
        h = QtWidgets.QHBoxLayout()
        h.setSpacing(4)
        self.lb_icon = QtWidgets.QLabel("⬜")
        self.lb_icon.setStyleSheet("font-size:14px;border:none;")
        h.addWidget(self.lb_icon, 0)
        nm = QtWidgets.QLabel(str(self.spec.get("name") or ""))
        nm.setStyleSheet("font-weight:bold;color:%s;border:none;"
                         % C.get("text", "#ddd"))
        nm.setWordWrap(True)
        h.addWidget(nm, 1)
        v.addLayout(h)

        # key
        k = QtWidgets.QLabel(str(self.spec.get("key") or ""))
        k.setStyleSheet("color:%s;font-size:10px;border:none;"
                        % C.get("text_mute", "#777"))
        v.addWidget(k)

        # 描述
        d = QtWidgets.QLabel(str(self.spec.get("desc") or ""))
        d.setWordWrap(True)
        d.setStyleSheet("color:%s;font-size:10px;border:none;"
                        % C.get("text_dim", "#aaa"))
        v.addWidget(d)

        # 结果
        self.lb_res = QtWidgets.QLabel("")
        self.lb_res.setWordWrap(True)
        self.lb_res.setStyleSheet("color:%s;font-size:10px;border:none;"
                                  % C.get("text_mute", "#777"))
        v.addWidget(self.lb_res)

        v.addStretch(1)

        # 按钮
        hb = QtWidgets.QHBoxLayout()
        hb.setSpacing(4)
        self.btn_run = QtWidgets.QPushButton("运行")
        self.btn_run.setFixedHeight(24)
        self.btn_run.setStyleSheet(
            "QPushButton{background:%s;color:white;border:none;"
            "border-radius:4px;font-size:11px;}"
            % C.get("accent", "#4a9eff"))
        self.btn_run.clicked.connect(self._on_run)
        hb.addWidget(self.btn_run, 1)
        self.chk = QtWidgets.QCheckBox("")
        self.chk.setChecked(False)
        self.chk.setToolTip("勾选后「跑选中」会包含这个")
        hb.addWidget(self.chk, 0)
        v.addLayout(hb)

    def set_status(self, st, text=""):
        """st: idle / running / ok / skip / err"""
        self.status = st
        icon = {"idle": "⬜", "running": "🔄", "ok": "✅",
                "skip": "⏸", "err": "❌"}.get(st, "⬜")
        self.lb_icon.setText(icon)
        if text:
            self.result = str(text)[:60]
            self.lb_res.setText(self.result)

    def _on_run(self):
        if self.panel is not None:
            self.panel.run_one(self.spec.get("key"))


# ======================================================================
# 四、主面板
# ======================================================================

class WeeklyPanel(QtWidgets.QWidget):
    """周活動面板。

    按「刷新周期」分组展示所有非日常的活动，一键跑。
    """

    login_ready = QtCore.pyqtSignal(object)
    login_failed = QtCore.pyqtSignal(str)
    tasks_finished = QtCore.pyqtSignal(dict)

    def __init__(self, bot_getter=None, parent=None, log=None):
        super().__init__(parent)
        self.bot_getter = bot_getter
        self._log = log
        self._bot = None
        self._owned_bot = None
        self._cards = {}
        self._worker = None
        self._login_worker = None
        self._session_worker = None
        self._login_busy = False
        self._task_busy = False
        self._login_attempted = False
        self._shared_login = None
        self._login_blocked = False
        self._login_candidate = None
        self._login_error = ""
        self._login_input = ("", "")
        self._session_secrets = ()
        self._pending_results = None
        self._task_keys = []
        self._control_states = []
        self._operation_host = None
        self._stop = False
        self._closing = False
        self._close_timer = QtCore.QTimer(self)
        self._close_timer.setSingleShot(True)
        self._close_timer.timeout.connect(self.close)
        self._build_ui()

    # ---------- UI ----------
    def _build_ui(self):
        v = QtWidgets.QVBoxLayout(self)
        v.setContentsMargins(8, 8, 8, 8)
        v.setSpacing(6)

        # 顶栏
        top = QtWidgets.QHBoxLayout()
        top.setSpacing(6)
        top.addWidget(QtWidgets.QLabel("账号"))
        self.cb_acc = QtWidgets.QComboBox()
        self.cb_acc.setMinimumWidth(180)
        self.cb_acc.setEditable(True)
        top.addWidget(self.cb_acc, 0)
        top.addWidget(QtWidgets.QLabel("密码"))
        self.ed_pwd = QtWidgets.QLineEdit()
        self.ed_pwd.setEchoMode(QtWidgets.QLineEdit.Password)
        self.ed_pwd.setMaximumWidth(130)
        top.addWidget(self.ed_pwd, 0)
        self.btn_login = QtWidgets.QPushButton("登录")
        self.btn_login.clicked.connect(self._on_login)
        self.cb_acc.currentIndexChanged.connect(self._account_changed)
        self.cb_acc.editTextChanged.connect(self._account_text_changed)
        top.addWidget(self.btn_login, 0)
        top.addSpacing(12)
        self.btn_all = QtWidgets.QPushButton("★ 全部跑")
        self.btn_all.clicked.connect(self._on_run_all)
        top.addWidget(self.btn_all, 0)
        self.btn_sel = QtWidgets.QPushButton("跑选中")
        self.btn_sel.clicked.connect(self._on_run_selected)
        top.addWidget(self.btn_sel, 0)
        self.btn_stop = QtWidgets.QPushButton("停止")
        self.btn_stop.setEnabled(False)
        self.btn_stop.clicked.connect(self._on_stop)
        top.addWidget(self.btn_stop, 0)
        self.lb_state = QtWidgets.QLabel("未登录")
        self.lb_state.setStyleSheet("color:%s;" % C.get("text_mute", "#777"))
        top.addWidget(self.lb_state, 1)
        v.addLayout(top)

        # 筛选栏
        flt = QtWidgets.QHBoxLayout()
        flt.setSpacing(6)
        flt.addWidget(QtWidgets.QLabel("周期"))
        self.cb_period = QtWidgets.QComboBox()
        self.cb_period.addItem("全部", None)
        for p in PERIOD_ORDER:
            self.cb_period.addItem(PERIOD_NAME.get(p, p), p)
        self.cb_period.currentIndexChanged.connect(self._rebuild_cards)
        flt.addWidget(self.cb_period, 0)
        flt.addWidget(QtWidgets.QLabel("搜索"))
        self.ed_search = QtWidgets.QLineEdit()
        self.ed_search.setPlaceholderText("名字/key")
        self.ed_search.setMaximumWidth(180)
        self.ed_search.textChanged.connect(self._rebuild_cards)
        flt.addWidget(self.ed_search, 0)
        self.lb_cnt = QtWidgets.QLabel("")
        self.lb_cnt.setStyleSheet("color:%s;" % C.get("text_mute", "#777"))
        flt.addWidget(self.lb_cnt, 1)
        v.addLayout(flt)

        # 卡片区
        self.scroll = QtWidgets.QScrollArea()
        self.scroll.setWidgetResizable(True)
        self.host = _FlowHost()
        self.scroll.setWidget(self.host)
        v.addWidget(self.scroll, 1)

        # 日志
        self.txt = QtWidgets.QPlainTextEdit()
        self.txt.setReadOnly(True)
        self.txt.setMaximumHeight(180)
        self.txt.setStyleSheet("font-family:Consolas;font-size:11px;")
        v.addWidget(self.txt, 0)

        self._load_accounts()
        self._rebuild_cards()

    def _load_accounts(self):
        try:
            import panel_window as PW
            pool = PW.load_account_pool() or []
        except Exception:
            pool = []
        self.cb_acc.clear()
        for a in pool:
            if isinstance(a, (list, tuple)) and a:
                self.cb_acc.addItem(str(a[0]), a)
            elif isinstance(a, dict):
                self.cb_acc.addItem((a.get("primary_role") or {}).get("name")
                                    or a.get("note") or str(a.get("account") or ""), a)
        self._account_changed()

    def _account_data(self):
        data = self.cb_acc.currentData()
        return data if self.cb_acc.currentText() == self.cb_acc.itemText(self.cb_acc.currentIndex()) else None

    def _account_changed(self, *_):
        data = self._account_data()
        self.ed_pwd.setText(data.get("password", "") if isinstance(data, dict)
                            else str(data[1]) if isinstance(data, (list, tuple)) and len(data) > 1 else "")

    def _account_text_changed(self, text):
        if text != self.cb_acc.itemText(self.cb_acc.currentIndex()):
            self.ed_pwd.clear()

    def _log_line(self, s):
        s = str(s)
        self.txt.appendPlainText(s)
        if callable(self._log):
            try:
                self._log(s)
            except Exception:
                pass

    def _rebuild_cards(self):
        """按周期筛选重建卡片。"""
        if self._login_busy or self._task_busy:
            return
        # 清空
        while self.host.layout().count():
            it = self.host.layout().takeAt(0)
            if it and it.widget():
                it.widget().deleteLater()
        self._cards = {}
        per = self.cb_period.currentData()
        kw = (self.ed_search.text() or "").strip().lower()
        specs = []
        for s in WEEKLY_SPECS:
            if per and s.get("period") != per:
                continue
            if kw and kw not in (str(s.get("name")) + str(s.get("key"))).lower():
                continue
            specs.append(s)
        # 按周期排序
        specs.sort(key=lambda x: PERIOD_ORDER.index(x.get("period"))
                   if x.get("period") in PERIOD_ORDER else 99)
        for s in specs:
            c = WeekCard(s, panel=self, parent=self.host)
            self.host.layout().addWidget(c)
            self._cards[s.get("key")] = c
        self.lb_cnt.setText("共 %d 个周活动" % len(specs))
        try:
            self.host.updateGeometry()
        except Exception:
            pass

    # ---------- 登录 ----------
    def _on_login(self):
        if getattr(self, "_host_closing", False) or self.has_active_work() or not self.isEnabled():
            return
        data = self._account_data()
        acc = self.cb_acc.currentText().strip()
        pwd = self.ed_pwd.text().strip()
        ch, srv = "gjx", ""
        if isinstance(data, (list, tuple)) and len(data) >= 4:
            acc, pwd0, ch, srv = data[0], data[1], data[2], data[3]
            pwd = pwd or pwd0
        elif isinstance(data, dict):
            acc = data.get("account") or acc
            pwd = pwd or (data.get("password") or "")
            ch = data.get("channel") or ch
            srv = data.get("srv") or srv
        if not acc or not pwd:
            self._log_line("请填账号密码")
            return
        import panel_window as PW
        binding = data.get("primary_role") if isinstance(data, dict) else None
        try:
            existing = PW.shared_panel_login(self, acc, ch, binding, self._owned_bot)
        except RuntimeError as error:
            self._login_blocked = True
            self.lb_state.setText(str(error))
            self._log_line("[登录] " + str(error))
            self.login_failed.emit(str(error))
            return
        self._login_blocked = False
        if existing is not None:
            if existing is not self._owned_bot:
                self.release_owned_session()
                from copy import deepcopy
                self._bot = None
                self._shared_login = (acc, ch, deepcopy(binding))
            self._login_attempted = True
            self.lb_state.setText("已复用：" + str(existing.role.get("name") or ""))
            self._log_line("[登录] 已复用现有会话，未重复登录")
            self.login_ready.emit(existing)
            return
        if not self._begin_operation():
            return
        self.release_owned_session()
        self._shared_login = None
        self._bot = None
        self._login_attempted = True
        self._login_busy = True
        self._login_candidate = None
        self._login_error = ""
        self._login_input = (acc, pwd)
        self._stop = False
        self.lb_state.setText("登录中…")
        try:
            import panel_window as PW
            self._login_worker = PW.LoginWorker(
                acc, pwd, ch, srv, parent=self,
                role_binding=data.get("primary_role") if isinstance(data, dict) else None)
            self._login_worker.log_line.connect(self._on_login_log)
            self._login_worker.bot_ready.connect(self._on_login_candidate)
            self._login_worker.failed.connect(self._on_login_failed)
            self._login_worker.finished.connect(self._finish_login)
            self._login_worker.start()
        except Exception as e:
            self._on_login_failed(type(e).__name__)
            self._finish_login()

    def _on_login_log(self, text):
        from session_log import redact
        self._log_line(redact(text, secrets=self._login_input or self._session_secrets))

    def _on_login_candidate(self, bot, *_):
        self._login_candidate = bot

    def _on_login_failed(self, text):
        from session_log import redact
        self._login_error = redact(text, secrets=self._login_input)

    def _finish_login(self):
        if not self._login_busy or (self._login_worker is not None and self._login_worker.isRunning()):
            return
        worker, self._login_worker = self._login_worker, None
        candidate, self._login_candidate = self._login_candidate, None
        error = self._login_error
        if self._stop or getattr(self, "_host_closing", False):
            error = "已停止登录"
        if candidate is not None and not error:
            self._bot = self._owned_bot = candidate
            self._session_worker = worker
            self._session_secrets = self._login_input
            self.lb_state.setText("已登录：" + str((candidate.role or {}).get("name") or ""))
        else:
            if candidate is not None:
                candidate.close()
            error = error or "登录未返回有效连接"
            self.lb_state.setText("登录未完成：" + error)
        self._login_busy = False
        self._login_input = ()
        self._end_operation()
        if worker is not None and worker is not self._session_worker:
            worker.deleteLater()
        if self._bot is not None:
            self.login_ready.emit(self._bot)
        else:
            self._log_line(self.lb_state.text())
            self.login_failed.emit(error)
        self._finish_close()

    # ---------- 运行 ----------
    def _get_bot(self):
        if getattr(self, "_host_closing", False) or self._login_busy or self._login_blocked:
            return None
        if self._shared_login is not None:
            from panel_window import shared_panel_bot
            return shared_panel_bot(self)
        if self._bot is not None:
            return self._bot
        if not self._login_attempted and callable(self.bot_getter):
            try:
                self._bot = self.bot_getter()
            except Exception:
                self._bot = None
        return self._bot

    def set_bot(self, bot):
        if self._shared_login is not None or self._login_blocked:
            return
        if self._owned_bot is None and not self.has_active_work():
            self._bot = bot
            self._login_attempted = False

    def release_owned_session(self):
        if self.has_active_work():
            return False
        if self._owned_bot is not None:
            self._owned_bot.close()
            self._owned_bot = None
            self._bot = None
        if self._session_worker is not None:
            self._session_worker.deleteLater()
            self._session_worker = None
        self._session_secrets = ()
        return True

    def run_one(self, key):
        """跑单个周活动。"""
        return self._run_list([key])

    def _on_run_all(self):
        keys = list(self._cards.keys())
        self._run_list(keys)

    def _on_run_selected(self):
        keys = [k for k, c in self._cards.items() if c.chk.isChecked()]
        if not keys:
            self._log_line("没勾选任何卡片")
            return
        self._run_list(keys)

    def _run_list(self, keys):
        if getattr(self, "_host_closing", False) or self.has_active_work() or not self.isEnabled():
            return False
        bot = self._get_bot()
        if bot is None:
            self._log_line("未登录，先点「登录」")
            return False
        if not keys or not self._begin_operation():
            return False
        from copy import deepcopy
        from gui_bridge import GuiTaskWorker
        import task_config as TC
        self._stop = False
        self._task_busy = True
        self._task_keys = list(keys)
        self._pending_results = None
        try:
            self._worker = GuiTaskWorker(bot, keys, parent=self, params=deepcopy(TC.load_params()))
            self._worker.log_line.connect(self._log_line)
            self._worker.status.connect(self._on_task_status)
            self._worker.done.connect(self._on_done)
            self._worker.finished.connect(self._finish_tasks)
            self._worker.start()
        except Exception as error:
            from task_registry import TaskResult
            self._pending_results = {key: TaskResult(False, 0, "执行器启动失败：" + type(error).__name__)
                                     for key in keys}
            self._log_line("执行器启动失败：" + type(error).__name__)
            self._finish_tasks()
            return False
        return True

    def _on_task_status(self, key, state, detail):
        card = self._cards.get(key)
        if card is not None:
            card.set_status("running" if "执行中" in state else "err" if "失败" in state else "ok", detail)

    def _on_done(self, results):
        self._pending_results = results

    def _finish_tasks(self):
        if not self._task_busy or (self._worker is not None and self._worker.isRunning()):
            return
        worker, self._worker = self._worker, None
        from task_registry import TaskResult
        results = self._pending_results
        if results is None:
            results = {key: TaskResult(False, 0, "线程退出但未返回结果") for key in self._task_keys}
        self._pending_results = None
        for key, result in results.items():
            card = self._cards.get(key)
            if card is not None:
                card.set_status("ok" if result.ok else "skip" if result.skipped else "err", result.detail)
        self._log_line("=== 完成 %d/%d ===" % (sum(bool(row.ok) for row in results.values()), len(results)))
        self._task_busy = False
        self._end_operation()
        if worker is not None:
            worker.deleteLater()
        self.tasks_finished.emit(results)
        self._finish_close()

    def _on_stop(self):
        self._stop = True
        if self._worker is not None:
            self._worker.stop()
        if self._login_worker is not None:
            self._login_worker.requestInterruption()
        self._log_line("请求停止…")

    def stop(self):
        self._on_stop()

    def has_active_work(self):
        return self._login_busy or self._task_busy or any(
            worker is not None and worker.isRunning() for worker in (self._worker, self._login_worker))

    def _begin_operation(self):
        host = self.window()
        acquire = getattr(host, "acquire_panel_operation", None)
        if callable(acquire):
            if not acquire(self):
                self._log_line("数据窗口已有操作，未启动")
                return False
            self._operation_host = host
        controls = [self.cb_acc, self.ed_pwd, self.btn_login, self.btn_all, self.btn_sel,
                    self.cb_period, self.ed_search, self.host]
        self._control_states = [(widget, widget.isEnabled()) for widget in controls]
        for widget in controls:
            widget.setEnabled(False)
        self.btn_stop.setEnabled(True)
        return True

    def _end_operation(self):
        for widget, enabled in self._control_states:
            widget.setEnabled(enabled)
        self._control_states = []
        self.btn_stop.setEnabled(False)
        host, self._operation_host = self._operation_host, None
        if host is not None:
            host.release_panel_operation(self)

    def _finish_close(self):
        if self._closing and not self.has_active_work():
            self._close_timer.start(0)

    def closeEvent(self, ev):
        self._closing = self._host_closing = True
        self._on_stop()
        if self.has_active_work():
            self._close_timer.start(100)
            ev.ignore()
            return
        self._close_timer.stop()
        self.release_owned_session()
        super().closeEvent(ev)


# ======================================================================
# 五、自检
# ======================================================================

def _selftest():
    import sys as _s
    app = QtWidgets.QApplication.instance() or QtWidgets.QApplication(_s.argv)
    print("  平台:", QtGui.QGuiApplication.platformName())
    print("  WEEKLY_SPECS:", len(WEEKLY_SPECS), "个")
    from collections import Counter
    c = Counter(x.get("period") for x in WEEKLY_SPECS)
    for p in PERIOD_ORDER:
        if c.get(p):
            print("    %-8s %d 个" % (PERIOD_NAME.get(p, p), c[p]))
    w = WeeklyPanel()
    w.show()
    app.processEvents()
    print("  建出卡片:", len(w._cards))
    # 筛选
    w.cb_period.setCurrentIndex(1)
    app.processEvents()
    print("  筛选「每周」:", len(w._cards))
    w.cb_period.setCurrentIndex(0)
    app.processEvents()
    # 搜索
    w.ed_search.setText("战令")
    app.processEvents()
    print("  搜索「战令」:", len(w._cards))
    w.ed_search.setText("")
    app.processEvents()
    # 未登录跑
    w.run_one("act_weekly")
    app.processEvents()
    print("  未登录跑: 不崩 ✅")
    print("  结果: PASS ✅")
    return 0


if __name__ == "__main__":
    if "--selftest" in sys.argv:
        sys.exit(_selftest())
    app = QtWidgets.QApplication(sys.argv)
    w = WeeklyPanel()
    w.setWindowTitle("周活動")
    w.resize(1100, 760)
    w.show()
    sys.exit(app.exec_())
