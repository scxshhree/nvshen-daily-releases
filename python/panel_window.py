#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""面板容器 + 主窗口 —— 把 4 个只读查询面板塞进一个独立窗口。

## 用法

```bash
python panel_window.py                     # 打开窗口（账号从账号池下拉选）
python panel_window.py --status            # 只打印 4 个面板的导入结果，不开窗
python panel_window.py -a 账号 -p 密码 --autologin
python panel_window.py --selftest          # 无头自检（构建窗口后自动退出）
```

## 结构

```
┌─ GamePanels(QMainWindow) ───────────────────────────────────────┐
│ 账号[▾] 密码[____] 渠道[▾] 区服[____] [登录][断开][刷新]  ● 状态 │
├─ QTabWidget ────────────────────────────────────────────────────┤
│  伙伴 │ 背包 │ 排行榜 │ 角色                                    │
│  （任一面板模块缺失 → 该页签显示「未就绪」占位，不影响其它页）    │
├─ 日志（QPlainTextEdit，只读）────────────────────────────────────┤
└──────────────────────────────────────────────────────────────────┘
```

## 依赖约定（4 个面板并行开发，可能还没生成；实测签名也不完全一致）

约定签名是 `PanelClass(bot_getter=None, parent=None)`：
    · `bot_getter` 是无参函数，返回当前 bot（可能是 None）
    · 有 `.refresh()` 方法
    · 是 `QtWidgets.QWidget` 子类

但实际落地的面板有几种变体（实测），这里全部兼容：
    · `PartnerPanel(bot_getter=None, parent=None)`            ← 标准约定
    · `BagPanel(bot_getter=None, parent=None, log=None)`      ← 多一个 log
    · `RankPanel(owner=None, parent=None, bot=None, log=None)`← 老式 owner（读 owner.get_bot()）
    · `RolePanel(r=None, info=None, parent=None)`             ← 直接吃读取器 r
  刷新入口也不统一：`refresh()` / `refresh_all()` 都试。

⇒ 全部**可选导入**：`_try_panel()` 失败只返回 None + 记下原因，
  调用方换成一个带 `.refresh()` 的占位 QWidget，整个窗口照常可用。
⇒ 实例化靠 `inspect.signature` 按**参数名**装配（`_OwnerProxy` 兜 owner 形态）。

## 只读原则

