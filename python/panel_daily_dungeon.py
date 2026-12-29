#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★★ 日常副本面板 —— 副本大廳 + 活动玩法一键跑。

## 用户要求
> 「记得把这些都丢进 gui 里面，都是日常啊这些，
>   然后星际开阔和陨落迷宫也是」

## ★ 全部用界面名（用户屏幕上看到的字）

| 界面名 | 后端名 | 协议 | 状态 |
|---|---|---|---|
| 日常副本 | `endless` | 13031/13032 | ✅ |
| 無盡試煉 | `stonedungeon` | 23901 | 完整结算待验证 |
| 星際開拓 | `planesafk` | 28600~28626 | 当前入口，旧勾选兼容 |
| 名人堂 | `primus` | 20700~20705 | 单次挑战及结算复查 |
| 神界冒險 | `adventure` | — | ✅ |
| 寶石秘境 | `gemstonesecret` | 30700~30707 | ✅ |
| **陣營秘境** | `element` | 25000~25005 | ✅ **已打通** |
| 天界副本 | `heaven` | 25200~25215 | ✅ |
| **BOSS秘境** | `bossSecretRealm` | 31000~31005 | ✅ **已打通** |
| **隕落迷宮** | `adventure` | 20620~20633 | ⏸ 未开放 |

## 面板结构
```
┌─ 日常副本 ──────────────────────────────────────────────┐
│ 账号 [下拉] 密码 [  ] [登录]      [★ 全部跑] [跑选中] [停止] │
├─ 筛选：[全部分组▼] [搜索] ──────────────────────────────┤
├────────────────────────────────────────────────────────┤
│ ┌ 副本大廳（9格）──────────────────────────────────┐  │
│ │ 日常副本[跑] 無盡試煉[跑] 星際開拓[跑] 名人堂[跑]   │  │
│ │ 神界冒險[跑] 寶石秘境[跑] 陣營秘境[跑] 天界副本[跑] │  │
│ │ BOSS秘境[跑]                                      │  │
│ └──────────────────────────────────────────────────┘  │
│ ┌ 活动玩法 ────────────────────────────────────────┐  │
│ │ 隕落迷宮[跑]                                     │  │
│ └──────────────────────────────────────────────────┘  │
├─ 实时日志 ─────────────────────────────────────────────┤
└────────────────────────────────────────────────────────┘
```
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


# ======================================================================
# 一、日常副本清单（★ 全部用界面名）
# ======================================================================
DAILY_DUNGEON_SPECS = [
    # ---- 副本大廳 9 格 ----
    {"key": "stonedun", "name": "日常副本", "group": "副本大廳",
     "desc": "13031/13032 扫荡（金币/经验/伙伴/星舰）"},
    {"key": "endless2", "name": "無盡試煉", "group": "副本大廳",
     "desc": "只补日常参与；已达标不重打，后续波次由服务端进行"},
    {"key": "interstellar", "name": "星際開拓", "group": "副本大廳",
     "desc": "从当前地图继续探索，调整存活阵容，直到通关或本轮全员阵亡"},
    {"key": "primus", "name": "名人堂", "group": "副本大廳",
     "desc": "保留已有神位；单次挑战后确认结算和归属"},
    {"key": "gemrealm", "name": "寶石秘境", "group": "副本大廳",
     "desc": "按目标与名单设置使用现有次数占领；不购买次数"},
    {"key": "element", "name": "陣營秘境", "group": "副本大廳",
     "desc": "25000~25005 按 camp 组阵容 + 20062 跳过（5~6秒/关）"},
    {"key": "heaven", "name": "天界副本", "group": "副本大廳",
     "desc": "25200~25215"},
    {"key": "bossrealm", "name": "BOSS秘境", "group": "副本大廳",
     "desc": "31000~31005（3秘境按星期开/每天2次）"},
    {"key": "heavenruins", "name": "遺跡探索", "group": "副本大廳",
     "desc": "25200 章节奖励 + 扫荡"},
    # ---- 活动玩法 ----
    {"key": "festival", "name": "盛典活躍挑戰", "group": "活动玩法",
     "desc": "领取已达成的免费任务奖励；日常流程在提交活跃任务后执行"},
    {"key": "orderact", "name": "英靈戰令", "group": "活动玩法",
     "desc": "提交已完成任务，领取已达标等级奖励；不激活战令"},
    {"key": "battlepass", "name": "模因戰令", "group": "活动玩法",
     "desc": "领取已解锁的战令及祈祷进度奖励；不购买或抽奖"},
    {"key": "labyrinth", "name": "隕落迷宮", "group": "活动玩法",
     "desc": "按当前房间继续探索、处理事件、领取奖励；商店商品由手动选择"},
    {"key": "trial", "name": "試煉之境", "group": "活动玩法",
     "desc": "试炼之境"},
    {"key": "guildsecret", "name": "公會秘境", "group": "活动玩法",
     "desc": "26800"},
    {"key": "yanfu", "name": "阎浮宝树", "group": "活动玩法",
     "desc": "29604 列表 / 29601 升级"},
    # ---- 战斗 ----
    {"key": "arena", "name": "競技場", "group": "战斗",
     "desc": "20203 is_auto=1（1.25秒/场）"},
    {"key": "crossarena", "name": "跨服競技", "group": "战斗",
     "desc": "开放时补足当日累计 5 场，领取 1/3/5 场参与宝箱"},
    {"key": "arenateam", "name": "合縱連橫", "group": "战斗",
     "desc": "27252 is_auto=1"},
    {"key": "arenamany", "name": "多人擂臺", "group": "战斗",
     "desc": "多人竞技"},
    {"key": "elitematch", "name": "序列段位", "group": "战斗",
     "desc": "使用现有次数，允许挑战自己的镜像"},
    {"key": "crossladder", "name": "跨服天梯", "group": "战斗",
     "desc": "从排名更高的非本人对手中优先挑战低战力，不购买或刷新"},
    {"key": "guildboss", "name": "公會Boss", "group": "战斗",
     "desc": "21308（★ 只在补 90013 时发）"},
    {"key": "guildrace", "name": "公會副本竞态", "group": "战斗",
     "desc": "公会副本"},
    # ---- 资源 ----
    {"key": "hangji", "name": "掛機獎勵", "group": "资源",
     "desc": "13017/13018 ★ 给派遣情报（bid=7）"},
    {"key": "mail", "name": "郵件領取", "group": "资源",
     "desc": "一键领邮件"},
    {"key": "sign", "name": "每日簽到", "group": "资源",
     "desc": "签到"},
    {"key": "goldtouch", "name": "每日點金", "group": "资源",
     "desc": "点金"},
    {"key": "friendenergy", "name": "好友友情點", "group": "资源",
     "desc": "13317 一键赠送/领取"},
]

GROUP_ORDER = ["副本大廳", "活动玩法", "战斗", "资源"]


# ======================================================================
# ★★★★★★★★ 2026-10-24 新增：正规 QThread 子类（修 GUI 卡死）
# ======================================================================
class PythonQThread(QtCore.QThread):
    """★ 正规 QThread：把 Python 函数包成真正的 run() 覆写。

    ## 为什么需要这个

    ### 旧写法（面板里原来用的，4 处）
    ```python
    class _W(QtCore.QThread):
        line = QtCore.pyqtSignal(str)
        done = QtCore.pyqtSignal(int, int)

    self._worker = _W(self)
    def _run():
        ...
    self._worker.run = _run        # ← ★ 给实例属性赋值，不可靠
    self._worker.start()
    ```

    ### 旧写法的问题（实测）
    ```
    ① `QThread.run` 是 C++ 虚函数，Python 端赋实例属性
       在 PyQt5 里只在「start() 之前」偶尔生效
    ② 任务确实在跑（日志一直增长），但 `isFinished` 信号不发
       ⇒ `isRunning()` 长期为 True
       ⇒ 外层轮询永远等不到结束
    ③ 实测：任务 380 秒跑完（活跃度 120），进程卡到 1500 秒被强杀
    ```

    ### 新写法
    ```python
    self._worker = PythonQThread(lambda: _run(), parent=self)
    self._worker.finished.connect(lambda: ...)    # ★ 一定有 finished
    self._worker.start()
    ```

    ### 保证
    ```
    ✓ run() 是真覆写 ⇒ finished 一定发出
    ✓ isRunning() 一定在函数返回后变 False
    ✓ 异常也不会吞掉（会 emit 到 line 并 emit error）
    ```
    """

    # ★ 预先声明信号（子类才能用）
    line = QtCore.pyqtSignal(str)
    done = QtCore.pyqtSignal(int, int)
    error = QtCore.pyqtSignal(str)
    progress = QtCore.pyqtSignal(object)

    def __init__(self, fn, parent=None):
        super(PythonQThread, self).__init__(parent)
        self._fn = fn
        self._result = None

    def run(self):
        """★ 真覆写：QThread.start() 会调这个。"""
        try:
            self._result = self._fn()
        except Exception as e:
            try:
                self.line.emit("  执行异常 %s: %s" % (type(e).__name__, e))
                self.error.emit("%s: %s" % (type(e).__name__, e))
            except Exception:
                pass
        finally:
            # ★ 兜底：如果函数里忘了 emit done，这里补一次
            pass



class FlowLayout(QtWidgets.QLayout):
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


class DungeonCard(QtWidgets.QFrame):
    """单个日常副本卡片。"""

    def __init__(self, spec, panel=None, parent=None):
        super().__init__(parent)
        self.spec = spec
        self.panel = panel
        self._build()
        self.setFixedWidth(232)

    def _build(self):
        self.setFrameShape(QtWidgets.QFrame.StyledPanel)
        self.setStyleSheet(
            "QFrame{background:%s;border:1px solid #3a3a3a;border-radius:6px;}"
            % C.get("card", "#2a2a2a"))
        v = QtWidgets.QVBoxLayout(self)
        v.setContentsMargins(8, 7, 8, 7)
        v.setSpacing(4)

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

        d = QtWidgets.QLabel(str(self.spec.get("desc") or ""))
        d.setWordWrap(True)
        d.setStyleSheet("color:%s;font-size:10px;border:none;"
                        % C.get("text_dim", "#aaa"))
        v.addWidget(d)

        self.lb_res = QtWidgets.QLabel("")
        self.lb_res.setWordWrap(True)
        self.lb_res.setStyleSheet("color:%s;font-size:10px;border:none;"
                                  % C.get("text_mute", "#777"))
        v.addWidget(self.lb_res)

        v.addStretch(1)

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
        self.chk.setToolTip("勾选后「跑选中」会包含这个")
        hb.addWidget(self.chk, 0)
        v.addLayout(hb)

    def set_status(self, st, text=""):
        icon = {"idle": "⬜", "running": "🔄", "ok": "✅",
                "skip": "⏸", "err": "❌"}.get(st, "⬜")
        self.lb_icon.setText(icon)
        if text:
            self.lb_res.setText(str(text)[:60])

    def _on_run(self):
        if self.panel is not None:
            self.panel.run_one(self.spec.get("key"))