这个窗口只做 **登录 → 收包 → 填表格**，不发任何改变游戏状态的分包，
不加载美术资源（无贴图/无动画），内存占用远小于游戏本体。
"""
import inspect
import json
import os
import sys
import traceback

# ★ 与仓内其它模块一致的路径处理（EXE 冻结环境也能用）
try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录，可写）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
except Exception:
    pass

from PyQt5 import QtCore, QtGui, QtWidgets  # noqa: E402

# ======================================================================
# 4 个面板的规格（顺序即页签顺序）
# ======================================================================
PANEL_SPECS = [
    # 2026-10-19 统一整理（多子代理并发写入，已去重）
    ("伙伴", "panel_partner", "PartnerPanel"),
    ("背包", "panel_bag", "BagPanel"),
    ("排行榜", "panel_rank", "RankPanel"),
    ("角色", "panel_role", "RolePanel"),
    ("宝石", "gem_panel", "GemOccupyPanel"),
    ("副本", "panel_dungeon", "DungeonPanel"),
    ("公会", "panel_guild", "GuildPanel"),
    ("邮件商店", "panel_mail_shop", "MailShopPanel"),
    ("家园公会战", "panel_home_guildwar", "HomeGuildWarPanel"),
    ("PVP", "panel_pvp", "PvpPanel"),
    ("兑换", "panel_exchange", "ExchangePanel"),
    ("圣器", "panel_halidom", "HalidomPanel"),
    ("装备", "panel_equip", "EquipPanel"),
    # ★★★ 2026-10-19：日常副本面板（副本大廳 9 格 + 活動玩法）
    #   用户要求：「记得把这些都丢进 gui 里面，
    #   都是日常啊这些，然后星际开阔和陨落迷宫也是」
    ("★ 日常副本", "panel_daily_dungeon", "DailyDungeonPanel"),
]

# 导入失败原因（模块名 -> "TypeError: xxx"），供 --status / 占位页显示
_PANEL_ERRORS = {}

DEFAULT_SRV = "ns_471"


# ======================================================================
# 一、可选导入
# ======================================================================
def _try_panel(mod, cls, tab_name=None):
    """可选导入一个面板类。

    成功 → 返回类对象；失败 → 返回 None，并把原因记到 `_PANEL_ERRORS`。

    参数：
        mod       模块名（如 "panel_partner"）
        cls       类名（如 "PartnerPanel"）
        tab_name  页签显示名，只用于日志可读性
    """
    label = tab_name or mod
    try:
        m = __import__(mod, fromlist=[cls])
    except Exception as e:
        msg = f"模块 {mod} 未就绪：{type(e).__name__}: {e}"
        _PANEL_ERRORS[mod] = msg
        return None
    try:
        obj = getattr(m, cls)
    except Exception as e:
        msg = f"{mod} 里没有 {cls}：{type(e).__name__}: {e}"
        _PANEL_ERRORS[mod] = msg
        return None
    # 面板必须是 QWidget 子类（否则 QTabWidget.addTab 会直接抛 TypeError）
    try:
        if not (isinstance(obj, type) and issubclass(obj, QtWidgets.QWidget)):
            raise TypeError(f"{cls} 不是 QtWidgets.QWidget 子类")
    except TypeError as e:
        _PANEL_ERRORS[mod] = str(e)
        return None
    _PANEL_ERRORS.pop(mod, None)
    return obj


def panel_status():
    """探测 4 个面板的导入结果（不需要 QApplication）。

    返回 {模块名: {"tab": 页签, "cls": 类名, "ok": bool, "detail": str}}
    """
    out = {}
    for tab, mod, cls in PANEL_SPECS:
        klass = _try_panel(mod, cls, tab)
        out[mod] = {
            "tab": tab,
            "cls": cls,
            "ok": klass is not None,
            "detail": "OK" if klass is not None else _PANEL_ERRORS.get(mod, "未知"),
        }
    return out


class _Placeholder(QtWidgets.QWidget):
    """面板模块缺失 / 构造失败时的占位页。

    ★ 关键：它**也有 `.refresh()`** —— 否则 `refresh_all()` 遍历时会
      AttributeError，一个面板没做好就把整个刷新流程带崩。
    """

    def __init__(self, mod, cls, err, tab_name=None, parent=None):
        super().__init__(parent)
        self.mod = mod
        self.cls = cls
        self.err = err
        v = QtWidgets.QVBoxLayout(self)
        v.setContentsMargins(24, 24, 24, 24)
        title = QtWidgets.QLabel(f"「{tab_name or mod}」页未就绪")
        title.setAlignment(QtCore.Qt.AlignCenter)
        title.setStyleSheet("font-size:16px;font-weight:bold;color:#e8710a;")
        body = QtWidgets.QLabel(
            f"模块 {mod} 未就绪：{err}\n\n"
            f"需要提供 {mod}.{cls}（QWidget 子类，签名 "
            f"{cls}(bot_getter=None, parent=None)，带 .refresh()）。\n"
            f"其它页签不受影响。")
        body.setAlignment(QtCore.Qt.AlignCenter)
        body.setWordWrap(True)
        body.setStyleSheet("color:#8b949e;")
        v.addStretch(1)
        v.addWidget(title)
        v.addWidget(body)
        v.addStretch(1)

    def refresh(self):
        """占位页无需刷新（保持接口一致）。"""
        return None


class _OwnerProxy(object):
    """给「老式 owner 面板」用的容器代理（owner.get_bot() / owner.log）。

    ★ 真实面板实测到的两种签名：
        PartnerPanel(bot_getter=None, parent=None)                    ← 新约定
        RankPanel(owner=None, parent=None, bot=None, log=None)        ← 老约定
      老约定读 `owner.get_bot()` / `owner.log`，所以这里造个同形状的壳。
    """

    def __init__(self, get_bot=None, get_r=None, log=None):
        self._get_bot = get_bot or (lambda: None)
        self._get_r = get_r or (lambda: None)
        self.log = log or (lambda s: None)

    # ---- 各面板可能用到的方法名 ----
    def get_bot(self):
        return self._get_bot()

    def bot_getter(self):
        return self._get_bot()

    def get_r(self):
        return self._get_r()

    def r_getter(self):
        return self._get_r()

    @property
    def bot(self):
        return self._get_bot()

    @property
    def r(self):
        return self._get_r()


def _instantiate(klass, owner, parent=None):
    """按面板约定实例化；兼容 `bot_getter` / `owner` / `r` 三种签名。

    ★ 用 `inspect.signature` 按**参数名**挑值，而不是「先乱传再靠 TypeError 兜」——
      后者会把面板 `__init__` 内部的 TypeError 误判成签名不匹配，从而静默降级。
    """
    try:
        params = [p for p in inspect.signature(klass.__init__).parameters.values()
                  if p.name != "self"]
    except (TypeError, ValueError):
        params = []
    # ★ 常量在 inspect.Parameter 上（不是实例属性，写 p.KIND_VAR_KEYWORD 会 AttributeError）
    var_kw = any(p.kind == inspect.Parameter.VAR_KEYWORD for p in params)
    names = {p.name for p in params}

    kw = {}
    if var_kw or "bot_getter" in names:
        kw["bot_getter"] = owner.get_bot
    if var_kw or "get_bot" in names:
        kw["get_bot"] = owner.get_bot
    if var_kw or "owner" in names:
        kw["owner"] = owner
    if var_kw or "r" in names:
        kw["r"] = owner.get_r()
    if var_kw or "parent" in names:
        kw["parent"] = parent
    if var_kw or "log" in names:
        kw["log"] = owner.log

    try:
        return klass(**kw)
    except TypeError:
        # 兜底：只传 bot_getter / 什么都不传（老面板或自定义签名）
        for args in ((owner.get_bot,), (owner,), ()):
            try:
                return klass(*args)
            except TypeError:
                continue
        raise


def make_panel(mod, cls, tab_name, owner, parent=None):
    """造一个面板控件；失败返回占位页。返回 (widget, ok, detail)。"""
    log = owner.log
    klass = _try_panel(mod, cls, tab_name)
    if klass is None:
        err = _PANEL_ERRORS.get(mod, "未知原因")
        return _Placeholder(mod, cls, err, tab_name, parent), False, err
    try:
        w = _instantiate(klass, owner, parent)
    except Exception as e:
        err = f"构造失败 {type(e).__name__}: {e}"
        _PANEL_ERRORS[mod] = err
        try:
            log(f"[面板] ❌ {tab_name} {err}")
            log(traceback.format_exc()[-500:])
        except Exception:
            pass
        return _Placeholder(mod, cls, err, tab_name, parent), False, err
    if not hasattr(w, "refresh"):
        log(f"[面板] ⚠️ {tab_name} 没有 .refresh()，刷新时跳过")
    return w, True, "OK"


# ======================================================================
# 二、账号池
# ======================================================================
def _read_json(path):
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    except Exception:
        return None


def _pool_from_account_dialog():
    """优先用已有的账号管理模块（accounts_saved.json）。"""
    try:
        import account_dialog as AD
        lst = AD.load_accounts() or []
    except Exception:
        return []
    out = []
    for a in lst:
        if not isinstance(a, dict):
            continue
        acc = str(a.get("account") or "").strip()
        if not acc:
            continue
        out.append({
            "account": acc,
            "password": str(a.get("password") or ""),
            "channel": a.get("channel") or None,
            "srv": a.get("srv") or None,
            "note": a.get("note") or "",
            "enabled": a.get("enabled", True),
            "primary_role": a.get("primary_role"),
            "source": "accounts_saved.json",
        })
    return out


def _pool_from_all_roles():
    """all_roles.json：{账号: {channel, roles: [{srv, name, lev, rid}]}}（无密码）。"""
    p = os.path.join(HERE, "all_roles.json")
    d = _read_json(p)
    if not isinstance(d, dict):
        return []
    out = []
    for acc, v in d.items():
        if not isinstance(v, dict):
            continue
        roles = v.get("roles") or []
        srv = None
        if roles and isinstance(roles[0], dict):
            srv = roles[0].get("srv")
        out.append({
            "account": str(acc),
            "password": "",
            "channel": v.get("channel") or None,
            "srv": srv,
            "note": f"all_roles.json（{len(roles)} 角色，无密码）",
            "enabled": True,
            "source": "all_roles.json",
        })
    return out


def _pool_from_account_list():
    """account_list.json：{账号: 密码} 的扁平表。"""
    d = _read_json(os.path.join(HERE, "account_list.json"))
    if not isinstance(d, dict):
        return []
    out = []
    for acc, pw in d.items():
        out.append({
            "account": str(acc),
            "password": str(pw or ""),
            "channel": None,
            "srv": None,
            "note": "account_list.json",
            "enabled": True,
            "source": "account_list.json",
        })
    return out


def _pool_from_task_config():
    """task_config 里的账号池（未来可能在 params 里加；现在多半没有）。

    只认这几种形状，认不出就返回空表：
        params["accounts"]      = [{"account":..,"password":..}, ...]
        params["account_pool"]  = 同上
        params["account"]       = "账号"（单账号，密码取 params["password"]）
        params["账号"]          = 同上
    """
    try:
        import task_config as TC
        params = TC.load_params() or {}
    except Exception:
        return []
    if not isinstance(params, dict):
        return []
    cands = []
    for key in ("accounts", "account_pool", "账号池", "account_list"):
        v = params.get(key)
        if isinstance(v, list):
            cands = v
            break
        if isinstance(v, dict):
            cands = [dict(account=k, **(x if isinstance(x, dict) else
                                      {"password": x}))
                     for k, x in v.items()]
            break
    out = []
    for a in cands:
        if not isinstance(a, dict):
            continue
        acc = str(a.get("account") or a.get("user") or "").strip()
        if not acc:
            continue
        out.append({
            "account": acc,
            "password": str(a.get("password") or a.get("pwd") or ""),
            "channel": a.get("channel"),
            "srv": a.get("srv") or a.get("srv_id"),
            "note": a.get("note") or "task_config",
            "enabled": a.get("enabled", True),
            "source": "task_config",
        })
    if out:
        return out
    # 单账号形态
    acc = str(params.get("account") or params.get("账号") or "").strip()
    if acc:
        return [{"account": acc,
                 "password": str(params.get("password")
                                 or params.get("密码") or ""),
                 "channel": params.get("channel"),
                 "srv": params.get("srv") or params.get("srv_id"),
                 "note": "task_config",
                 "enabled": True,
                 "source": "task_config"}]
    return []


def load_account_pool():
    """合并所有来源的账号池（按账号名去重，先到先得、缺字段互补）。

    优先级：accounts_saved.json（带密码）→ task_config → all_roles.json
            → account_list.json
    """
    if os.path.exists(os.path.join(HERE, "accounts_saved.json")):
        return [row for row in _pool_from_account_dialog() if row.get("enabled", True)]
    merged = {}
    for src in (_pool_from_account_dialog(), _pool_from_task_config(),
                _pool_from_all_roles(), _pool_from_account_list()):
        for e in src:
            acc = e["account"]
            cur = merged.get(acc)
            if cur is None:
                merged[acc] = e
                continue
            # 已有条目：补空字段，不覆盖
            for k in ("password", "channel", "srv"):
                if not cur.get(k) and e.get(k):
                    cur[k] = e[k]
    out = list(merged.values())
    out.sort(key=lambda x: x["account"].lower())
    return out


def default_srv():
    """默认区服：config.json 的 srv_id → ns_471。"""
    cfg = _read_json(os.path.join(HERE, "config.json"))
    if isinstance(cfg, dict) and cfg.get("srv_id"):
        return str(cfg["srv_id"])
    return DEFAULT_SRV


def pick_role(roles, srv_id=None):
    """从角色表里挑一个：同区服最高等级 → 全服最高等级 → 第一个。"""
    roles = [r for r in (roles or []) if isinstance(r, dict)]
    if not roles:
        return None

    def lev(r):
        try:
            return int(r.get("lev") or 0)
        except Exception:
            return 0

    if srv_id:
        same = [r for r in roles if r.get("srv_id") == srv_id
                or r.get("srv") == srv_id]
        if same:
            return max(same, key=lev)
    return max(roles, key=lev)


# ======================================================================
# 三、登录 / 进服（同步逻辑，GUI 里跑在 QThread 中）
# ======================================================================
def login_and_connect(account, password, channel=None, srv=None, log=print, role_binding=None):
    """OfflineLogin → fetch_roles(srv) → connect(role)，返回 (bot, ol, roles, role)。

    失败抛异常（消息里带 OfflineLogin.last_error，方便界面直接显示）。
    """
    from offline_login3 import OfflineLogin

    acc = str(account or "").strip()
    if not acc:
        raise ValueError("账号为空")
    if role_binding is None:
        from account_dialog import load_accounts
        matched = [row for row in load_accounts() if row.get("account") == acc
                   and (row.get("channel") or "gjx") == (channel or "gjx")]
        if len(matched) == 1:
            role_binding = matched[0].get("primary_role")
    srv_id = (role_binding or {}).get("srv_id") or str(srv or "").strip() or default_srv()
    log(f"[登录] {acc} → {srv_id}")

    ol = OfflineLogin(acc, password or "", log=log, channel=channel)
    try:
        log(f"[渠道] {ol.ch.name_cn}（{ol.ch.id} · {ol.ch.package}）")
    except Exception:
        pass

    try:
        roles = ol.fetch_roles(srv_id) or []
        if not roles:
            msg = getattr(ol, "last_error", "") or "没拿到角色（检查账号/密码/网络）"
            raise RuntimeError(msg)
        from saved_role_account import select_primary_role
        role = select_primary_role(roles, role_binding)
        bot = ol.connect(role, role.get("srv_id") or srv_id)
        if not bot or not getattr(bot, "cli", None):
            raise RuntimeError("进服失败（角色可能已在别处登录）")
    except Exception:
        pending = getattr(ol, "_pending_cli", None)
        if pending is not None:
            pending.close()
        raise
    log(f"[进服] ✅ {role.get('name')} @ {role.get('srv_id') or srv_id} "
        f"rid={role.get('rid')}")
    return bot, ol, roles, role


def make_reader(bot, log=print):
    """task_feature.make_r(bot, log) → r（面板若需要原始读取器则复用）。"""
    try:
        import task_feature as TF
        return TF.make_r(bot, log)
    except Exception as e:
        log(f"[读取器] ⚠️ make_r 失败 {type(e).__name__}: {e}")
        return None


def shared_panel_login(panel, account, channel, binding, owned_bot=None):
    """Resolve parent/sibling sessions before a child starts a new SDK login."""
    host = panel.window()
    resolver = getattr(host, "resolve_shared_login", None)
    from saved_role_account import shared_login_session
    getter = getattr(panel, "bot_getter", None)
    parent_bot = getter() if callable(getter) else None
    existing = (resolver(account, channel, binding) if callable(resolver) else
                shared_login_session([owned_bot, parent_bot], account, channel, binding))
    if existing is not None and existing is not owned_bot and existing is not parent_bot:
        raise RuntimeError("该账号已在其它窗口连接，请先在那里断开，未重复登录")
    return existing


def shared_panel_bot(panel):
    """A borrowed login follows only its pinned parent identity, never another account."""
    from saved_role_account import shared_login_session
    getter = getattr(panel, "bot_getter", None)
    try:
        return shared_login_session([getter() if callable(getter) else None], *panel._shared_login)
    except RuntimeError:
        return None


# ======================================================================
# 四、登录线程
# ======================================================================
class LoginWorker(QtCore.QThread):
    """登录 + 进服 + 造 r，全在子线程跑，避免界面卡死。

    signals:
        log_line(str)                       一行日志
        bot_ready(object, object, object, object)   bot, ol, r, role
        failed(str)                         失败原因
    """
    log_line = QtCore.pyqtSignal(str)
    bot_ready = QtCore.pyqtSignal(object, object, object, object)
    failed = QtCore.pyqtSignal(str)

    def __init__(self, account, password, channel=None, srv=None, parent=None, role_binding=None):
        super().__init__(parent)
        self.account = account
        self.password = password
        self.channel = channel
        self.srv = srv
        self.role_binding = role_binding

    def log(self, s):
        self.log_line.emit(str(s))

    def run(self):
        try:
            if self.isInterruptionRequested():
                self.failed.emit("已停止登录")
                return
            bot, ol, _roles, role = login_and_connect(
                self.account, self.password, self.channel, self.srv,
                log=self.log, role_binding=self.role_binding)
            if self.isInterruptionRequested():
                bot.close()
                self.failed.emit("已停止登录")
                return
            r = make_reader(bot, self.log)
            self.bot_ready.emit(bot, ol, r, role)
        except Exception as e:
            try:
                self.log(traceback.format_exc()[-800:])
            except Exception:
                pass
            self.failed.emit(f"{type(e).__name__}: {e}")


# ======================================================================
# 五、主窗口
# ======================================================================
class GamePanels(QtWidgets.QMainWindow):
    """游戏数据查询窗口 —— 协议驱动，不加载美术资源。

    ## 设计（用户要求）
    > 「能用自己的界面完美复刻游戏所有功能了没，
    >   这样的话也不怎么吃资源吧应该，
    >   毕竟又不加载美术啥的，就是发发包返回文字」

    ⇒ 这个窗口只做**只读查询**：登录 → 收包 → 填表格。
      不含美术、不含战斗动画，内存占用 < 100MB。
    """

    refresh_finished = QtCore.pyqtSignal(list)

    def __init__(self, account=None, password=None, channel=None, srv=None,
                 autologin=False, session_provider=None):
        super().__init__()
        # ---- 状态 ----
        self._bot = None
        self._ol = None
        self._r = None
        self._role = None
        self._worker = None
        self._owns_bot = False
        self._pending_login = False
        self._login_result = None
        self._closing = False
        self._closed = False
        self._refreshing = False
        self._refresh_item_running = False
        self._refresh_panel = None
        self._refresh_queue = []
        self._refresh_errors = []
        self._refresh_controls = []
        self._session_worker = None
        self._panel_operation = None
        self._panel_controls = []
        self._panel_tabs = []
        self._session_provider = session_provider
        self._close_timer = QtCore.QTimer(self)
        self._close_timer.setSingleShot(True)
        self._close_timer.timeout.connect(self.close)
        self.accounts = load_account_pool()
        # 页签名 -> (ok, detail)；--status 与标题都读它
        self.panel_status = {}
        self.panels = []            # [(页签名, widget), ...]

        self.setWindowTitle("女神转生 · 数据查询面板")
        self.resize(1180, 780)
        self.setMinimumSize(900, 600)

        self._build()
        self._preselect(account, password, channel, srv)
        self._log_startup()
        if autologin:
            QtCore.QTimer.singleShot(200, self.do_login)

    # ------------------------------------------------------------------
    # 构建界面
    # ------------------------------------------------------------------
    def _build(self):
        central = QtWidgets.QWidget(self)
        self.setCentralWidget(central)
        v = QtWidgets.QVBoxLayout(central)
        v.setContentsMargins(10, 8, 10, 8)
        v.setSpacing(8)

        v.addWidget(self._build_top())

        split = QtWidgets.QSplitter(QtCore.Qt.Vertical, central)
        split.addWidget(self._build_tabs())
        split.addWidget(self._build_log())
        split.setStretchFactor(0, 5)
        split.setStretchFactor(1, 1)
        split.setSizes([560, 160])
        v.addWidget(split, 1)

        self.lb_status = QtWidgets.QLabel("● 未登录")
        self.statusBar().addPermanentWidget(self.lb_status)
        self.statusBar().showMessage("就绪")

    def _build_top(self):
        box = QtWidgets.QGroupBox("登录")
        h = QtWidgets.QHBoxLayout(box)
        h.setContentsMargins(10, 8, 10, 8)
        h.setSpacing(6)

        h.addWidget(QtWidgets.QLabel("账号"))
        self.cb_account = QtWidgets.QComboBox()
        self.cb_account.setEditable(True)          # 支持手动输入
        self.cb_account.setMinimumWidth(200)
        self._fill_accounts()
        self.cb_account.currentIndexChanged.connect(self._on_account_changed)
        h.addWidget(self.cb_account)

        h.addWidget(QtWidgets.QLabel("密码"))
        self.ed_password = QtWidgets.QLineEdit()
        self.ed_password.setEchoMode(QtWidgets.QLineEdit.Password)
        self.ed_password.setMinimumWidth(130)
        self.ed_password.returnPressed.connect(self.do_login)
        h.addWidget(self.ed_password)

        h.addWidget(QtWidgets.QLabel("渠道"))
        self.cb_channel = QtWidgets.QComboBox()
        self.cb_channel.setMinimumWidth(120)
        for cid, label in _channel_choices():
            self.cb_channel.addItem(label, cid)
        h.addWidget(self.cb_channel)

        h.addWidget(QtWidgets.QLabel("区服"))
        self.ed_srv = QtWidgets.QLineEdit(default_srv())
        self.ed_srv.setFixedWidth(90)
        self.ed_srv.setToolTip("网关区服 id，如 ns_472（留空则用 config.json）")
        h.addWidget(self.ed_srv)

        self.btn_login = QtWidgets.QPushButton("登录")
        self.btn_login.setDefault(True)
        self.btn_login.clicked.connect(self.do_login)
        h.addWidget(self.btn_login)

        self.btn_logout = QtWidgets.QPushButton("断开")
        self.btn_logout.setEnabled(False)
        self.btn_logout.clicked.connect(self.do_logout)
        h.addWidget(self.btn_logout)

        self.btn_refresh = QtWidgets.QPushButton("刷新")
        self.btn_refresh.setToolTip("F5：刷新当前页")
        self.btn_refresh.clicked.connect(self.refresh_current)
        h.addWidget(self.btn_refresh)

        h.addStretch(1)
        self.lb_who = QtWidgets.QLabel("—")
        self.lb_who.setStyleSheet("color:#8b949e;")
        h.addWidget(self.lb_who)
        self.cb_account.editTextChanged.connect(self._on_account_text_changed)
        return box

    def _build_tabs(self):
        self.tabs = QtWidgets.QTabWidget()
        # 面板可能读 owner.get_bot() / owner.log / owner.r ⇒ 统一给它一个代理
        self._owner = _OwnerProxy(get_bot=self.bot_getter,
                                  get_r=self.r_getter, log=self.log)
        for tab, mod, cls in PANEL_SPECS:
            w, ok, detail = make_panel(mod, cls, tab, self._owner,
                                       parent=self.tabs)
            self.panel_status[mod] = (ok, detail)
            if not ok:
                self.log(f"[界面] {tab} 未加载：{detail}")
                w.deleteLater()
                continue
            self.panels.append((tab, w))
            self.tabs.addTab(w, tab.replace("★", "").strip())
        return self.tabs

    def _build_log(self):
        box = QtWidgets.QGroupBox("日志")
        v = QtWidgets.QVBoxLayout(box)
        v.setContentsMargins(8, 6, 8, 6)
        v.setSpacing(4)
        self.txt_log = QtWidgets.QPlainTextEdit()
        self.txt_log.setReadOnly(True)
        self.txt_log.setMaximumBlockCount(4000)
        self.txt_log.setLineWrapMode(QtWidgets.QPlainTextEdit.NoWrap)
        f = QtGui.QFontDatabase.systemFont(QtGui.QFontDatabase.FixedFont)
        f.setPointSize(9)
        self.txt_log.setFont(f)
        v.addWidget(self.txt_log, 1)
        row = QtWidgets.QHBoxLayout()
        row.addStretch(1)
        b_clear = QtWidgets.QPushButton("清空")
        b_clear.setFixedWidth(70)
        b_clear.clicked.connect(self.txt_log.clear)
        row.addWidget(b_clear)
        v.addLayout(row)
        return box

    def _fill_accounts(self):
        self.cb_account.blockSignals(True)
        self.cb_account.clear()
        for a in self.accounts:
            self.cb_account.addItem((a.get("primary_role") or {}).get("name")
                                   or a.get("note") or a["account"], a)
        if not self.accounts:
            self.cb_account.addItem("（账号池为空，请手动输入）", None)
        self.cb_account.blockSignals(False)

    def _on_account_changed(self, _idx=0):
        """换账号 → 密码 / 渠道 / 区服 跟着回填。"""
        a = self._entry()
        if not a:
            return
        self.ed_password.setText(a.get("password") or "")
        if a.get("channel"):
            i = self.cb_channel.findData(a["channel"])
            if i >= 0:
                self.cb_channel.setCurrentIndex(i)
        srv = (a.get("primary_role") or {}).get("srv_id") or a.get("srv")
        if srv:
            self.ed_srv.setText(str(srv))

    def _on_account_text_changed(self, text):
        if text != self.cb_account.itemText(self.cb_account.currentIndex()):
            self.ed_password.clear()

    def _entry(self):
        """当前选中的账号条目（dict）或 None。"""
        data = self.cb_account.currentData()
        index = self.cb_account.currentIndex()
        if isinstance(data, dict) and self.cb_account.currentText() == self.cb_account.itemText(index):
            return data
        # 用户手输的新账号
        text = self.cb_account.currentText().strip()
        if not text:
            return None
        for a in self.accounts:
            if a["account"] == text:
                return a
        return {"account": text, "password": self.ed_password.text(),
                "channel": self.cb_channel.currentData(),
                "srv": self.ed_srv.text().strip(), "note": "手动输入",
                "source": "手动"}

    def _preselect(self, account=None, password=None, channel=None, srv=None):
        if account:
            i = next((index for index, row in enumerate(self.accounts)
                      if row.get("account") == account), -1)
            if i < 0:
                self.cb_account.addItem(account, None)
                i = self.cb_account.count() - 1
            self.cb_account.setCurrentIndex(i)
        elif self.cb_account.count():
            self.cb_account.setCurrentIndex(0)
        self._on_account_changed()
        if password:
            self.ed_password.setText(password)
        if channel:
            j = self.cb_channel.findData(channel)
            if j >= 0:
                self.cb_channel.setCurrentIndex(j)
        if srv:
            self.ed_srv.setText(str(srv))

    def _log_startup(self):
        self.log("=" * 62)
        self.log("女神转生 · 数据查询面板（只读：登录 → 收包 → 填表格）")
        self.log(f"账号池 {len(self.accounts)} 个 · 默认区服 {default_srv()}")
        for tab, mod, cls in PANEL_SPECS:
            ok, detail = self.panel_status.get(mod, (False, "未知"))
            self.log(f"  [{('✓' if ok else '×')}] {tab:4} {mod}.{cls}"
                     + ("" if ok else f"  —  {detail}"))
        self.log("=" * 62)

    # ------------------------------------------------------------------
    # 日志
    # ------------------------------------------------------------------
    def log(self, s):
        """追加一行日志（只读区，自动滚到底）。"""
        try:
            self.txt_log.appendPlainText(str(s))
            sb = self.txt_log.verticalScrollBar()
            sb.setValue(sb.maximum())
        except Exception:
            pass

    def _set_status(self, text, color="#8b949e"):
        try:
            self.lb_status.setText(text)
            self.lb_status.setStyleSheet(f"color:{color};")
        except Exception:
            pass
        self.statusBar().showMessage(text, 8000)

    # ------------------------------------------------------------------
    # 登录 / 断开
    # ------------------------------------------------------------------
    def do_login(self):
        """从界面取账号信息 → 后台线程登录进服 → 回调里 refresh_all()。"""
        if self._closing or not self.isEnabled() or self.has_active_work():
            return False
        if self._bot is not None:
            self.log("[登录] 已经登录了；要换号请先点「断开」")
            return False
        if self._worker is not None and self._worker.isRunning():
            self.log("[登录] 正在登录中…")
            return False
        ent = self._entry()
        if not ent:
            self.log("[登录] ❌ 没有账号（账号池为空？手动输入也行）")
            self._set_status("● 未登录", "#d93025")
            return False
        acc = str(ent.get("account") or "").strip()
        pwd = self.ed_password.text() or ent.get("password") or ""
        ch = self.cb_channel.currentData()
        srv = self.ed_srv.text().strip() or None
        if not acc:
            self.log("[登录] ❌ 账号为空")
            return False
        if not pwd:
            self.log("[登录] ⚠️ 密码为空（账号池里这条没有密码，或手输漏了）")
        try:
            existing = self.resolve_shared_login(acc, ch, ent.get("primary_role"))
        except RuntimeError as error:
            self.log("[登录] " + str(error))
            return False
        if existing is not None:
            provided = self._session_provider() if callable(self._session_provider) else []
            if not any(existing is bot for bot in (provided or [])):
                self.log("[登录] 该账号已在子面板连接，请先在那里断开，未重复登录")
                return False
            self.attach_bot(existing)
            self.log("[登录] 已复用现有会话，未重复登录")
            return True

        self.btn_login.setEnabled(False)
        self.btn_refresh.setEnabled(False)
        self._set_status(f"● 登录中 {acc} …", "#1a73e8")
        self.log(f"[登录] 开始 {acc} @ {srv or default_srv()}")

        self._pending_login = True
        self._login_result = None
        w = LoginWorker(acc, pwd, ch, srv, parent=self, role_binding=ent.get("primary_role"))
        w.log_line.connect(self.log)
        w.bot_ready.connect(self._on_bot_ready)
        w.failed.connect(self._on_login_failed)
        w.finished.connect(self._on_worker_done)
        self._worker = w
        w.start()
        return True

    def _on_bot_ready(self, bot, ol, r, role):
        self._login_result = (bot, ol, r, role)

    def attach_bot(self, bot, ol=None, r=None, role=None, owns_connection=False):
        """Attach a settled session; borrowed connections are never closed here."""
        if self._closing or self.has_active_work():
            raise RuntimeError("数据窗口尚未空闲，未更换连接")
        if self._bot is not None and self._bot is not bot:
            self.do_logout()
        self._bot = bot
        self._ol = ol
        self._r = r if r is not None else make_reader(bot, self.log)
        self._role = role or (getattr(bot, "role", {}) or {})
        self._owns_bot = owns_connection
        role = self._role
        name = (role or {}).get("name") or "?"
        srv = (role or {}).get("srv_id") or self.ed_srv.text().strip()
        self.lb_who.setText(f"{name} @ {srv}")
        self._set_status(f"● 已登录 {name} @ {srv}", "#1e8e3e")
        self.btn_logout.setEnabled(True)
        self.log(f"[登录] ✅ {name} @ {srv}")
        self._broadcast()

    def _on_login_failed(self, msg):
        self.lb_who.setText("—")
        self._set_status("● 登录失败", "#d93025")
        self.log(f"[登录] ❌ {msg}")

    def _on_worker_done(self):
        w, self._worker = self._worker, None
        self._pending_login = False
        result, self._login_result = self._login_result, None
        if result is not None:
            if self._closing or (w is not None and w.isInterruptionRequested()):
                result[0].close()
            else:
                self._session_worker = w
                self.attach_bot(*result, owns_connection=True)
                QtCore.QTimer.singleShot(0, self.refresh_current)
        self.btn_login.setEnabled(not self._closing)
        self.btn_refresh.setEnabled(not self._closing)
        if w is not None and w is not self._session_worker:
            w.deleteLater()

    def do_logout(self):
        """断开当前 bot（关连接、清状态、面板刷成空表）。"""
        if self.has_active_work():
            self.log("[断开] 正在等待当前操作结束")
            return False
        for _name, panel in self.panels:
            release = getattr(panel, "release_owned_session", None)
            if callable(release):
                try:
                    if release() is False:
                        return False
                except Exception as error:
                    self.log("[断开] 子面板连接尚未释放：" + type(error).__name__)
                    return False
        bot, self._bot = self._bot, None
        self._r = None
        if bot is not None and self._owns_bot:
            try:
                close = getattr(bot, "close", None)
                if callable(close):
                    close()
                else:
                    cli = getattr(bot, "cli", None)
                    if cli is not None:
                        cli.close()
                self.log("[断开] ✅ 连接已关闭")
            except Exception as e:
                self.log(f"[断开] ⚠️ 关闭出错 {type(e).__name__}: {e}")
        elif bot is not None:
            self.log("[断开] 已解除借用，主窗口连接保持")
        else:
            self.log("[断开] 当前没有登录")
        try:
            cli = getattr(self._ol, "_pending_cli", None) if self._ol and self._owns_bot else None
            if cli is not None and cli is not getattr(bot, "cli", None):
                cli.close()
        except Exception:
            pass
        self._ol = None
        self._owns_bot = False
        if self._session_worker is not None:
            self._session_worker.deleteLater()
            self._session_worker = None
        self._role = None
        for _name, panel in self.panels:
            if bot is not None and getattr(panel, "_bot", None) is bot:
                panel._bot = None
        self.lb_who.setText("—")
        self._set_status("● 未登录")
        self.btn_logout.setEnabled(False)
        self._broadcast()
        return True

    # ------------------------------------------------------------------
    # 给面板用的钩子
    # ------------------------------------------------------------------
    def bot_getter(self):
        """各面板构造时传入的无参函数：返回当前 bot（可能是 None）。"""
        if self._panel_operation is not None:
            return None
        return self._bot

    def known_shared_sessions(self):
        sessions = [self._bot]
        for _name, panel in self.panels:
            if hasattr(panel, "_owned_bot"):
                sessions.append(panel._owned_bot)
            elif panel.__class__.__name__ == "TaskConsolePanel":
                sessions.append(panel._bot)
        if callable(self._session_provider):
            sessions.extend(self._session_provider() or [])
        return sessions

    def resolve_shared_login(self, account, channel, binding):
        if self._closing or not self.isEnabled() or self.has_active_work():
            raise RuntimeError("数据窗口已有操作，未复用或重复登录")
        from saved_role_account import shared_login_session
        return shared_login_session(self.known_shared_sessions(), account, channel, binding)

    def r_getter(self):
        """可选：需要原始读取器 r 的面板用。"""
        if self._panel_operation is not None:
            return None
        return self._r

    def acquire_panel_operation(self, panel):
        """Reserve ordinary data-window controls for a child background action."""
        if self._closing or not self.isEnabled() or self.has_active_work():
            return False
        self._panel_operation = panel
        controls = [self.btn_login, self.btn_logout, self.btn_refresh, self.cb_account,
                    self.ed_password, self.cb_channel, self.ed_srv]
        controls += [other for _name, other in self.panels if other is not panel]
        self._panel_controls = [(widget, widget.isEnabled()) for widget in controls]
        self._panel_tabs = [self.tabs.isTabEnabled(index) for index in range(self.tabs.count())]
        if self.tabs.indexOf(panel) >= 0:
            self.tabs.setCurrentWidget(panel)
        for widget in controls:
            widget.setEnabled(False)
        for index in range(self.tabs.count()):
            self.tabs.setTabEnabled(index, self.tabs.widget(index) is panel)
        return True

    def release_panel_operation(self, panel):
        if self._panel_operation is not panel:
            return
        self._panel_operation = None
        for widget, enabled in self._panel_controls:
            widget.setEnabled(enabled)
        for index, enabled in enumerate(self._panel_tabs):
            self.tabs.setTabEnabled(index, enabled)
        self._panel_controls = []
        self._panel_tabs = []

    def _broadcast(self):
        """登录/断开后把新 bot / r 推给面板。

        ★ 真实面板实测有两种收法：
            RankPanel.set_bot(bot)        ← 老式，直接注入 bot
            RolePanel.r = r               ← 直接改属性，靠 refresh() 重拉
          所以：有 set_bot/set_r 就调，另外两样都尝试**写属性**（属性存在才写）。
        """
        for tab, w in self.panels:
            for meth, val in (("set_bot", self._bot), ("set_r", self._r)):
                fn = getattr(w, meth, None)
                if callable(fn):
                    try:
                        fn(val)
                    except Exception as e:
                        self.log(f"[面板] ⚠️ {tab}.{meth} 失败 "
                                 f"{type(e).__name__}: {e}")
            for attr, val in (("r", self._r),):
                try:
                    if hasattr(w, attr):
                        setattr(w, attr, val)
                except Exception:
                    pass

    def refresh_all(self):
        """Refresh panels serially; asynchronous panels settle before the next."""
        return self._start_refresh(list(self.panels))

    def refresh_current(self):
        panel = self.tabs.currentWidget()
        return self._start_refresh([(self.tabs.tabText(self.tabs.currentIndex()), panel)]
                                   if panel is not None else [])

    def _start_refresh(self, panels):
        if self._closing or not self.isEnabled() or self.has_active_work():
            return []
        if self._bot is None:
            self.log("[刷新] 未登录，跳过")
            return []
        self._refresh_errors = []
        self._refresh_queue = panels
        self._refreshing = True
        controls = [self.btn_login, self.btn_logout, self.btn_refresh, self.cb_account,
                    self.ed_password, self.cb_channel, self.ed_srv]
        controls += [panel for _name, panel in self.panels]
        self._refresh_controls = [(widget, widget.isEnabled()) for widget in controls]
        for widget in controls:
            widget.setEnabled(False)
        QtCore.QTimer.singleShot(0, self._next_refresh_item)
        return self._refresh_errors

    def _next_refresh_item(self):
        if self._closing:
            self._refreshing = False
            return
        if self.has_active_work(ignore_refresh=True):
            QtCore.QTimer.singleShot(50, self._next_refresh_item)
            return
        if not self._refresh_queue:
            self._refreshing = False
            for widget, enabled in self._refresh_controls:
                widget.setEnabled(enabled)
            self._refresh_controls = []
            self.refresh_finished.emit(list(self._refresh_errors))
            return
        tab, panel = self._refresh_queue.pop(0)
        fn = next((getattr(panel, name) for name in ("refresh", "refresh_all")
                   if callable(getattr(panel, name, None))), None)
        self._refresh_item_running = True
        self._refresh_panel = panel
        try:
            if fn is not None:
                self.log(f"[刷新] {tab} …")
                fn()
        except Exception as error:
            self._refresh_errors.append(f"{tab}:{type(error).__name__}")
            self.log(f"[刷新] {tab}：{type(error).__name__}")
        finally:
            self._refresh_item_running = False
            self._refresh_panel = None
        QtCore.QTimer.singleShot(0, self._next_refresh_item)

    # ------------------------------------------------------------------
    def keyPressEvent(self, ev):
        if ev.key() == QtCore.Qt.Key_F5:
            self.refresh_current()
            return
        super().keyPressEvent(ev)

    def tracked_workers(self):
        """Include parentless workers retained by legacy panel collections."""
        workers = list(self.findChildren(QtCore.QThread))
        for owner in [self] + [panel for _name, panel in self.panels]:
            for value in vars(owner).values():
                if isinstance(value, QtCore.QThread):
                    workers.append(value)
                elif isinstance(value, (list, tuple, set, dict)):
                    values = value.values() if isinstance(value, dict) else value
                    workers.extend(item for item in values if isinstance(item, QtCore.QThread))
        return list({id(worker): worker for worker in workers}.values())

    def has_active_work(self, ignore_refresh=False):
        if (self._panel_operation is not None or self._pending_login or self._refresh_item_running
                or (self._refreshing and not ignore_refresh)):
            return True
        if any(getattr(panel, "_daily_busy", False) or getattr(panel, "_login_busy", False)
               for _name, panel in self.panels):
            return True
        if any(callable(getattr(panel, "has_active_work", None)) and panel.has_active_work()
               for _name, panel in self.panels):
            return True
        for worker in self.tracked_workers():
            try:
                if worker.isRunning():
                    return True
            except RuntimeError:
                pass
        return False

    def request_stop_work(self):
        """Request cancellation without calling legacy destructive stop hooks."""
        self._closing = True
        self._refresh_queue = []
        if not self._refresh_item_running:
            self._refreshing = False
        for owner in [self] + [panel for _name, panel in self.panels] + self.tracked_workers():
            owner._host_closing = True
            for key in ("_stop", "stop_flag", "_race_stop_flag"):
                if type(getattr(owner, key, None)) is bool:
                    setattr(owner, key, True)
        for timer in self.findChildren(QtCore.QTimer):
            if timer is not self._close_timer:
                timer.stop()
        for worker in self.tracked_workers():
            try:
                worker.requestInterruption()
                worker.quit()
            except RuntimeError:
                pass

    def _wait_all_workers(self, ms=3000):
        self.request_stop_work()
        return not self.has_active_work()

    def closeEvent(self, ev):
        self.request_stop_work()
        self.centralWidget().setEnabled(False)
        if self.has_active_work() or not self.do_logout():
            self._set_status("正在等待后台操作结束…")
            self._close_timer.start(100)
            ev.ignore()
            return
        self._close_timer.stop()
        self._closed = True
        super().closeEvent(ev)


# ======================================================================
# 六、工具：渠道下拉
# ======================================================================
def _channel_choices():
    """[(id, 显示名)]；channels 模块缺了就只给 gjx。"""
    try:
        import channels
        out = channels.channel_choices()
        if out:
            return out
    except Exception:
        pass
    return [("gjx", "Plus18（gjx）")]


# ======================================================================
# 七、CLI
# ======================================================================
def _print_status():
    st = panel_status()
    print("面板导入结果：")
    n_ok = 0
    for _tab, mod, cls in PANEL_SPECS:
        s = st[mod]
        flag = "成功" if s["ok"] else "未就绪"
        n_ok += 1 if s["ok"] else 0
        print(f"  [{flag:4}] {mod}.{cls:14} — {s['detail']}")
    print(f"合计：{n_ok}/{len(PANEL_SPECS)} 可用")
    print(f"账号池：{len(load_account_pool())} 个 · 默认区服 {default_srv()}")
    return 0


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    # ★ 2026-10-19 加：--help / -h（之前没有，会开窗阻塞）
    if "--help" in argv or "-h" in argv:
        print("""★ 游戏数据查询窗口（协议驱动，不加载美术资源）