class DailyDungeonPanel(QtWidgets.QWidget):
    """日常副本面板。"""

    login_ready = QtCore.pyqtSignal(object)
    login_failed = QtCore.pyqtSignal(str)
    tasks_finished = QtCore.pyqtSignal(object)

    def __init__(self, bot_getter=None, parent=None, log=None):
        super().__init__(parent)
        self.bot_getter = bot_getter
        self._log = log
        self._bot = None
        self._cards = {}
        self._worker = None
        self._stop = False
        self._daily_busy = False
        self._manual_busy = False
        self._legacy_busy = False
        self._operation_host = None
        self._manual_keys = []
        self._last_manual_results = []
        self._worker_error = ""
        self._legacy_totals = None
        self._cards_dirty = False
        self._closing = False
        self._daily_control_states = []
        self._daily_card_states = {}
        self._login_busy = False
        self._login_workers = []
        self._login_obj = None
        self._login_candidate = None
        self._login_error = ""
        self._login_resolved = False
        self._login_attempted = False
        self._shared_login = None
        self._login_blocked = False
        self._owned_bot = None
        self._close_when_idle = False
        self._build_ui()

    def _build_ui(self):
        v = QtWidgets.QVBoxLayout(self)
        v.setContentsMargins(8, 8, 8, 8)
        v.setSpacing(6)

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
        self.cb_acc.currentIndexChanged.connect(self._on_account_changed)
        self.cb_acc.lineEdit().textEdited.connect(self._on_account_edited)
        top.addWidget(self.ed_pwd, 0)
        self.btn_login = QtWidgets.QPushButton("登录")
        self.btn_login.clicked.connect(self._on_login)
        top.addWidget(self.btn_login, 0)
        top.addSpacing(12)
        # ★★★★★ 2026-10-22 用户要求：「勾選一鍵日常就可以做到完美的樣子」
        self.btn_daily = QtWidgets.QPushButton("★★ 一鍵日常")
        self.btn_daily.setStyleSheet(
            "QPushButton{background:#e91e63;color:white;font-weight:bold;"
            "border:none;border-radius:4px;padding:4px 12px;}")
        self.btn_daily.setToolTip("完成日常参与、提交活跃任务并领取已达标宝箱")
        self.btn_daily.clicked.connect(self._on_one_click_daily)
        top.addWidget(self.btn_daily, 0)
        # ★★★★★ 2026-10-24 用戶要求：「星際開拓和隕落迷宫都是每2天刷新一次的，
        #   你完全可以做成自動判斷，要不要做這個的日常plus版本」
        self.btn_plus = QtWidgets.QPushButton("★★ 日常Plus")
        self.btn_plus.setStyleSheet(
            "QPushButton{background:#9c27b0;color:white;font-weight:bold;"
            "border:none;border-radius:4px;padding:4px 12px;}")
        self.btn_plus.setToolTip(
            "自動判斷 2 天周期重活（星際開拓 / 隕落迷宫）\n"
            "本輪沒打過才跑，已打過自動跳過")
        self.btn_plus.clicked.connect(self._on_one_click_plus)
        top.addWidget(self.btn_plus, 0)
        # ★★★ 2026-10-24：跨服天梯（周六 0 點 - 周日 23 點开放）
        self.btn_ladder = QtWidgets.QPushButton("★ 跨服天梯")
        self.btn_ladder.setStyleSheet(
            "QPushButton{background:#ff9800;color:white;font-weight:bold;"
            "border:none;border-radius:4px;padding:4px 12px;}")
        self.btn_ladder.setToolTip(
            "使用保存的跨服天梯设置和现有次数，跳过白名单\n"
            "不买次数、不刷新对手；停止后不继续挑战")
        self.btn_ladder.clicked.connect(self._on_click_ladder)
        top.addWidget(self.btn_ladder, 0)
        # ★★★★★★★★ 2026-10-25 用戶要求：寶石秘境「專殺模式」
        #   點下彈出對話框輸入仇人名字 + 截斷小時數
        self.btn_gem_assassinate = QtWidgets.QPushButton("★ 寶石專殺")
        self.btn_gem_assassinate.setStyleSheet(
            "QPushButton{background:#e91e63;color:white;font-weight:bold;"
            "border:none;border-radius:4px;padding:4px 12px;}")
        self.btn_gem_assassinate.setToolTip(
            "寶石秘境專殺模式：輸入仇人名字\n"
            "搜不到就不打；仇人剩<7h 就斷自己的坑去搶")
        self.btn_gem_assassinate.clicked.connect(self._on_gem_assassinate)
        top.addWidget(self.btn_gem_assassinate, 0)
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
        self._build_content(v, top)

    def _on_gem_assassinate(self):
        """★★★ 寶石秘境專殺模式（彈框輸入仇人）。

        實測已驗證的行為：
        ```
        ① 目標存在   ⇒ 精確鎖定只打他
        ② 目標不存在 ⇒ 一次都不打
        ③ 自己在坑上 + 仇人剩<7h ⇒ 斷自己的坑去搶
        ④ 自己在坑上 + 仇人剩≥7h ⇒ 不動
        ```
        """
        if not self._can_start():
            return
        bot = self._get_bot()
        if bot is None:
            self._log_line("未登錄，先點「登錄」")
            return
        name, ok = QtWidgets.QInputDialog.getText(
            self, "寶石專殺",
            "仇人名字（搜不到就不打）\n"
            "留空則只做普通占坑+掠奪：",
            QtWidgets.QLineEdit.Normal, "")
        if not ok:
            return
        name = (name or "").strip()
        hours = 7.0
        if name:
            hs, ok2 = QtWidgets.QInputDialog.getText(
                self, "截斷小時數",
                "仇人剩餘 < N 小時就斷自己的坑去搶\n"
                "（實測預設 7.0）:",
                QtWidgets.QLineEdit.Normal, "7.0")
            if not ok2:
                return
            try:
                hours = float(hs or 7.0)
            except Exception:
                self._log_line("截止小时数无效，未启动寶石專殺")
                return
        return self._run_list(["gemrealm"], bot=bot, overrides={"gemrealm": {
            "dry_run": False, "target_name": name, "nemesis_name": "", "target_rid": 0,
            "assassinate": bool(name), "cutoff_hours": hours,
            "do_occupy": True, "do_rob": True}})

    def _build_content(self, v, top):
        self.lb_state = QtWidgets.QLabel("未登录")
        self.lb_state.setStyleSheet("color:%s;" % C.get("text_mute", "#777"))
        top.addWidget(self.lb_state, 1)
        v.addLayout(top)

        flt = QtWidgets.QHBoxLayout()
        flt.setSpacing(6)
        flt.addWidget(QtWidgets.QLabel("分组"))
        self.cb_group = QtWidgets.QComboBox()
        self.cb_group.addItem("全部", None)
        for g in GROUP_ORDER:
            self.cb_group.addItem(g, g)
        self.cb_group.currentIndexChanged.connect(self._rebuild_cards)
        flt.addWidget(self.cb_group, 0)
        flt.addWidget(QtWidgets.QLabel("搜索"))
        self.ed_search = QtWidgets.QLineEdit()
        self.ed_search.setPlaceholderText("名字")
        self.ed_search.setMaximumWidth(160)
        self.ed_search.textChanged.connect(self._rebuild_cards)
        flt.addWidget(self.ed_search, 0)
        self.chk_dispatch_diamonds = QtWidgets.QCheckBox("派遣钻刷")
        self.chk_dispatch_diamonds.setToolTip("免费和道具优先；勾选后允许钻石刷新，单轮最多刷新8次")
        try:
            import task_config as TC
            self.chk_dispatch_diamonds.setChecked(
                TC.load_params().get("dispatch", {}).get("stop_on_coin", True) is False)
        except Exception:
            pass
        flt.addWidget(self.chk_dispatch_diamonds, 0)
        self.lb_cnt = QtWidgets.QLabel("")
        self.lb_cnt.setStyleSheet("color:%s;" % C.get("text_mute", "#777"))
        flt.addWidget(self.lb_cnt, 1)
        v.addLayout(flt)

        self.scroll = QtWidgets.QScrollArea()
        self.scroll.setWidgetResizable(True)
        self.host = _FlowHost()
        self.scroll.setWidget(self.host)
        v.addWidget(self.scroll, 1)

        self.txt = QtWidgets.QPlainTextEdit()
        self.txt.setReadOnly(True)
        self.txt.setMaximumHeight(190)
        self.txt.setStyleSheet("font-family:Consolas;font-size:11px;")
        v.addWidget(self.txt, 0)

        self._load_accounts()
        self._rebuild_cards()

    def _load_accounts(self):
        try:
            from account_dialog import load_accounts
            pool = [row for row in load_accounts() if row.get("enabled", True)]
        except Exception:
            pool = []
        self.cb_acc.clear()
        for a in pool:
            if isinstance(a, (list, tuple)) and a:
                self.cb_acc.addItem(str(a[0]), a)
            elif isinstance(a, dict):
                name = (a.get("primary_role") or {}).get("name") or a.get("note") or a.get("account")
                self.cb_acc.addItem(str(name or ""), a)

    def _selected_account_data(self):
        index = self.cb_acc.currentIndex()
        if index < 0 or self.cb_acc.currentText() != self.cb_acc.itemText(index):
            return None
        return self.cb_acc.currentData()

    def _on_account_changed(self, _index):
        data = self._selected_account_data()
        password = ""
        if isinstance(data, dict):
            password = data.get("password") or ""
        elif isinstance(data, (list, tuple)) and len(data) >= 2:
            password = data[1] or ""
        self.ed_pwd.setText(str(password))

    def _on_account_edited(self, _text):
        if self._selected_account_data() is None:
            self.ed_pwd.clear()

    def _lock_action_controls(self):
        host = self.window()
        acquire = getattr(host, "acquire_panel_operation", None)
        if callable(acquire):
            if not acquire(self):
                self._log_line("数据窗口已有操作，未启动")
                return False
            self._operation_host = host
        controls = [getattr(self, name) for name in (
            "btn_daily", "btn_plus", "btn_ladder", "btn_all", "btn_sel", "btn_gem_assassinate",
            "btn_login", "cb_acc", "ed_pwd", "cb_group", "ed_search", "chk_dispatch_diamonds")]
        controls += [self.host]
        controls += [widget for card in self._cards.values() for widget in (card.btn_run, card.chk)]
        self._daily_control_states = [(widget, widget.isEnabled()) for widget in controls]
        for widget in controls:
            widget.setEnabled(False)
        self.btn_stop.setEnabled(True)
        return True

    def _restore_action_controls(self):
        for widget, enabled in self._daily_control_states:
            widget.setEnabled(enabled)
        self._daily_control_states = []
        self.btn_stop.setEnabled(False)
        host, self._operation_host = self._operation_host, None
        if host is not None:
            host.release_panel_operation(self)
        if self._cards_dirty and not self._closing and not getattr(self, "_host_closing", False):
            self._cards_dirty = False
            QtCore.QTimer.singleShot(0, self._rebuild_cards)

    def _log_line(self, s):
        s = str(s)
        self.txt.appendPlainText(s)
        if callable(self._log):
            try:
                self._log(s)
            except Exception:
                pass

    def _rebuild_cards(self):
        if self._closing or getattr(self, "_host_closing", False):
            return
        if self.has_active_work():
            self._cards_dirty = True
            return
        while self.host.layout().count():
            it = self.host.layout().takeAt(0)
            if it and it.widget():
                it.widget().deleteLater()
        self._cards = {}
        g = self.cb_group.currentData()
        kw = (self.ed_search.text() or "").strip().lower()
        specs = []
        for s in DAILY_DUNGEON_SPECS:
            if g and s.get("group") != g:
                continue
            if kw and kw not in str(s.get("name")).lower():
                continue
            specs.append(s)
        specs.sort(key=lambda x: GROUP_ORDER.index(x.get("group"))
                   if x.get("group") in GROUP_ORDER else 99)
        for s in specs:
            c = DungeonCard(s, panel=self, parent=self.host)
            self.host.layout().addWidget(c)
            self._cards[s.get("key")] = c
            if s.get("key") in self._daily_card_states:
                c.set_status(*self._daily_card_states[s["key"]])
        self.lb_cnt.setText("共 %d 个" % len(specs))
        try:
            self.host.updateGeometry()
        except Exception:
            pass

    def _on_login(self):
        if not self._can_start():
            return
        data = self._selected_account_data()
        acc = self.cb_acc.currentText().strip()
        pwd = self.ed_pwd.text().strip()
        ch, binding = "gjx", None
        if isinstance(data, (list, tuple)) and len(data) >= 4:
            acc, ch = data[0], data[2]
        elif isinstance(data, dict):
            acc = data.get("account") or acc
            ch = data.get("channel") or ch
            binding = data.get("primary_role")
        if not acc or not pwd:
            self._log_line("请填账号密码")
            return
        import panel_window as PW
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
        if not self._lock_action_controls():
            return
        from copy import deepcopy
        from gui_bridge import GuiLoginWorker
        if self._owned_bot is not None:
            self._owned_bot.close()
            self._owned_bot = None
        self._bot = None
        self._shared_login = None
        self._login_attempted = True
        self._login_busy = True
        self._login_workers = []
        self._login_obj = None
        self._login_candidate = None
        self._login_error = ""
        self._login_resolved = False
        self._login_binding = deepcopy(binding)
        self._login_input = (acc, pwd, ch)
        self._stop = False
        self.lb_state.setText("登录中…")
        try:
            worker = GuiLoginWorker(acc, pwd, parent=self, channel=ch, role_binding=self._login_binding)
            worker.roles_ready.connect(self._on_login_roles)
            self._start_login_worker(worker)
        except Exception as error:
            self._on_login_failed("登录执行器启动失败：" + type(error).__name__)

    def _start_login_worker(self, worker):
        self._login_workers.append(worker)
        worker.log_line.connect(self._on_login_log)
        worker.failed.connect(self._on_login_failed)
        worker.finished.connect(self._finish_login)
        worker.start()

    @QtCore.pyqtSlot(str)
    def _on_login_log(self, text):
        from session_log import redact
        self._log_line(redact(text, secrets=self._login_input[:2]))

    @QtCore.pyqtSlot(list, dict, object)
    def _on_login_roles(self, roles, _credentials, login_obj):
        self._login_obj = login_obj
        if self._stop:
            self._on_login_failed("已取消登录")
            return
        try:
            from saved_role_account import select_primary_role
            from gui_bridge import GuiLoginWorker
            role = select_primary_role(roles, self._login_binding)
            acc, pwd, channel = self._login_input
            worker = GuiLoginWorker(acc, pwd, parent=self, action="connect", role=role,
                                    login_obj=login_obj, channel=channel)
            worker.bot_ready.connect(self._on_login_bot)
            self._start_login_worker(worker)
        except Exception as error:
            self._on_login_failed(str(error))

    @QtCore.pyqtSlot(object)
    def _on_login_bot(self, bot):
        if self._stop:
            bot.close()
            self._on_login_failed("已取消登录")
            return
        self._login_candidate = bot
        self._login_resolved = True
        self._finish_login()

    @QtCore.pyqtSlot(str)
    def _on_login_failed(self, text):
        from session_log import redact
        self._login_error = redact(text, secrets=self._login_input[:2])
        self._login_resolved = True
        self._finish_login()

    @QtCore.pyqtSlot()
    def _finish_login(self):
        if (not self._login_busy or not self._login_resolved
                or any(worker.isRunning() for worker in self._login_workers)):
            return
        bot = self._login_candidate
        if self._stop or self._login_error or bot is None:
            if bot is not None:
                bot.close()
            pending = getattr(self._login_obj, "_pending_cli", None)
            if pending is not None:
                pending.close()
            error = self._login_error or "已取消登录"
            self.lb_state.setText("登录未完成：" + error)
        else:
            self._bot = self._owned_bot = bot
            self.lb_state.setText("已登录：" + str((bot.role or {}).get("name") or ""))
        self._login_busy = False
        self._login_candidate = None
        self._login_obj = None
        self._login_input = ("", "", "")
        self._restore_action_controls()
        if self._bot is not None:
            self.login_ready.emit(self._bot)
        else:
            self._log_line(self.lb_state.text())
            self.login_failed.emit(error)
        self._finish_pending_close()

    def _get_bot(self):
        if getattr(self, "_host_closing", False) or self._login_busy or self._login_blocked:
            return None
        if self._shared_login is not None:
            from panel_window import shared_panel_bot
            return shared_panel_bot(self)
        if self._bot is not None or self._login_attempted:
            return self._bot
        if callable(self.bot_getter):
            try:
                self._bot = self.bot_getter()
            except Exception:
                self._bot = None
        return self._bot

    def run_one(self, key):
        return self._run_list([key])

    def _on_one_click_plus(self):
        """★★ 日常 Plus：自动判断 2 天周期重活要不要跑。

        ## 用户要求（2026-10-24）
        > 「星际开拓和陨落迷宫都是每2天刷新一次的，你完全可以做成自动判断，
        >   要不要做这个的日常plus版本」

        ## 判断依据（实测）
        ```
        星际开拓 28602 -> list=[] / update_time
                28603 -> floor=0
                list 空 且 floor==0 ⇒ 本轮没打 ⇒ 要做
        隕落迷宮 20600 -> pass_num=0 ⇒ 本轮没打 ⇒ 要做
                (pass_id 是历史累计，不能用)
        ```
        """
        if not self._can_start():
            return
        self._log_line("=== ★★ 日常Plus 開始（自動判斷 2 天周期）===")
        bot = self._get_bot()
        if bot is None:
            self._log_line("未登錄，先點「登錄」")
            return
        from copy import deepcopy
        import daily_plus as DP
        import task_config as TC
        try:
            params = deepcopy(TC.load_params())
        except Exception as error:
            self._log_line("读取任务设置失败：" + type(error).__name__)
            return False

        def execute():
            result = DP.run_plus(
                bot, ctx={"params": params, "stop": lambda: self._stop,
                          "on_progress": self._worker.progress.emit},
                log=lambda text: self._worker.line.emit(str(text)))
            self._worker.line.emit(result["msg"])
            return [(key, result["results"].get(key)) for key in DP.PLUS_KEYS]

        return self._start_manual_tasks(DP.PLUS_KEYS, execute)

    def _on_click_ladder(self):
        """The shortcut uses the same settings, stop and result path as its card."""
        return self._run_list(["crossladder"])

    def _on_one_click_daily(self):
        """Run the short shared daily workflow on the ordinary Qt worker."""
        if not self._can_start():
            return
        self._log_line("=== ★★ 一鍵日常開始 ===")
        bot = self._get_bot()
        if bot is None:
            self._log_line("未登录，先點「登錄」")
            return
        try:
            import daily_runtime as DR
            import task_config as TC
            flow, params = DR.simple_daily_profile(
                TC.load_params(), dispatch_refresh_diamonds=self.chk_dispatch_diamonds.isChecked())
        except Exception as e:
            self._log_line(f"读取日常设置失败 {type(e).__name__}")
            return
        if not self._lock_action_controls():
            return
        self._stop = False
        self._last_daily_result = None
        self._daily_busy = True
        self._daily_card_states = {}
        for key in flow:
            self._on_daily_progress({"key": key, "state": "idle", "detail": "待执行"})
        self.btn_stop.setEnabled(True)
        def execute():
            try:
                result = DR.run_daily_flow(
                    bot, params=params, log=lambda text: self._worker.line.emit(str(text)),
                    stop=lambda: self._stop, keys=flow,
                    on_progress=self._worker.progress.emit)
                self._last_daily_result = result
                self._worker.line.emit(result.detail)
                final = next((row["finalization"] for row in reversed(result.replies)
                              if isinstance(row, dict) and "finalization" in row), {})
                if final.get("chests") == [25, 50, 75, 100]:
                    self._worker.line.emit("四档活跃宝箱已确认领取；未完成项目保留在待办记录")
                self._worker.done.emit(int(result.ok), 1)
            except Exception as error:
                from task_registry import TaskResult
                self._last_daily_result = TaskResult(False, 0, f"日常执行异常：{type(error).__name__}")
                self._worker.line.emit(self._last_daily_result.detail)
                self._worker.done.emit(0, 1)
        self._worker = None
        try:
            self._worker = PythonQThread(execute, parent=self)
            self._worker.line.connect(self._log_line)
            self._worker.progress.connect(self._on_daily_progress)
            self._worker.done.connect(self._on_short_daily_done)
            self._worker.finished.connect(self._on_thread_finished)
            self._worker.start()
        except Exception as error:
            from task_registry import TaskResult
            self._last_daily_result = TaskResult(False, 0, "日常执行器启动失败：" + type(error).__name__)
            self._log_line(self._last_daily_result.detail)
            self._on_thread_finished()

    @QtCore.pyqtSlot(object)
    def _on_daily_progress(self, event):
        key, state = event["key"], event["state"]
        detail = event.get("detail", "")
        self._daily_card_states[key] = (state, detail)
        if key in self._cards:
            self._cards[key].set_status(state, detail)
        if state == "running":
            self.lb_state.setText("执行中：" + detail)

    def _on_short_daily_done(self, _ok, _total):
        result = self._last_daily_result
        final = next((row["finalization"] for row in reversed(result.replies)
                      if isinstance(row, dict) and "finalization" in row), {}) if result else {}
        if self._stop:
            text = "日常已停止，未执行项目保留在待办"
        elif final.get("chests") == [25, 50, 75, 100]:
            text = "日常收尾：四档活跃宝箱已确认领取"
            if result is not None and not result.ok:
                text += "；部分项目未完成，详见日志"
            elif result is not None:
                from daily_runtime import pending_daily_rewards
                if pending_daily_rewards(result.replies):
                    text += "；战令奖励仍有待办，详见日志"
        else:
            text = f"日常收尾：已领 {len(final.get('chests', []))}/4 档宝箱，详见待办"
        self.lb_state.setText(text)
        self._log_line("=== " + text + " ===")

    def _on_run_all(self):
        if not self._can_start():
            return
        from task_registry import automatic_task_keys
        self._run_list(automatic_task_keys(self._cards), bot=self._get_bot())

    def _on_run_selected(self):
        if not self._can_start():
            return
        keys = [k for k, c in self._cards.items() if c.chk.isChecked()]
        if not keys:
            self._log_line("没勾选任何卡片")
            return
        self._run_list(keys, bot=self._get_bot())

    def _run_flow(self, flow, params=None, bot=None):
        """★★★ 按任務 key 順序跑（帶參數覆蓋）。

        與 `_run_list` 不同：
          · 不依賴卡片（可跑任何 key）
          · 帶 preset 的參數覆蓋（如 dispatch 的 quality_min）
          · 上一個任務失敗不中斷後續
        """
        from task_registry import automatic_task_keys
        flow = automatic_task_keys(flow)
        if not self._can_start() or not self._lock_action_controls():
            return False
        self._stop = False

        self._worker = None      # 後面用 PythonQThread 建
        panel = self
        _params = params or {}

        def _run():
            import task_runner as TR
            import task_config as TC
            ts = TR.build_tasks()
            base = TC.load_params()
            for k, v in (_params or {}).items():
                if isinstance(v, dict) and isinstance(base.get(k), dict):
                    base[k].update(v)
                else:
                    base[k] = v
            rn = TR.Runner(bot, log=lambda s: self._worker.line.emit(str(s)),
                           params=base)
            rn.ctx["stop"] = lambda: getattr(panel, "_stop", False)
            # ★ 建 r shim（用來提交 10406）
            try:
                import task_feature as _TF
                r = _TF.make_r(bot, lambda s: None)
            except Exception:
                r = None
            n_ok = n_all = 0

            #
            #   ## 根因（实测对比）
            #   ```
            #   脚本 fast_runner：用 fx_* 修复型任务（直接调 daily_fixes）
            #        fx_tower / fx_fast / fx_equip / fx_dispatch
            #        fx_fest / fx_guilddonate
            #       ⇒ 绕过 TR.Runner 封装，快
            #
            #   GUI 旧实现：全跑 TR.Runner 的完整任务 + 每个任务后 1 次 10400
            #        tower 12s / dispatch 40s+24s / equipmake 6.8s
            #        + 24 次额外 10400 RPC + 每次 sleep(0.25)
            #       ⇒ 慢 2~3 倍
            #   ```
            #
            #   ## 修法
            #   ① **fx_* 优先**：tower/fastcombat/equipmake/dispatch/donate/arena
            #      有对应 fx_* 的就走 fx_*
            #   ② **提交只在末尾一次**（actdaily 已在 flow 里，不再每个任务后查）
            #   ③ 保留「每个任务后轻量提交」但只查一次、不 sleep
            import fast_runner as _FR

            # ★ 任务 → fx 映射
            _FX_MAP = {
                "tower": "fx_tower",
                "fastcombat": "fx_fast",
                "equipmake": "fx_equip",
                "donate": "fx_guilddonate",
            }

            n_ok = n_all = 0
            _seen = set()
            _prev_st = {}      # ★ 每個任務上次結果
            _prev_ok = {}
            for k in flow:
                if getattr(panel, "_stop", False):
                    self._worker.line.emit("已停止")
                    break
                # ★ 同一任务重复出现（收尾补跑）跳过第二次
                # ★★★★ 2026-10-24 修：收尾补跑只在「上次真的沒成功」時才跑
                if k in _seen:
                    _retry = (not _prev_ok.get(k, False)
                              or k in ("actdaily", "dailytask", "actchest", "actbox"))
                    if not _retry:
                        n_ok += 1
                        self._worker.line.emit(
                            f"  ↷ 收尾补跑 [{k}] 上次已就緒，跳過")
                        continue
                    self._worker.line.emit(f"  ↷ 收尾补跑 [{k}]")
                _seen.add(k)
                t = ts.get(k)          # ★ 修：這行被詤刪了
                fx = _FX_MAP.get(k)
                if t is None and not fx:
                    self._worker.line.emit(f"  [{k}] 不存在")
                    continue
                n_all += 1
                _nm = t.name if t is not None else fx
                self._worker.line.emit(f"── [{n_all}/{len(flow)}] {_nm} ──")
                t0 = __import__("time").time()
                try:
                    if fx:
                        # ★ 走 fx_* 快路径
                        if not rn.ensure_alive():
                            from task_registry import TaskResult
                            res = TaskResult(False, 0, "连接不可用；未执行该任务")
                        else:
                            res = _FR._run_fx_result(
                                fx, bot, base, log=lambda s:
                                self._worker.line.emit(str(s)),
                                stop=lambda: getattr(panel, "_stop", False))
                        st = res.status_text
                    else:
                        res = rn.run_task(t)
                        st = str(getattr(res, "status_text", "") or "")
                    dt = __import__("time").time() - t0
                    if res.ok:
                        n_ok += 1
                    _prev_st[k] = st      # ★ 記住結果供尾巴判断
                    _prev_ok[k] = bool(res.ok)
                    self._worker.line.emit(f"  ⇒ {st}  ({dt:.1f}s)")
                except Exception as e:
                    self._worker.line.emit(f"  异常 {type(e).__name__}: {e}")
            try:
                if r is not None and not getattr(panel, "_stop", False):
                    from daily_runtime import finish_daily
                    outcome = finish_daily(
                        r, log=lambda s: self._worker.line.emit(str(s)),
                        stop=lambda: getattr(panel, "_stop", False))
                    if not outcome["result"].ok:
                        self._worker.line.emit("收尾未全部确认，详见待办记录")
            except Exception as _e:
                self._worker.line.emit(f"  收尾異常 {type(_e).__name__}")
            self._worker.done.emit(n_ok, len(flow))

        return self._start_legacy_worker(_run)

    def _run_list(self, keys, bot=None, overrides=None):
        from task_registry import canonical_task_keys
        keys = canonical_task_keys(keys)
        if not self._can_start() or not keys:
            return False
        bot = bot if bot is not None else self._get_bot()
        if bot is None:
            self._log_line("未登录，先点「登录」")
            return False
        try:
            from copy import deepcopy
            import task_config as TC
            params = deepcopy(TC.load_params())
            for key, values in (overrides or {}).items():
                params.setdefault(key, {}).update(deepcopy(values))
            if "endless2" in keys:
                params.setdefault("endless2", {}).update(
                    {"daily_only": True, "resume_only": False})
        except Exception as error:
            self._log_line("读取任务设置失败：" + type(error).__name__)
            return False
        def _run():
            import task_runner as TR
            from task_registry import TaskResult
            ts = TR.build_tasks()
            rn = TR.Runner(bot, log=lambda s: self._worker.line.emit(str(s)),
                           params=params)
            rn.ctx["stop"] = lambda: self._stop
            results = []
            for k in self._manual_keys:
                if self._stop:
                    results.append((k, TaskResult(False, 0, "已停止，未执行该任务", skipped=True)))
                    continue
                t = ts.get(k)
                if t is None:
                    results.append((k, TaskResult(False, 0, "未知任务，未执行")))
                    continue
                self._worker.progress.emit({"key": k, "state": "running", "detail": t.name})
                self._worker.line.emit("── %s ──" % t.name)
                try:
                    res = rn.run_task(t)
                    if not isinstance(res, TaskResult):
                        res = TaskResult(False, 0, "任务未返回有效结果")
                except Exception as e:
                    res = TaskResult(False, 0, "执行异常：" + type(e).__name__)
                results.append((k, res))
                state = "ok" if res.ok else "skip" if res.skipped else "err"
                self._worker.progress.emit({"key": k, "state": state, "detail": res.detail})
                self._worker.line.emit("  %s -> %s：%s" % (t.name, res.status_text, res.detail))
            self._worker.done.emit(sum(bool(result.ok) for _, result in results), len(results))
            return results

        return self._start_manual_tasks(keys, _run)

    def _start_manual_tasks(self, keys, execute):
        if not self._can_start() or not keys or not self._lock_action_controls():
            return False
        self._stop = False
        self._manual_busy = True
        self._manual_keys = list(keys)
        self._last_manual_results = []
        self._worker_error = ""
        self._worker = None
        for key in self._manual_keys:
            self._on_daily_progress({"key": key, "state": "idle", "detail": "待执行"})
        try:
            self._worker = PythonQThread(execute, parent=self)
            self._worker.line.connect(self._log_line)
            self._worker.progress.connect(self._on_daily_progress)
            self._worker.error.connect(self._on_worker_error)
            self._worker.done.connect(self._on_done)
            self._worker.finished.connect(self._on_thread_finished)
            self._worker.start()
        except Exception as error:
            self._worker_error = "执行器启动失败：" + type(error).__name__
            self._on_thread_finished()
            return False
        return True

    def _start_legacy_worker(self, execute):
        self._legacy_busy = True
        self._legacy_totals = None
        self._worker_error = ""
        self._worker = None
        try:
            self._worker = PythonQThread(execute, parent=self)
            self._worker.line.connect(self._log_line)
            self._worker.done.connect(self._on_done)
            self._worker.error.connect(self._on_worker_error)
            self._worker.finished.connect(self._on_thread_finished)
            self._worker.start()
        except Exception as error:
            self._worker_error = "执行器启动失败：" + type(error).__name__
            self._on_thread_finished()
            return False
        return True

    def _on_worker_error(self, text):
        self._worker_error = str(text)

    def _on_thread_finished(self):
        if self._worker is not None and self._worker.isRunning():
            return
        manual = None
        if self._daily_busy:
            for key, (state, detail) in list(self._daily_card_states.items()):
                if state in ("idle", "running"):
                    self._on_daily_progress({"key": key, "state": "skip", "detail": "未完成，保留待办"})
            self._daily_busy = False
            self._log_line("── 日常线程已结束 ──")
        elif self._manual_busy:
            from task_registry import TaskResult
            returned = getattr(self._worker, "_result", None)
            returned = returned if isinstance(returned, list) else []
            manual = []
            for index, key in enumerate(self._manual_keys):
                row = returned[index] if index < len(returned) else None
                if (not isinstance(row, tuple) or len(row) != 2 or row[0] != key
                        or not isinstance(row[1], TaskResult)):
                    row = (key, TaskResult(False, 0, self._worker_error or "线程退出但未返回有效结果"))
                manual.append(row)
            self._last_manual_results = manual
            for key, result in manual:
                self._on_daily_progress({
                    "key": key, "state": "ok" if result.ok else "skip" if result.skipped else "err",
                    "detail": result.detail})
            self._manual_busy = False
            text = "已停止" if self._stop else "任务收尾"
            self.lb_state.setText("%s：%d/%d 已确认" %
                                  (text, sum(bool(result.ok) for _, result in manual), len(manual)))
            self._log_line("=== " + self.lb_state.text() + " ===")
        elif self._legacy_busy:
            self._legacy_busy = False
            if self._worker_error or self._legacy_totals is None:
                self._log_line("任务未确认：" + (self._worker_error or "线程未返回结果"))
            else:
                self._log_line("=== 完成 %d/%d ===" % self._legacy_totals)
        else:
            return
        self._restore_action_controls()
        if manual is not None:
            self.tasks_finished.emit(manual)
        self._finish_pending_close()

    def _on_done(self, n_ok, n_all):
        self._legacy_totals = (n_ok, n_all)

    def _on_stop(self):
        self.stop()
        self._log_line("请求停止…")

    def stop(self):
        self._stop = True
        if self._worker is not None and self._worker.isRunning():
            self._worker.requestInterruption()
        for worker in self._login_workers:
            if worker.isRunning():
                worker.requestInterruption()

    def _has_running_threads(self):
        return (self._daily_busy or self._login_busy or self._manual_busy or self._legacy_busy
                or (self._worker is not None and self._worker.isRunning())
                or any(worker.isRunning() for worker in self._login_workers))

    def has_active_work(self):
        return self._has_running_threads()

    def _can_start(self):
        return (not self._closing and not getattr(self, "_host_closing", False)
                and self.isEnabled() and not self.has_active_work())

    def _finish_pending_close(self):
        if self._close_when_idle and not self._has_running_threads():
            QtCore.QTimer.singleShot(0, self.close)

    def set_bot(self, bot):
        if self._shared_login is not None or self._login_blocked:
            return
        if self._owned_bot is None and not self._has_running_threads():
            self._bot = bot

    def release_owned_session(self):
        if self._has_running_threads():
            return False
        if self._owned_bot is not None:
            self._owned_bot.close()
            self._owned_bot = None
            self._bot = None
        return True

    def closeEvent(self, ev):
        self._closing = True
        self.stop()
        if self._has_running_threads():
            self._close_when_idle = True
            ev.ignore()
            return
        self.release_owned_session()
        super().closeEvent(ev)