用法:
  python panel_window.py                     直接开窗
  python panel_window.py --status            只检查 4 个面板导入状态
  python panel_window.py --selftest          无头构建自检（CI 用）
  python panel_window.py -a 账号 -p 密码     指定账号登录
  python panel_window.py -a 账号 -p 密码 -c gjx --srv ns_472
  python panel_window.py --autologin         用账号池第一个自动登录

选项:
  -a, --account   账号
  -p, --password  密码
  -c, --channel   渠道（gjx / h365 / plus18）
      --srv       区服（如 ns_472）
      --autologin 自动登录账号池第一个
  -h, --help      显示本帮助

面板（只读查询，全部走协议收包）:
  伙伴   11000 -> 787 个伙伴（名称/星级/等级/战力/阵营）
  背包   10500/10501/10502 -> 道具（4067 条名字表）
  排行榜 24309 天梯 / 25601 跨服竞技 / 10315 玩家详情
  角色   10301+10302+10306 -> 角色卡 + 42 项资源 + 图鉴 119
""")
        return 0
    if "--status" in argv or "-s" in argv:
        return _print_status()

    selftest = "--selftest" in argv
    if selftest and os.name != "nt":
        os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

    def opt(flag, default=None):
        if flag in argv:
            i = argv.index(flag)
            if i + 1 < len(argv):
                return argv[i + 1]
        return default

    app = QtWidgets.QApplication.instance() or QtWidgets.QApplication(sys.argv[:1])
    app.setApplicationName("NvshenPanels")
    try:
        import theme as TH
        TH.apply(app)
    except Exception:
        pass

    win = GamePanels(account=opt("-a", opt("--account")),
                     password=opt("-p", opt("--password")),
                     channel=opt("-c", opt("--channel")),
                     srv=opt("--srv"),
                     autologin=("--autologin" in argv))
    win.show()
    if selftest:
        # 构建完窗口立刻退出（用于 CI / 无头验证）
        QtCore.QTimer.singleShot(300, app.quit)
    return app.exec_()


if __name__ == "__main__":
    sys.exit(main())