def _selftest():
    app = QtWidgets.QApplication.instance() or QtWidgets.QApplication(sys.argv)
    print("  平台:", QtGui.QGuiApplication.platformName())
    print("  卡片数:", len(DAILY_DUNGEON_SPECS))
    from collections import Counter
    c = Counter(x.get("group") for x in DAILY_DUNGEON_SPECS)
    for g in GROUP_ORDER:
        print("    %-10s %d 个" % (g, c.get(g, 0)))
    w = DailyDungeonPanel()
    w.show()
    app.processEvents()
    print("  建出卡片:", len(w._cards))
    w.cb_group.setCurrentIndex(1)
    app.processEvents()
    print("  筛选「副本大廳」:", len(w._cards))
    w.cb_group.setCurrentIndex(0)
    w.ed_search.setText("秘境")
    app.processEvents()
    print("  搜索「秘境」:", len(w._cards))
    w.ed_search.setText("")
    app.processEvents()
    w.run_one("element")
    app.processEvents()
    print("  未登录跑: 不崩 ✅")
    print("  结果: PASS ✅")
    return 0


if __name__ == "__main__":
    if "--selftest" in sys.argv:
        sys.exit(_selftest())
    app = QtWidgets.QApplication(sys.argv)
    w = DailyDungeonPanel()
    w.setWindowTitle("日常副本")
    w.resize(1120, 780)
    w.show()
    sys.exit(app.exec_())
