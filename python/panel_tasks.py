#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★ 任务操作台 —— 88 个任务的卡片式可视化面板。

用户原话：
> 「把已有的 88 个任务做成卡片式可视化操作台」
> 「比再加 100 个协议有用得多」

## 做什么

把 `task_runner.build_tasks()` 返回的 **88 个 Task** 全部铺成卡片，
一张卡片 = 一个任务，点「运行」只跑它，点「全部运行」跑当前筛选出的一批。

```
┌─ 顶部：账号[▾] 密码[__] [登录] [▶ 全部运行] [▶ 运行勾选] [■ 停止] ▓▓▓░ 12/88 ┐
│  筛选：[全部分类▼] [搜索框____] [✓只显示默认启用] [全选] [清空] 共 88 张   │
│  参数预设：[稳重模式▾] [套用到筛选] [当前存为预设]  卡片上⚙参数可直接改     │
├─ 中间：QScrollArea + FlowLayout 卡片网格（分批懒加载）──────────────────────┤
│  ┌────────────┐ ┌────────────┐ ┌────────────┐                            │
│  │☑ 每日签到  │ │☑ 招募设置  │ │☑ 派遣      │  …                         │
│  │  日常      │ │  资源      │ │  日常      │                            │
│  │⬜ 未跑     │ │⚙ 已展开    │ │🔄 运行中    │                            │
│  │6 项动作…   │ │主要参数：…  │ │3 项动作…    │                            │
│  │主要参数：… │ │┌──────────┐│ │主要参数：…  │                            │
│  │            │ ││参数（4项）││ │            │                            │
│  │            │ ││高级招募 5 ││ │            │                            │
│  │            │ ││☑ 允许钻石 ││ │            │                            │
│  │            │ ││[恢复默认] ││ │            │                            │
│  │            │ ││[存预设]…  ││ │            │                            │
│  │[运行][⚙参数]│ │└──────────┘│ │[运行][⚙参数]│                            │
│  └────────────┘ └────────────┘ └────────────┘                            │
├─ 底部：实时日志 QPlainTextEdit（滚动、最多 5000 行）────────────────────────┤
└───────────────────────────────────────────────────────────────────────────┘
```

## 状态图标

| 图标 | 状态 | 含义 |
|---|---|---|
| ⬜ | 未跑 | 还没执行 |
| 🔄 | 运行中 | 后台线程正在跑 |
| ✅ | 完成 | 真的做了 N 个动作 |
| ☑ | 已就绪 | 检查过、确实没可做的（**正常**结果，不是失败）|
| ⏸ | 跳过 | 参数没配（如黑市没填商品）⇒ 去「⚙ 参数」|
| ❌ | 失败 | 真错误（异常/断线）|

## C 批次：内联参数编辑（不用再开设置对话框）

用户原话：
> 「把 88 个任务的参数全部可视化到操作台，不需要再开设置对话框」

卡片上的「⚙ 参数」点开后在**卡片内**展开编辑区（不弹窗），改完**立刻存盘**。

实测统计（`task_config.TASK_PARAMS`）：

| 项 | 数 |
|---|---|
| 有参数配置的任务 | 72 |
| 参数总数 | 230（`bool` 149 · `int` 63 · `choice` 9 · `str` 9）|
| 无可配参数的任务 | 24 = 16 个没配置（mail/sign/online/…）+ 8 个空参数（shops/reset_*）|
| 参数最多的任务 | 13 项（helper / labyrinth / dispatch）|

类型 → 控件：

| type | 控件 | 说明 |
|---|---|---|
| `int` | `QSpinBox` | 用 spec 的 min/max；缺省按 int32 兜底（`nemesis_id` 这类要填大 rid）|
| `bool` | `QCheckBox` | 标签直接当勾选框文字，13 个开关的卡片不会太长 |
| `str` | `QLineEdit` | 整行宽度自适应 |
| `choice` | `QComboBox` | 用 `options` 的 `[值, 显示名]` |
| 未知 | `QLineEdit` | + tooltip 说明「未知类型，先按文本编辑」|

三个容易踩的点（都已处理）：

1. **`dispatch.pick_mode` 存着 `"default"`，而 options 里只有 all/white/black**
   ⇒ 下拉补一项「default（当前·未列出）」，**绝不把用户已存的设置悄悄改掉**。
2. **`save_params()` 是整文件覆盖** ⇒ 卡片改值走「现读 → 只改自己那一段 →
   整写」，否则会把设置对话框/别的卡片刚改的值冲掉。
3. **卡片撑高后 FlowLayout 不会自己重算** ⇒ 展开/收起统一走
   `_relayout_card()` 把 `flow_host.minimumHeight` 顶上去。

### 卡片正面摘要

不展开时显示 1~3 个关键参数（优先级：**改过的** > choice > int > str > bool）：

```
[招募设置]
主要参数：高级招募次=5  普通招募=2
[▶ 运行] [⚙ 参数] [设置]
```

改过的卡片显示 `已改·…`，单项后面带 `＊`；顶部计数条多一项「参数已改 N」。

### 参数预设（`task_param_presets.json`）

结构：`{预设名: {任务key: {参数名: 值}}}`，如

```json
{"稳重模式": {"recruit": {"high_times": 1, "allow_gold": false},
              "arena":   {"times": 3, "pick": "weakest"}}}
```

- **卡片级**：编辑区下方「存预设 / 套用 / 删」——只动这一个任务。
- **面板级**：筛选条下面一排「参数预设 ▾ [套用到筛选] [当前存为预设]」，
  一次把预设铺到当前筛选出的所有任务。
- 套用只覆盖**预设里存在、且本任务也有**的参数，不碰其它字段。

## 关键实现

1. **FlowLayout**：PyQt 没有内置流式布局，本文件按 Qt 官方 `FlowLayout`
   例子自己实现（`QLayout` 子类，实现 `heightForWidth` 换行）。
2. **后台运行**：`_RunWorker(QThread)` 在子线程里跑
   `Runner.run_task()`，逐条发 `line` / `task_done` / `progress` 信号，
   UI 永不卡死。
3. **懒加载**：88 张卡片不一次全建。首屏先建 `FIRST_BATCH` 张，
   滚动到底部再追加 `BATCH` 张；状态存在 `self._status` 字典里，
   卡片后建也能立刻显示正确状态。`ensure_all_cards()` 可强制全建（自检用）。
4. **分类筛选**：从 `Task.category` 自动收集，不写死列表。
5. **参数编辑区同样懒建**：`⚙ 参数` 第一次点开才 `InlineParamsEditor`，
   64 个编辑区一次性全展开也只要 ~0.15s。

## 依赖（只复用，不重写）

```
task_runner.build_tasks()      ->  {key: Task}（当前 88 个）
task_runner.Runner(...)        ->  .run_task(task)
task_config.TASK_PARAMS        ->  72 个任务的参数规格
task_config.load_params()      ->  任务参数字典（task_params.json）
task_config.save_params(p)     ->  整文件写回（本文件按任务分段合并）
task_config.defaults(key)      ->  单任务默认值
config_dialog.TaskConfigDialog ->  单任务参数编辑（保留「设置」按钮，可选）
panel_window.load_account_pool ->  账号池（可选）
panel_window.login_and_connect ->  登录进服（可选）
theme                          ->  深色主题（可选，缺失自动降级）
```

## 用法

```
python -X utf8 panel_tasks.py                     # 打开操作台
python -X utf8 panel_tasks.py --selftest          # 无头自检（建 88 张卡片）
QT_QPA_PLATFORM=offscreen python -X utf8 panel_tasks.py --selftest
```

在别的窗口里嵌入：

```python
import panel_tasks as PT
w = PT.TaskConsolePanel(bot_getter=lambda: my_bot, log=print)
```
"""
import os
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)

try:
    sys.stdout.reconfigure(encoding="utf-8")
except Exception:
    pass

from PyQt5 import QtCore, QtGui, QtWidgets  # noqa: E402

# ======================================================================
# 主题（可选依赖，缺失就用内置配色，绝不因为没主题而开不了窗口）
# ======================================================================
_DEFAULT_COLORS = {
    "bg": "#0d1117", "bg2": "#010409", "panel": "#161b22",
    "panel2": "#1c2333", "card": "#161b22", "border": "#30363d",
    "border_hi": "#58a6ff", "text": "#e6edf3", "text_dim": "#8b949e",
    "text_mute": "#6e7681", "accent": "#58a6ff", "accent_dk": "#1f6feb",
    "ok": "#3fb950", "warn": "#d29922", "err": "#f85149",
    "purple": "#a371f7", "gold": "#d29922",
}
try:
    import theme as _THEME                       # noqa: E402
    C = dict(_DEFAULT_COLORS)
    C.update(getattr(_THEME, "C", {}) or {})
except Exception:
    _THEME = None
    C = dict(_DEFAULT_COLORS)


# ======================================================================
# 状态定义
# ======================================================================
# state -> (图标, 默认文案, 颜色)
_STATE_META = {
    "todo":    ("⬜", "未跑", C["text_dim"]),
    "running": ("🔄", "运行中", C["accent"]),
    "done":    ("✅", "完成", C["ok"]),
    "ready":   ("☑", "已就绪", C["warn"]),
    "skip":    ("⏸", "跳过", C["purple"]),
    "fail":    ("❌", "失败", C["err"]),
}

# 分类显示顺序（真实分类名 → 排序权重）。没列到的排在最后，按名字排。
# 注意：`★ 每14天重置` 这类带特殊符号的分类会排在「活动/战斗」之前，
#       所以这里显式给权重，不看字符串。
_CATEGORY_ORDER = [
    "资源", "日常", "战斗", "活动",
    "活跃度",
    "每日活动", "每周活动", "双周活动", "常驻活动", "其他活动",
    "每日重置", "每2天重置", "每3天重置", "每周重置",
    "★ 每14天重置", "赛季重置",
]
_CATEGORY_RANK = {c: i for i, c in enumerate(_CATEGORY_ORDER)}

FIRST_BATCH = 24     # 首屏一次建多少张卡片
BATCH = 24           # 之后每次滚动到底再建多少张
CARD_WIDTH = 218     # 卡片宽度（像素）
LOG_MAX_LINES = 5000  # 日志框最多保留行数


def _state_of_result(res):
    """把 `TaskResult` 归一成 (state, 文案)。

    参数：
        res —— `task_registry.TaskResult` 或 None（异常时）
    返回：
        (state, text) 例如 `("done", "完成 3")`
    """
    if res is None:
        return "fail", "失败"
    if not getattr(res, "ok", False) and not getattr(res, "skipped", False):
        return "fail", "失败"
    if getattr(res, "idle", False):
        return "ready", "已就绪"
    if getattr(res, "skipped", False):
        return "skip", "跳过"
    if not getattr(res, "ok", False):
        return "fail", "失败"
    done = getattr(res, "done", 0) or 0
    if done:
        return "done", "完成 %d" % done
    return "ready", "已就绪"


def _headless():
    """判断当前是否无头平台（offscreen / minimal）。

    ★ 为什么需要这个：
        无头平台插件不支持模态对话框 —— 实测在
        `QT_QPA_PLATFORM=offscreen` 下弹 `QMessageBox` 会直接
        段错误（exit -1073741819）。所以无头时一律只写日志，
        不自检、不弹窗。

    返回：
        True 表示无头（不要弹模态框）
    """
    env = (os.environ.get("QT_QPA_PLATFORM") or "").strip().lower()
    if env in ("offscreen", "minimal", "vnc", "linuxfb"):
        return True
    try:
        app = QtWidgets.QApplication.instance()
        if app is not None:
            name = str(app.platformName() or "").lower()
            return name in ("offscreen", "minimal")
    except Exception:
        pass
    return False


def _notify(parent, title, text, warn=False):
    """统一的提示出口：有界面就弹框，无头就返回字符串给调用方打日志。

    参数：
        parent —— 父窗口（可为 None）
        title —— 标题
        text —— 正文
        warn —— True 用警告图标，False 用信息图标
    返回：
        True 表示已弹框；False 表示无头，调用方自己去写日志
    """
    if _headless():
        return False
    try:
        if warn:
            QtWidgets.QMessageBox.warning(parent, title, str(text))
        else:
            QtWidgets.QMessageBox.information(parent, title, str(text))
        return True
    except Exception:
        return False


# ======================================================================
# 内联参数编辑（C 批次）—— 参数规格 → 控件、取值规整、摘要、预设
# ======================================================================

# > 「把 88 个任务的参数全部可视化到操作台，不需要再开设置对话框」
#
# 实测统计（`TASK_PARAMS` 72 个任务 / 230 个参数）：
#     bool 149 · int 63 · choice 9 · str 9
# 另外 **16 个任务没有配置**（mail/sign/online/actclaim/…）⇒ 参数按钮禁用。
PRESET_FILE = os.path.join(HERE, "task_param_presets.json")
_INT_LO, _INT_HI = -2147483648, 2147483647


def _task_spec(key):
    """取 `TASK_PARAMS` 里某任务的规格（没有配置 ⇒ `{}`）。"""
    try:
        import task_config as TC
        return dict(TC.TASK_PARAMS.get(key) or {})
    except Exception:
        return {}


def _spec_params(key):
    """某任务的参数规格列表（无配置 ⇒ 空列表）。"""
    return list(_task_spec(key).get("params") or [])


def _has_param_panel(key):
    """这个任务有没有可配参数（那 16 个没有配置的任务返回 False）。"""
    return bool(_spec_params(key))


def _choice_values(spec):
    """`choice` 参数的合法值列表（options 是 [[值, 显示名], …]）。"""
    out = []
    for o in (spec.get("options") or []):
        if isinstance(o, (list, tuple)) and len(o) >= 2:
            out.append(o[0])
        else:
            out.append(o)
    return out


def _choice_text(spec, value):
    """`choice` 值 → 显示名。"""
    for o in (spec.get("options") or []):
        if isinstance(o, (list, tuple)) and len(o) >= 2 and o[0] == value:
            return str(o[1])
    return str(value)


def _coerce(spec, value):
    """把任意来源的值压成该参数类型的合法值（默认值 / json / 控件输入）。

    ★ 原则：**不静默改变用户已存的设置**。
      `dispatch.pick_mode` 就存着 `"default"`，而 options 里只有
      all/white/black —— 这里保留原值，由编辑器补一项显示。
    """
    t = str(spec.get("type") or "str").lower()
    d = spec.get("default")
    if t == "bool":
        if isinstance(value, str):
            return value.strip().lower() in ("1", "true", "yes", "on", "是")
        return bool(value)
    if t == "int":
        try:
            v = int(value)
        except Exception:
            try:
                v = int(float(value))
            except Exception:
                v = d if isinstance(d, int) else 0
        lo, hi = spec.get("min"), spec.get("max")
        if isinstance(lo, int):
            v = max(lo, v)
        if isinstance(hi, int):
            v = min(hi, v)
        return v
    if t == "choice":
        if value in _choice_values(spec):
            return value
        if value is None or value == "":
            return d
        return value          # 历史值/未列进 options 的值：原样保留
    if value is None:
        return "" if str(spec.get("type")) != "str" else ""
    return str(value)


def _fmt_value(spec, value):
    """参数值 → 给人看的短文本（卡片摘要 / tooltip 用）。"""
    t = str(spec.get("type") or "str").lower()
    if t == "bool":
        return "开" if bool(value) else "关"
    if t == "choice":
        return _choice_text(spec, value)
    if t == "int":
        try:
            return "%d" % int(value)
        except Exception:
            return str(value)
    s = str(value if value is not None else "")
    return s if s.strip() else "（空）"


def _short_label(label, n=9):
    """参数标签 → 短名（去掉（…）注释、★、多余空白，最多 n 个字）。"""
    s = str(label or "")
    s = s.split("（")[0].split("(")[0]
    s = s.replace("★", "").strip()
    s = " ".join(s.split())
    return s[:n] if len(s) > n else s


def _summary_text(specs, values, maxn=3):
    """挑 1..3 个「关键参数」拼成卡片正面的摘要。

    优先级：**改过的** > choice > int > str > bool，同类按声明顺序。
    """
    order = []
    for i, s in enumerate(specs or []):
        nm = s.get("name")
        if nm is None:
            continue
        t = str(s.get("type") or "str").lower()
        changed = values.get(nm) != s.get("default")
        rank = (0 if changed else 1,
                0 if t == "choice" else 1 if t == "int"
                else 2 if t == "str" else 3)
        order.append((rank, i, s))
    order.sort(key=lambda x: (x[0], x[1]))
    parts = []
    for _rank, _i, s in order[:maxn]:
        nm = s.get("name")
        mark = "＊" if values.get(nm) != s.get("default") else ""
        parts.append("%s=%s%s" % (_short_label(s.get("label"), 5),
                                  _fmt_value(s, values.get(nm)), mark))
    return "  ".join(parts)


def load_presets():
    """读参数预设文件 `task_param_presets.json`（坏文件 ⇒ `{}`，不崩）。"""
    try:
        import json
        return dict(json.load(open(PRESET_FILE, encoding="utf-8")) or {})
    except Exception:
        return {}


def save_presets(data):
    """写参数预设文件（原子替换，写失败返回 False 不抛）。"""
    try:
        import json
        tmp = PRESET_FILE + ".tmp"
        json.dump(data, open(tmp, "w", encoding="utf-8"),
                  ensure_ascii=False, indent=1)
        os.replace(tmp, PRESET_FILE)
        return True
    except Exception:
        return False


def preset_save(name, params_subset, merge=True):
    """把一批任务参数存成预设（同名默认合并/覆盖）。

    参数：
        name —— 预设名（如「稳重模式」）
        params_subset —— `{任务key: {参数名: 值}}`
        merge —— True 与已有同名预设合并，False 整体替换
    返回：
        True 成功
    """
    name = str(name or "").strip()
    if not name:
        return False
    data = load_presets()
    if merge and isinstance(data.get(name), dict):
        cur = data[name]
        for k, v in (params_subset or {}).items():
            if isinstance(v, dict) and isinstance(cur.get(k), dict):
                cur[k].update(v)
            elif isinstance(v, dict):
                cur[k] = dict(v)
    else:
        data[name] = {k: dict(v) for k, v in (params_subset or {}).items()
                      if isinstance(v, dict)}
    return save_presets(data)


def preset_delete(name):
    """删掉一个预设。"""
    data = load_presets()
    if str(name) in data:
        data.pop(str(name), None)
        ok = save_presets(data)
        if ok and not data:
            # 删空了就把文件也撤掉，别在工作目录里留个空壳
            try:
                os.remove(PRESET_FILE)
            except Exception:
                pass
        return ok
    return False


class InlineParamsEditor(QtWidgets.QWidget):
    """卡片内联参数编辑区 —— 一张卡片一个，点「⚙ 参数」才建（懒建）。

    类型 → 控件：
        int    → QSpinBox（有 min/max 就用，缺省按 int32 兜底）
        bool   → QCheckBox（标签就是勾选框文字，省纵向空间）
        str    → QLineEdit（整行宽度，宽度自适应）
        choice → QComboBox（`[值, 显示名]`；不在 options 里的历史值补一项）
        未知   → QLineEdit + tooltip 说明类型不认识

    信号：
        changed(str)          某参数变了（带任务 key）—— 由卡片负责落盘
        reset_requested(str)  点了「恢复默认」
    """

    changed = QtCore.pyqtSignal(str)
    reset_requested = QtCore.pyqtSignal(str)

    def __init__(self, key, specs, values=None, parent=None):
        """初始化并建控件。

        参数：
            key —— 任务 key
            specs —— 参数规格列表（`TASK_PARAMS[key]["params"]`）
            values —— 当前值字典（缺失用 default）
            parent —— 父控件
        """
        super().__init__(parent)
        self.key = str(key)
        self.specs = list(specs or [])
        self._rows = {}        # name -> (spec, widget, getter, setter)
        self._building = True
        self.setObjectName("paramPanel")
        self.setAttribute(QtCore.Qt.WA_StyledBackground, True)
        self._build(values or {})
        self._building = False
        self._paint()

    # ---------- 构建 ----------
    def _paint(self):
        """深色小号控件样式（卡片里空间紧，字号 10.5）。"""
        self.setStyleSheet(
            "QWidget#paramPanel{background:%s;border:1px solid %s;"
            "border-radius:5px;}"
            "QWidget#paramPanel QLabel{background:transparent;color:%s;"
            "font-size:10px;}"
            "QWidget#paramPanel QCheckBox{color:%s;font-size:10px;}"
            "QWidget#paramPanel QSpinBox,QWidget#paramPanel QLineEdit,"
            "QWidget#paramPanel QComboBox{background:%s;color:%s;"
            "border:1px solid %s;border-radius:3px;font-size:10px;"
            "min-height:18px;padding:0px 3px;}"
            "QWidget#paramPanel QSpinBox:focus,QWidget#paramPanel QLineEdit:focus,"
            "QWidget#paramPanel QComboBox:focus{border-color:%s;}"
            "QWidget#paramPanel QPushButton{background:%s;color:%s;"
            "border:1px solid %s;border-radius:3px;font-size:10px;"
            "padding:1px 5px;min-height:18px;}"
            "QWidget#paramPanel QPushButton:hover{background:%s;color:#ffffff;}"
            % (C["panel2"], C["border"], C["text_dim"], C["text"],
               C["bg2"], C["text"], C["border"], C["accent"],
               C["panel"], C["text_dim"], C["border"], C["accent_dk"]))

    def _build(self, values):
        """按 spec 逐条建控件。"""
        v = QtWidgets.QVBoxLayout(self)
        v.setContentsMargins(6, 4, 6, 4)
        v.setSpacing(3)

        head = QtWidgets.QLabel("参数（%d 项）" % len(self.specs))
        head.setStyleSheet("color:%s;font-size:10px;" % C["accent"])
        v.addWidget(head)

        for spec in self.specs:
            nm = spec.get("name")
            if nm is None:
                continue
            cur = _coerce(spec, values.get(nm, spec.get("default")))
            row = self._make_row(spec, cur)
            if row is not None:
                v.addWidget(row)

        foot = QtWidgets.QHBoxLayout()
        foot.setSpacing(4)
        foot.addStretch(1)
        btn_reset = QtWidgets.QPushButton("恢复默认")
        btn_reset.setToolTip("把这个任务的所有参数改回 task_config 里的默认值")
        btn_reset.clicked.connect(lambda: self.reset_requested.emit(self.key))
        foot.addWidget(btn_reset, 0)
        v.addLayout(foot)

    def _tip(self, spec):
        """参数 tooltip：中文名 + 字段名 + 类型 + hint。"""
        bits = ["%s（%s）" % (spec.get("label", spec.get("name")),
                              spec.get("name")),
                "类型：%s" % spec.get("type")]
        if spec.get("hint"):
            bits.append(str(spec["hint"]))
        if str(spec.get("type")).lower() == "int":
            bits.append("范围：%s ~ %s" % (spec.get("min", "不限"),
                                          spec.get("max", "不限")))
        return "\n".join(bits)

    def _make_row(self, spec, cur):
        """按类型造一行控件，并把 (getter, setter) 记进 `self._rows`。"""
        t = str(spec.get("type") or "str").lower()
        nm = spec.get("name")
        label = str(spec.get("label") or nm)
        tip = self._tip(spec)

        if t == "bool":
            # 勾选框自带标签：一列下来最省空间（149 个 bool 全靠它）
            w = QtWidgets.QCheckBox(label)
            w.setChecked(bool(cur))
            w.setToolTip(tip)
            w.setStyleSheet("font-size:10px;")
            w.stateChanged.connect(self._emit_changed)
            self._rows[nm] = (spec, w, w.isChecked, w.setChecked)
            return w

        box = QtWidgets.QWidget()
        vl = QtWidgets.QVBoxLayout(box)
        vl.setContentsMargins(0, 0, 0, 0)
        vl.setSpacing(1)
        lb = QtWidgets.QLabel(label)
        lb.setWordWrap(True)
        lb.setStyleSheet("color:%s;font-size:10px;" % C["text_dim"])
        vl.addWidget(lb)

        if t == "int":
            w = QtWidgets.QSpinBox()
            lo = spec.get("min")
            hi = spec.get("max")
            w.setRange(int(lo) if isinstance(lo, int) else _INT_LO,
                       int(hi) if isinstance(hi, int) else _INT_HI)
            w.setKeyboardTracking(False)   # 打字时别每键触发一次
            w.setValue(int(cur))
            w.setToolTip(tip)
            w.valueChanged.connect(self._emit_changed)
            get, put = w.value, w.setValue
        elif t == "choice":
            w = QtWidgets.QComboBox()
            for o in (spec.get("options") or []):
                if isinstance(o, (list, tuple)) and len(o) >= 2:
                    w.addItem(str(o[1]), o[0])
                else:
                    w.addItem(str(o), o)
            idx = w.findData(cur)
            if idx < 0:
                # ★ 历史值不在 options 里（dispatch.pick_mode="default"）：
                #   补一项，绝不把用户的设置悄悄改掉
                w.addItem("%s（当前·未列出）" % _fmt_value(spec, cur), cur)
                idx = w.count() - 1
            w.setCurrentIndex(idx)
            w.setToolTip(tip)
            w.currentIndexChanged.connect(self._emit_changed)
            get, put = w.currentData, lambda val: w.setCurrentIndex(
                max(0, w.findData(val)))
        else:
            w = QtWidgets.QLineEdit(str(cur) if cur is not None else "")
            w.setPlaceholderText(str(spec.get("default") or "（空）"))
            w.setClearButtonEnabled(True)
            if t not in ("str", ""):
                tip = tip + "\n⚠ 未知类型 %r：先按文本编辑" % spec.get("type")
            w.setToolTip(tip)
            w.textChanged.connect(self._emit_changed)
            get, put = w.text, w.setText
        vl.addWidget(w)
        self._rows[nm] = (spec, w, get, put)
        return box

    # ---------- 取值 / 赋值 ----------
    def _emit_changed(self, *_a):
        """任一控件变化 → 通知卡片（构建期间静默）。"""
        if not self._building:
            self.changed.emit(self.key)

    def values(self):
        """当前所有参数值（已按类型规整）。"""
        out = {}
        for nm, (spec, _w, get, _put) in self._rows.items():
            try:
                out[nm] = _coerce(spec, get())
            except Exception:
                out[nm] = spec.get("default")
        return out

    def set_values(self, values, silent=True):
        """批量灌值（默认不触发 changed）。"""
        old = self._building
        self._building = bool(silent)
        try:
            for nm, (spec, _w, _get, put) in self._rows.items():
                if nm in (values or {}):
                    try:
                        put(_coerce(spec, values[nm]))
                    except Exception:
                        pass
        finally:
            self._building = old

    def defaults(self):
        """出厂默认值。"""
        return {s.get("name"): s.get("default") for s in self.specs
                if s.get("name") is not None}

    def modified_names(self):
        """被改过的参数名列表（当前值 != 默认值）。"""
        d = self.defaults()
        cur = self.values()
        return [nm for nm in cur if cur.get(nm) != d.get(nm)]

    def type_stats(self):
        """本编辑区覆盖的类型 → 控件个数（自检用）。"""
        out = {}
        for _nm, (spec, w, _g, _p) in self._rows.items():
            t = str(spec.get("type") or "str").lower()
            out[t] = out.get(t, 0) + 1
        return out

    def widget_of(self, name):
        """取某参数的控件（自检/外部驱动用）。"""
        row = self._rows.get(name)
        return row[1] if row else None


def _state_of_status_text(ok, status_text):
    """把 `(ok, status_text)` 反归一成 state（给 `task_done` 信号用）。

    参数：
        ok —— 是否成功（TaskResult.ok）
        status_text —— TaskResult.status_text，如「完成 3」「已就绪」「跳过」「失败」
    返回：
        state 字符串
    """
    t = str(status_text or "")
    if "跳过" in t:
        return "skip"
    if not ok:
        return "fail"
    if t.startswith("完成"):
        return "done"
    return "ready"


# ======================================================================
# FlowLayout —— 流式布局（PyQt 没内置，按 Qt 官方 FlowLayout 例子实现）
# ======================================================================
class FlowLayout(QtWidgets.QLayout):
    """流式布局：子项从左到右排，一行放不下就换行，行高随最高子项。

    实现要点（对齐 Qt 官方 `examples/widgets/layouts/flowlayout`）：
        · 必须实现 `addItem` / `count` / `itemAt` / `takeAt` 四个方法，
          否则 QLayout 拿不到子项。
        · 必须实现 `hasHeightForWidth()` + `heightForWidth(w)`，
          否则 QScrollArea 算不出宿主控件该有多高（卡片会挤成一行或截断）。
        · `setGeometry()` 里真实摆放，`heightForWidth()` 里只测不摆
          （`_do_layout(rect, test_only=True)` 同一个算法跑两遍）。
    """

    def __init__(self, parent=None, margin=0, h_spacing=-1, v_spacing=-1):
        """初始化。

        参数：
            parent —— 宿主（给了就自动装到宿主上）
            margin —— 四周边距
            h_spacing —— 水平间距（负数 = 用 `spacing()` 或默认 8）
            v_spacing —— 垂直间距（负数 = 同上）
        """
        super().__init__(parent)
        self._items = []
        self._h_space = h_spacing
        self._v_space = v_spacing
        self.setContentsMargins(margin, margin, margin, margin)

    # ---------- QLayout 必须实现的四个方法 ----------
    def addItem(self, item):
        """加入一个布局项（卡片）。"""
        self._items.append(item)

    def count(self):
        """子项总个数。"""
        return len(self._items)

    def itemAt(self, index):
        """取第 index 个子项，越界返回 None。"""
        if 0 <= index < len(self._items):
            return self._items[index]
        return None

    def takeAt(self, index):
        """摘掉第 index 个子项（清空布局用），越界返回 None。"""
        if 0 <= index < len(self._items):
            return self._items.pop(index)
        return None

    # ---------- 尺寸相关 ----------
    def expandingDirections(self):
        """不抢占多余空间（流式布局自己按内容长高）。"""
        return QtCore.Qt.Orientations(QtCore.Qt.Orientation(0))

    def hasHeightForWidth(self):
        """高度随宽度变化 ⇒ 告诉 Qt 用 `heightForWidth()` 算。"""
        return True

    def heightForWidth(self, width):
        """给定宽度，返回这个宽度下需要多高（只测不摆）。"""
        return self._do_layout(QtCore.QRect(0, 0, width, 0), True)

    def setGeometry(self, rect):
        """真正摆放所有子项。"""
        super().setGeometry(rect)
        self._do_layout(rect, False)

    def sizeHint(self):
        """首选尺寸 = 最小尺寸（流式布局不主动撑大）。"""
        return self.minimumSize()

    def minimumSize(self):
        """最小尺寸 = 最宽/最高子项 + 四周边距。"""
        size = QtCore.QSize()
        for item in self._items:
            size = size.expandedTo(item.minimumSize())
        m = self.contentsMargins()
        size += QtCore.QSize(m.left() + m.right(), m.top() + m.bottom())
        return size

    # ---------- 布局算法（测/摆共用）----------
    def _spacing(self, horizontal):
        """取水平或垂直间距（负数回落到 spacing()，再回落到 8）。"""
        v = self._h_space if horizontal else self._v_space
        if v >= 0:
            return v
        sp = self.spacing()
        return sp if sp >= 0 else 8

    def _do_layout(self, rect, test_only):
        """核心排版循环。

        参数：
            rect —— 可用矩形
            test_only —— True 只算高度不移动控件
        返回：
            该宽度下占用的总高度
        """
        m = self.contentsMargins()
        eff = rect.adjusted(m.left(), m.top(), -m.right(), -m.bottom())
        x = eff.x()
        y = eff.y()
        line_height = 0
        h_sp = self._spacing(True)
        v_sp = self._spacing(False)
        for item in self._items:
            hint = item.sizeHint()
            w, h = hint.width(), hint.height()
            # 换行判定：这一行已经有内容，且再放会超出右边界
            if x + w > eff.right() + 1 and line_height > 0:
                x = eff.x()
                y = y + line_height + v_sp
                line_height = 0
            if not test_only:
                item.setGeometry(QtCore.QRect(QtCore.QPoint(x, y), hint))
            x = x + w + h_sp
            line_height = max(line_height, h)
        return y + line_height - rect.y() + m.bottom()


class _FlowHost(QtWidgets.QWidget):
    """FlowLayout 的宿主控件 —— 宽度变了就把最小高度跟着改。

    ★ 为什么需要它：
        `QScrollArea(widgetResizable=True)` 只会按 sizeHint 撑宿主，
        而流式布局的高度是**宽度相关**的（换行数会变）。不主动把
        `minimumHeight` 顶上去，卡片就会被截掉一半。
    """

    def __init__(self, flow, parent=None):
        """初始化并装入 flow 布局。"""
        super().__init__(parent)
        self._flow = flow
        self.setLayout(flow)
        self.setSizePolicy(QtWidgets.QSizePolicy.Preferred,
                           QtWidgets.QSizePolicy.Minimum)

    def hasHeightForWidth(self):
        """高度依赖宽度。"""
        return True

    def heightForWidth(self, w):
        """转发给 FlowLayout。"""
        return self._flow.heightForWidth(w)

    def resizeEvent(self, ev):
        """宽度变化后重算最小高度（相等时跳过，避免递归）。"""
        super().resizeEvent(ev)
        try:
            h = self._flow.heightForWidth(max(1, self.width()))
            if self.minimumHeight() != h:
                self.setMinimumHeight(h)
        except Exception:
            pass


# ======================================================================
# 后台运行线程
# ======================================================================
class _RunWorker(QtCore.QThread):
    """在子线程里逐个跑任务的执行器（UI 不卡）。

    信号：
        line(str)                     一行日志
        task_done(str, bool, str)     任务 key、是否成功、状态文案
        progress(int, int)            已完成数、总数
        all_done(int, int)            成功数、总数（全部跑完）

    旁路数据：
        `details[key]` —— 该任务的结果明细文本（`task_done` 之后读）
    """

    line = QtCore.pyqtSignal(str)
    task_done = QtCore.pyqtSignal(str, bool, str)
    progress = QtCore.pyqtSignal(int, int)
    all_done = QtCore.pyqtSignal(int, int)

    def __init__(self, bot, keys, params=None, formation=None, parent=None):
        """初始化。

        参数：
            bot —— 已进服的 bot（不能是 None，调用方先判）
            keys —— 要跑的任务 key 列表
            params —— 任务参数（None ⇒ Runner 自己 load_params）
            formation —— 阵容方案编号
        """
        super().__init__(parent)
        self.bot = bot
        from task_registry import canonical_task_keys
        self.keys = canonical_task_keys(keys)
        self.params = params
        self.formation = formation
        self.details = {}          # key -> 明细文本
        self._stop = False         # 用户点了停止
        self._cur_key = None       # 正在跑的任务（停止时用）

    # ---------- 对外 ----------
    def stop(self):
        """请求停止：跑完手上这个就退，不再取下一个。"""
        self._stop = True

    def log(self, s):
        """发一行日志（线程安全，走信号）。"""
        self.line.emit(str(s))

    # ---------- 线程主体 ----------
    def run(self):
        """线程入口：建 Runner，逐个 `run_task`。"""
        ok_n = 0
        total = len(self.keys)

        def fail_startup(detail):
            for key in self.keys:
                self.details[key] = detail
                self.task_done.emit(key, False, "失败")
            self.all_done.emit(0, total)

        try:
            import task_runner as TR
        except Exception as e:
            self.log("[错误] 导入 task_runner 失败：%s: %s"
                     % (type(e).__name__, e))
            fail_startup("执行器模块导入失败：" + type(e).__name__)
            return
        try:
            tasks = TR.build_tasks()
        except Exception as e:
            self.log("[错误] build_tasks 失败：%s: %s" % (type(e).__name__, e))
            fail_startup("任务目录加载失败：" + type(e).__name__)
            return

        def on_status(key, res):
            """Runner 的 on_status 回调 → 转成 task_done 信号。"""
            try:
                state, text = _state_of_result(res)
                self.details[key] = str(getattr(res, "detail", "") or "")
                self.task_done.emit(
                    key, bool(getattr(res, "ok", False))
                    and not getattr(res, "skipped", False), text)
                return state
            except Exception:
                pass

        try:
            runner = TR.Runner(self.bot, log=self.log,
                               params=self.params, formation=self.formation)
            runner.ctx["stop"] = lambda: self._stop
        except Exception as e:
            self.log("[错误] 建 Runner 失败：%s: %s" % (type(e).__name__, e))
            fail_startup("执行器初始化失败：" + type(e).__name__)
            return

        self.log("=== 开始：%d 个任务 ===" % total)
        t0 = time.time()
        for i, key in enumerate(self.keys, 1):
            if self._stop:
                self.log("[中止] 用户停止（已完成 %d/%d）" % (i - 1, total))
                for pending in self.keys[i - 1:]:
                    self.details[pending] = "已停止，未执行该任务"
                    self.task_done.emit(pending, False, "未执行")
                break
            task = tasks.get(key)
            if task is None:
                self.log("[跳过] 没有这个任务：%s" % key)
                self.details[key] = "未知任务，未执行"
                self.task_done.emit(key, False, "失败")
                self.progress.emit(i, total)
                continue
            self._cur_key = key
            self.progress.emit(i, total)
            try:
                res = runner.run_task(task)
                on_status(key, res)
                if getattr(res, "ok", False) and not getattr(
                        res, "skipped", False):
                    ok_n += 1
            except Exception as e:
                self.log("[%s] 异常 %s: %s" % (key, type(e).__name__, e))
                self.details[key] = "%s: %s" % (type(e).__name__, e)
                self.task_done.emit(key, False, "失败")
            self._cur_key = None
        dt = time.time() - t0
        self.log("=== 结束：%d/%d 个任务成功，耗时 %.1fs ==="
                 % (ok_n, total, dt))
        self.all_done.emit(ok_n, total)


class _LoginWorker(QtCore.QThread):
    """登录进服线程（复用 `panel_window.login_and_connect`，不重写登录）。

    信号：
        line(str)        一行日志
        bot_ready(object) 拿到的 bot
        failed(str)      失败原因
    """

    line = QtCore.pyqtSignal(str)
    bot_ready = QtCore.pyqtSignal(object)
    failed = QtCore.pyqtSignal(str)

    def __init__(self, account, password, channel=None, srv=None, parent=None, role_binding=None):
        """记录登录资料。"""
        super().__init__(parent)
        self.account = account
        self.password = password
        self.channel = channel
        self.srv = srv
        self.role_binding = role_binding

    def log(self, s):
        """发一行日志。"""
        self.line.emit(str(s))

    def run(self):
        """线程入口：登录 → 拿角色 → 进服 → 发 bot。"""
        try:
            import panel_window as PW
        except Exception as e:
            self.failed.emit("导入 panel_window 失败：%s: %s"
                             % (type(e).__name__, e))
            return
        try:
            if self.isInterruptionRequested():
                self.failed.emit("已停止登录")
                return
            bot, _ol, _roles, role = PW.login_and_connect(
                self.account, self.password, self.channel, self.srv,
                log=self.log, role_binding=self.role_binding)
            if self.isInterruptionRequested():
                bot.close()
                self.failed.emit("已停止登录")
                return
            self.log("[登录] ✅ %s @ %s"
                     % (role.get("name"), role.get("srv_id")))
            self.bot_ready.emit(bot)
        except Exception as e:
            self.failed.emit("%s: %s" % (type(e).__name__, e))


# ======================================================================
# 单张任务卡片
# ======================================================================
class TaskCard(QtWidgets.QFrame):
    """单个任务的卡片。

    显示：勾选框 | 任务名 | 分类 | 状态图标 + 文案 | 结果文本
          主要参数摘要（内联编辑后实时刷新）
          [⚙ 参数] [▶ 运行] [设置]
          展开后：参数编辑区（本卡片内，不弹窗）

    信号：
        run_requested(str)      点了「运行」（带任务 key）
        checked_changed()       勾选状态变了
        params_changed(str)     参数改了（带任务 key，宿主负责落盘/记日志）
    """

    run_requested = QtCore.pyqtSignal(str)
    checked_changed = QtCore.pyqtSignal()
    params_changed = QtCore.pyqtSignal(str)

    def __init__(self, task, runner_getter=None, parent=None):
        """初始化。

        参数：
            task —— `task_registry.Task` 实例
            runner_getter —— 无参 callable，返回 `task_runner.Runner` 或 None；
                             None/未给 ⇒ 本卡片不能直跑（点了只提示未登录）
            parent —— 父控件
        """
        super().__init__(parent)
        self.task = task
        self._runner_getter = runner_getter
        self._host = None            # 宿主面板（有就交给它调度后台线程）
        self._state = "todo"
        self._result_text = ""
        # ---- 内联参数编辑（C 批次）----
        self._spec = _task_spec(task.key)          # TASK_PARAMS[key]
        self._specs = list(self._spec.get("params") or [])
        self._params = None                        # 当前值（懒加载）
        self._editor = None                        # InlineParamsEditor（懒建）
        self._expanded = False
        self._preset_box = None
        self._preset_cb = None
        self._preset_msg = ""
        self.setObjectName("taskCard")
        self.setAttribute(QtCore.Qt.WA_StyledBackground, True)
        self.setFixedWidth(CARD_WIDTH)
        self.setToolTip(self._tooltip())
        self._build()
        self.set_state("todo", "")

    # ---------- 构建 ----------
    def _tooltip(self):
        """卡片悬停提示：key / 分类 / 说明 / 探测命令。"""
        t = self.task
        parts = ["%s  (%s)" % (t.name, t.key), "分类：%s" % t.category]
        if getattr(t, "desc", ""):
            parts.append(str(t.desc))
        if getattr(t, "probe", None):
            parts.append("探测命令：%s" % t.probe)
        if getattr(t, "need_team", False):
            parts.append("需要战斗阵容")
        return "\n".join(parts)

    def _build(self):
        """搭卡片内部控件。"""
        v = QtWidgets.QVBoxLayout(self)
        v.setContentsMargins(8, 6, 8, 6)
        v.setSpacing(3)

        # 第一行：勾选 + 任务名
        row1 = QtWidgets.QHBoxLayout()
        row1.setSpacing(4)
        self.chk = QtWidgets.QCheckBox()
        self.chk.setChecked(bool(getattr(self.task, "default", True)))
        self.chk.setToolTip("勾选后可点顶部「运行勾选」批量跑")
        self.chk.stateChanged.connect(self._on_check)
        row1.addWidget(self.chk)

        self.lb_name = QtWidgets.QLabel()
        self.lb_name.setTextFormat(QtCore.Qt.PlainText)
        f = self.lb_name.font()
        f.setBold(True)
        f.setPointSizeF(max(8.0, f.pointSizeF() + 0.5))
        self.lb_name.setFont(f)
        row1.addWidget(self.lb_name, 1)
        v.addLayout(row1)

        # 第二行：分类 + 状态
        row2 = QtWidgets.QHBoxLayout()
        row2.setSpacing(4)
        self.lb_cat = QtWidgets.QLabel(str(getattr(self.task, "category", "")))
        self.lb_cat.setStyleSheet(
            "color:%s;font-size:10px;background:%s;"
            "border:1px solid %s;border-radius:3px;padding:0px 4px;"
            % (C["text_dim"], C["panel2"], C["border"]))
        row2.addWidget(self.lb_cat, 0)
        self.lb_state = QtWidgets.QLabel()
        self.lb_state.setTextFormat(QtCore.Qt.PlainText)
        self.lb_state.setAlignment(QtCore.Qt.AlignRight | QtCore.Qt.AlignVCenter)
        row2.addWidget(self.lb_state, 1)
        v.addLayout(row2)

        # 第三行：结果文本（省略号，完整内容看 tooltip）
        self.lb_result = QtWidgets.QLabel()
        self.lb_result.setTextFormat(QtCore.Qt.PlainText)
        self.lb_result.setStyleSheet(
            "color:%s;font-size:10px;" % C["text_mute"])
        self.lb_result.setFixedHeight(14)
        v.addWidget(self.lb_result)

        # 第三行半：主要参数摘要（1~3 个关键参数的当前值）
        self.lb_sum = QtWidgets.QLabel()
        self.lb_sum.setTextFormat(QtCore.Qt.PlainText)
        self.lb_sum.setStyleSheet("color:%s;font-size:10px;" % C["text_dim"])
        self.lb_sum.setFixedHeight(14)
        v.addWidget(self.lb_sum)

        # 第四行：按钮
        row4 = QtWidgets.QHBoxLayout()
        row4.setSpacing(4)
        self.btn_run = QtWidgets.QPushButton("运行")
        self.btn_run.setToolTip("只跑这一个任务（后台线程）")
        self.btn_run.setCursor(QtCore.Qt.PointingHandCursor)
        self.btn_run.setFixedHeight(22)
        self.btn_run.clicked.connect(self._on_run_clicked)
        row4.addWidget(self.btn_run, 1)

        # ⚙ 参数：内联展开编辑区；没有配置的任务禁用（16 个）
        self.btn_params = QtWidgets.QPushButton("⚙ 参数")
        self.btn_params.setCursor(QtCore.Qt.PointingHandCursor)
        self.btn_params.setFixedHeight(22)
        self.btn_params.clicked.connect(self.toggle_params)
        row4.addWidget(self.btn_params, 0)

        self.btn_cfg = QtWidgets.QPushButton("设置")
        self.btn_cfg.setToolTip("编辑这个任务的参数")
        self.btn_cfg.setCursor(QtCore.Qt.PointingHandCursor)
        self.btn_cfg.setFixedHeight(22)
        self.btn_cfg.clicked.connect(self._on_cfg_clicked)
        row4.addWidget(self.btn_cfg, 0)
        v.addLayout(row4)

        # 第五行：内联参数编辑区（懒建，默认隐藏）
        self._params_box = QtWidgets.QVBoxLayout()
        self._params_box.setContentsMargins(0, 0, 0, 0)
        self._params_box.setSpacing(3)
        v.addLayout(self._params_box)
        self._setup_params_ui()

        self._paint()
        self.lb_name.setText(self._elide(self.task.name, self.lb_name))

    # ---------- 内联参数编辑（C 批次）----------
    def _setup_params_ui(self):
        """参数按钮的初始态 + 正面摘要（**不建编辑器**，保持懒加载）。"""
        if not self._specs:
            self.btn_params.setEnabled(False)
            self.btn_params.setText("无可配参数")
            self.btn_params.setToolTip(
                "这个任务在 task_config.TASK_PARAMS 里没有参数定义\n"
                "（88 个任务里有 16 个属于这种情况）")
        else:
            self.btn_params.setToolTip(
                "内联展开参数编辑区（%d 项）\n一点即改，改完立刻存盘"
                % len(self._specs))
        self._refresh_summary()

    def param_values(self):
        """当前参数值（编辑器已建 ⇒ 取控件里的；否则取宿主给的/默认值）。"""
        if self._editor is not None:
            return self._editor.values()
        return dict(self._params or self.defaults())

    def defaults(self):
        """该任务的出厂默认参数值。"""
        return {s.get("name"): s.get("default") for s in self._specs
                if s.get("name") is not None}

    def set_params(self, values):
        """外部灌值（面板载入 task_params.json 时用）。"""
        self._params = dict(values or {})
        if self._editor is not None:
            self._editor.set_values(self._params, silent=True)
        self._refresh_summary()

    def _refresh_summary(self):
        """刷新卡片正面的「主要参数：…」和已改标记。"""
        if not self._specs:
            self.lb_sum.setText("")
            self.lb_sum.setToolTip("")
            return
        cur = self.param_values()
        txt = _summary_text(self._specs, cur, 3)
        mods = [n for n in cur if n in cur and cur.get(n) != self.defaults().get(n)]
        prefix = ""
        if mods:
            prefix = "已改·"
            self.lb_sum.setStyleSheet(
                "color:%s;font-size:10px;" % C["gold"])
        else:
            self.lb_sum.setStyleSheet(
                "color:%s;font-size:10px;" % C["text_dim"])
        self.lb_sum.setText(self._elide(prefix + "主要参数：" + txt,
                                        self.lb_sum))
        full = ["%s（%s）= %s" % (s.get("label"), s.get("name"),
                                  _fmt_value(s, cur.get(s.get("name"))))
                for s in self._specs]
        self.lb_sum.setToolTip(
            "当前参数（共 %d 项，已改 %d 项）\n%s%s"
            % (len(self._specs), len(mods), "\n".join(full),
               ("\n\n预设：" + self._preset_msg) if self._preset_msg else ""))

    def is_params_expanded(self):
        """参数编辑区是否展开。"""
        return bool(self._expanded)

    def toggle_params(self):
        """「⚙ 参数」：内联展开 / 收起（第一次展开时才真建控件）。"""
        if not self._specs:
            self._warn("无可配参数",
                       "任务「%s」在 task_config.TASK_PARAMS 里没有参数定义。"
                       % getattr(self.task, "name", self.task.key))
            return False
        self.set_params_expanded(not self._expanded)
        return self._expanded

    def set_params_expanded(self, on):
        """展开/收起参数编辑区（对外 API，自检也走这个）。"""
        if not self._specs:
            return False
        if on:
            self._ensure_editor()
        self._expanded = bool(on)
        if self._editor is not None:
            self._editor.setVisible(self._expanded)
        if self._preset_box is not None:
            self._preset_box.setVisible(self._expanded)
        self.btn_params.setText("收起" if self._expanded else "⚙ 参数")
        self.updateGeometry()
        self._relayout()
        return self._expanded

    def _ensure_editor(self):
        """懒建参数编辑区（一张卡只在第一次展开时建一次）。"""
        if self._editor is not None or not self._specs:
            return self._editor
        values = dict(self._params or self.defaults())
        self._editor = InlineParamsEditor(
            self.task.key, self._specs, values, parent=self)
        self._editor.changed.connect(self._on_param_changed)
        self._editor.reset_requested.connect(self.reset_params)
        self._params_box.addWidget(self._editor)
        self._params_box.addWidget(self._build_preset_row())
        self._editor.setVisible(False)
        self._preset_box.setVisible(False)
        return self._editor

    def _build_preset_row(self):
        """预设行：下拉选预设 + [存为预设] [应用] [删]。"""
        box = QtWidgets.QWidget(self)
        h = QtWidgets.QHBoxLayout(box)
        h.setContentsMargins(0, 0, 0, 0)
        h.setSpacing(3)
        self._preset_cb = QtWidgets.QComboBox()
        self._preset_cb.setToolTip(
            "参数预设（task_param_presets.json）\n"
            "选一个再点「套用」；点「存预设」把当前值存进所选/新建的预设")
        h.addWidget(self._preset_cb, 1)
        b_save = QtWidgets.QPushButton("存预设")
        b_save.setToolTip("把本卡当前参数存成一个预设（可覆盖同名）")
        b_save.clicked.connect(self._on_preset_save)
        h.addWidget(b_save, 0)
        b_apply = QtWidgets.QPushButton("套用")
        b_apply.setToolTip("把所选预设套到本卡（立刻存盘）")
        b_apply.clicked.connect(self._on_preset_apply)
        h.addWidget(b_apply, 0)
        b_del = QtWidgets.QPushButton("删")
        b_del.setToolTip("删除所选预设")
        b_del.clicked.connect(self._on_preset_delete)
        h.addWidget(b_del, 0)
        self._preset_box = box
        self.reload_presets()
        return box

    def reload_presets(self):
        """重新读预设文件，刷新下拉。"""
        if self._preset_cb is None:
            return
        data = load_presets()
        keep = self._preset_cb.currentText()
        self._preset_cb.blockSignals(True)
        self._preset_cb.clear()
        for name in sorted(data):
            n = len(data[name]) if isinstance(data[name], dict) else 0
            self._preset_cb.addItem("%s（%d 个任务）" % (name, n), name)
        self._preset_cb.blockSignals(False)
        if keep:
            i = self._preset_cb.findText(keep)
            if i >= 0:
                self._preset_cb.setCurrentIndex(i)

    def _preset_name(self):
        """当前下拉选中的预设名（没有 ⇒ 空串）。"""
        if self._preset_cb is None:
            return ""
        return str(self._preset_cb.currentData() or "")

    def _on_preset_save(self):
        """存预设：本卡当前值 → 所选预设（同名合并）。"""
        name = self._preset_name()
        if not name:
            name = self._ask_preset_name()
        if not name:
            return
        vals = {self.task.key: self.param_values()}
        ok = preset_save(name, vals, merge=True)
        self._preset_msg = ("已存入预设「%s」" % name) if ok else "存预设失败"
        self.reload_presets()
        self._refresh_summary()
        self._log("[预设] %s：%s → %s"
                  % ("存" if ok else "失败", name, self.task.key))

    def _on_preset_apply(self):
        """套用预设：只填本任务有的那几个参数。"""
        name = self._preset_name()
        if not name:
            self._log("[预设] 先选一个预设")
            return
        data = load_presets().get(name) or {}
        vals = data.get(self.task.key) if isinstance(data, dict) else None
        if not isinstance(vals, dict):
            self._preset_msg = "预设「%s」里没有本任务" % name
            self._log("[预设] %s" % self._preset_msg)
            return
        cur = self.param_values()
        cur.update({k: v for k, v in vals.items() if k in cur})
        self._apply_params(cur, note="套用预设「%s」" % name)
        self._preset_msg = "已套用「%s」" % name
        self._refresh_summary()

    def _on_preset_delete(self):
        """删预设。"""
        name = self._preset_name()
        if not name:
            return
        ok = preset_delete(name)
        self._preset_msg = ("已删预设「%s」" % name) if ok else "删预设失败"
        self.reload_presets()
        self._refresh_summary()

    def _ask_preset_name(self):
        """问一个预设名（弹窗，预填「预设N」）。"""
        n = len(load_presets()) + 1
        if _headless() or not self.isVisible():
            return "预设%d" % n
        try:
            text, ok = QtWidgets.QInputDialog.getText(
                self.window(), "存为预设", "预设名（如：稳重模式 / 激进模式）",
                QtWidgets.QLineEdit.Normal, "预设%d" % n)
            return str(text or "").strip() if ok else ""
        except Exception:
            return ""

    def _on_param_changed(self, _key=None):
        """编辑区里改了某个参数 → 即时存盘 + 刷摘要 + 通知宿主。"""
        vals = self.param_values()
        self._params = dict(vals)
        mods = self.modified_names()
        self._save_params(vals)
        self._refresh_summary()
        if mods:
            self.btn_params.setToolTip(
                "已改 %d 项：%s\n（改动已立即存盘）"
                % (len(mods), "、".join(mods[:6])))
        try:
            self.params_changed.emit(self.task.key)
        except Exception:
            pass

    def _apply_params(self, values, note=""):
        """整批灌值 + 存盘 + 刷摘要（恢复默认 / 套预设走这里）。"""
        self._params = dict(values or {})
        if self._editor is not None:
            self._editor.set_values(self._params, silent=True)
        self._save_params(self._params)
        self._refresh_summary()
        if note:
            self._log("[参数] %s：%s" % (getattr(self.task, "name",
                                                self.task.key), note))
        try:
            self.params_changed.emit(self.task.key)
        except Exception:
            pass

    def reset_params(self, *_a):
        """「恢复默认」：全部参数改回 task_config 的默认值并存盘。"""
        self._apply_params(self.defaults(), note="已恢复默认")
        return self.param_values()

    def modified_names(self):
        """被改过的参数名列表。"""
        cur = self.param_values()
        d = self.defaults()
        return [n for n in cur if cur.get(n) != d.get(n)]

    def _save_params(self, vals):
        """把本任务的参数合并进 task_params.json（只动自己那一段）。

        为什么每次全读全写：`save_params()` 是整文件覆盖，直接拿旧字典写
        会把别处（设置对话框/另一个卡片）刚改的值冲掉，所以这里现读现合并。
        """
        if not self._specs:
            return False
        try:
            import task_config as TC
            data = TC.load_params()
            data[self.task.key] = dict(vals)
            ok = bool(TC.save_params(data))
        except Exception as e:
            ok = False
            self._log("[参数] 存盘失败 %s: %s" % (type(e).__name__, e))
        host = self._host
        if host is not None and hasattr(host, "_params"):
            try:
                if not isinstance(host._params, dict):
                    host._params = {}
                host._params[self.task.key] = dict(vals)
            except Exception:
                pass
        return ok

    def _log(self, s):
        """往宿主日志框写一行（没宿主就 print）。"""
        host = self._host
        if host is not None and hasattr(host, "append_log"):
            try:
                host.append_log(str(s))
                return
            except Exception:
                pass
        try:
            print(str(s))
        except Exception:
            pass

    def _relayout(self):
        """通知宿主重算流式布局（卡片高度变了，得让 FlowLayout 知道）。"""
        self.updateGeometry()
        host = self._host
        if host is not None and hasattr(host, "_relayout_card"):
            try:
                host._relayout_card(self)
            except Exception:
                pass

    def _elide(self, text, label):
        """按 label 宽度把文本省略成 `xxx…`。"""
        fm = label.fontMetrics()
        w = CARD_WIDTH - 46
        return fm.elidedText(str(text), QtCore.Qt.ElideRight, max(40, w))

    # ---------- 样式 ----------
    def _paint(self):
        """按当前状态刷样式表（边框色随状态变，一眼看出结果）。"""
        icon, _txt, color = _STATE_META.get(self._state, _STATE_META["todo"])
        border = C["border"]
        if self._state == "running":
            border = C["accent"]
        elif self._state == "done":
            border = C["ok"]
        elif self._state == "fail":
            border = C["err"]
        elif self._state == "skip":
            border = C["purple"]
        hover = C["border_hi"]
        self.setStyleSheet(
            "QFrame#taskCard{background:%s;border:1px solid %s;"
            "border-left:3px solid %s;border-radius:8px;}"
            "QFrame#taskCard:hover{border-color:%s;"
            "border-left:3px solid %s;}"
            "QFrame#taskCard QLabel{background:transparent;color:%s;}"
            "QFrame#taskCard QPushButton{background:%s;color:%s;"
            "border:1px solid %s;border-radius:4px;font-size:11px;"
            "padding:1px 6px;}"
            "QFrame#taskCard QPushButton:hover{background:%s;"
            "border-color:%s;color:#ffffff;}"
            "QFrame#taskCard QPushButton:disabled{color:%s;"
            "border-color:%s;}"
            % (C["card"], border, color, hover, hover, C["text"],
               C["panel2"], C["text_dim"], C["border"], C["accent_dk"],
               hover, C["text_mute"], C["border"]))
        self.lb_state.setStyleSheet("color:%s;font-size:11px;" % color)
        self.lb_name.setStyleSheet("color:%s;" % C["text"])

    # ---------- 对外 API ----------
    def set_host(self, host):
        """绑定宿主面板（有宿主时「运行」交给它开后台线程）。"""
        self._host = host

    def key(self):
        """任务 key。"""
        return self.task.key

    def is_checked(self):
        """是否被勾选。"""
        return bool(self.chk.isChecked())

    def set_checked(self, checked):
        """设置勾选状态（不触发外部回调，避免批量操作时刷面板）。"""
        self.chk.blockSignals(True)
        self.chk.setChecked(bool(checked))
        self.chk.blockSignals(False)

    def set_state(self, state, text=""):
        """设置状态图标与结果文本。

        参数：
            state —— todo / running / done / ready / skip / fail
            text —— 结果文本（空则用状态默认文案）
        """
        self._state = state if state in _STATE_META else "todo"
        icon, word, _color = _STATE_META[self._state]
        self.lb_state.setText("%s %s" % (icon, word))
        self._result_text = str(text or "")
        self.lb_result.setText(self._elide(self._result_text, self.lb_result))
        if self._result_text:
            self.setToolTip(self._tooltip() + "\n结果：" + self._result_text)
        else:
            self.setToolTip(self._tooltip())
        running = self._state == "running"
        self.btn_run.setEnabled(not running)
        self.btn_run.setText("运行中…" if running else "运行")
        self._paint()

    def status_text(self):
        """当前状态文案（不含图标），供外部统计。"""
        return _STATE_META.get(self._state, _STATE_META["todo"])[1]

    # ---------- 交互 ----------
    def _on_check(self, _v=None):
        """勾选变化 → 通知宿主。"""
        try:
            self.checked_changed.emit()
        except Exception:
            pass

    def _on_run_clicked(self):
        """点「运行」：有宿主就交给它排后台线程，没有就同步跑。"""
        if self._host is not None and hasattr(self._host, "run_keys"):
            self.run_requested.emit(self.task.key)
            self._host.run_keys([self.task.key])
        else:
            self.run_task()

    def _on_cfg_clicked(self):
        """点「设置」：打开该任务的参数对话框（复用 config_dialog）。"""
        try:
            import config_dialog as CD
        except Exception as e:
            self._warn("设置不可用", "没找到 config_dialog：%s: %s"
                       % (type(e).__name__, e))
            return
        try:
            import task_config as TC
            dlg = CD.TaskConfigDialog(self.window(), self.task.key,
                                      TC.load_params())
            dlg.exec_()
        except Exception as e:
            self._warn("设置失败", "%s: %s" % (type(e).__name__, e))

    def _warn(self, title, msg):
        """弹个提示框；无头/不可见时只打日志，避免无头环境卡死或崩溃。"""
        if self.isVisible() and _notify(self, title, msg, warn=True):
            return
        try:
            print("[%s] %s" % (title, msg))
        except Exception:
            pass

    def run_task(self):
        """同步执行本卡片的任务（无宿主时用；有宿主请走后台线程）。

        返回：
            TaskResult 或 None（未登录 / 异常）
        """
        getter = self._runner_getter
        runner = None
        if callable(getter):
            try:
                runner = getter()
            except Exception as e:
                self.set_state("fail", "%s: %s" % (type(e).__name__, e))
                return None
        if runner is None:
            self.set_state("skip", "未登录")
            self._warn("未登录",
                       "还没有可用的 bot。\n请先在上方登录，"
                       "或把 bot 通过 bot_getter 传给面板。")
            return None
        self.set_state("running", "")
        try:
            res = runner.run_task(self.task)
        except Exception as e:
            msg = "%s: %s" % (type(e).__name__, e)
            self.set_state("fail", msg)
            return None
        state, text = _state_of_result(res)
        self.set_state(state, str(getattr(res, "detail", "") or ""))
        return res


# ======================================================================
# 任务操作台
# ======================================================================
class TaskConsolePanel(QtWidgets.QWidget):
    """任务操作台 —— 88 个任务卡片化。

    布局：
        顶部：账号选择 + [登录] + [全部运行] + [停止] + 进度条
        筛选：分类下拉 + 搜索框 + 「只显示默认启用」
        中间：QScrollArea + FlowLayout 卡片网格（分批懒加载）
        底部：实时日志（QPlainTextEdit，只读滚动）
    """

    login_ready = QtCore.pyqtSignal(object)
    login_failed = QtCore.pyqtSignal(str)
    tasks_finished = QtCore.pyqtSignal(int, int)

    def __init__(self, bot_getter=None, parent=None, log=None):
        """初始化。

        参数：
            bot_getter —— 无参 callable，返回当前 bot（可能是 None）
            parent —— 父控件
            log —— 外部日志回调（每行也会写进面板底部日志框）
        """
        super().__init__(parent)
        self.bot_getter = bot_getter or (lambda: None)
        self._ext_log = log
        self._bot = None                  # 本面板自己登录拿到的 bot
        self._tasks = {}                  # key -> Task（保序）
        self._status = {}                 # key -> {state, text}（懒加载靠它）
        self._checked = set()             # 勾选的 key（与卡片解耦）
        self._cards = {}                  # key -> TaskCard（已建出来的）
        self._filtered = []               # 当前筛选后的 key 顺序
        self._shown = 0                   # 已渲染张数
        self._worker = None               # 当前运行线程
        self._login_worker = None
        self._session_worker = None
        self._login_busy = False
        self._task_busy = False
        self._login_attempted = False
        self._shared_login = None
        self._login_blocked = False
        self._login_candidate = None
        self._login_error = ""
        self._login_secrets = ()
        self._session_secrets = ()
        self._pending_totals = None
        self._control_states = []
        self._operation_host = None
        self._closing = False
        self._close_timer = QtCore.QTimer(self)
        self._close_timer.setSingleShot(True)
        self._close_timer.timeout.connect(self.close)
        self._params = None
        self._formation = None
        self._params_modified = 0    # 参数被改过的卡片数（计数标签用）
        self._build_ui()
        self._load_tasks()
        self._fill_accounts()
        self.refresh_cards()

    # ================================================================
    # 界面搭建
    # ================================================================
    def _build_ui(self):
        """搭整个面板的骨架。"""
        v = QtWidgets.QVBoxLayout(self)
        v.setContentsMargins(8, 8, 8, 8)
        v.setSpacing(6)

        v.addLayout(self._build_top_bar())
        v.addLayout(self._build_filter_bar())
        v.addLayout(self._build_param_bar())
        v.addLayout(self._build_daily_bar())   # ★ 日常预设（全流程）

        self.splitter = QtWidgets.QSplitter(QtCore.Qt.Vertical)
        self.splitter.setChildrenCollapsible(False)
        self.splitter.addWidget(self._build_card_area())
        self.splitter.addWidget(self._build_log_area())
        self.splitter.setStretchFactor(0, 4)
        self.splitter.setStretchFactor(1, 1)
        self.splitter.setSizes([620, 200])
        v.addWidget(self.splitter, 1)

    def _build_top_bar(self):
        """顶部条：账号、密码、登录、全部运行、停止、进度条。"""
        bar = QtWidgets.QHBoxLayout()
        bar.setSpacing(6)

        bar.addWidget(QtWidgets.QLabel("账号"))
        self.cb_account = QtWidgets.QComboBox()
        self.cb_account.setMinimumWidth(180)
        self.cb_account.setEditable(True)
        self.cb_account.setToolTip("来自账号池（panel_window.load_account_pool）")
        bar.addWidget(self.cb_account, 0)

        bar.addWidget(QtWidgets.QLabel("密码"))
        self.ed_password = QtWidgets.QLineEdit()
        self.ed_password.setEchoMode(QtWidgets.QLineEdit.Password)
        self.ed_password.setMaximumWidth(140)
        self.ed_password.setPlaceholderText("留空则用账号池里的")
        self.cb_account.currentIndexChanged.connect(self._account_changed)
        self.cb_account.editTextChanged.connect(self._account_text_changed)
        bar.addWidget(self.ed_password, 0)

        self.btn_login = QtWidgets.QPushButton("登录")
        self.btn_login.setToolTip("登录并进服（登录成功后才能跑任务）")
        self.btn_login.clicked.connect(self.do_login)
        bar.addWidget(self.btn_login, 0)

        bar.addSpacing(12)
        self.btn_run_all = QtWidgets.QPushButton("▶ 全部运行")
        self.btn_run_all.setToolTip("运行当前筛选出的全部任务")
        self.btn_run_all.clicked.connect(self.run_all)
        bar.addWidget(self.btn_run_all, 0)

        self.btn_run_sel = QtWidgets.QPushButton("▶ 运行勾选")
        self.btn_run_sel.setToolTip("只运行打了勾的任务")
        self.btn_run_sel.clicked.connect(self.run_selected)
        bar.addWidget(self.btn_run_sel, 0)

        self.btn_stop = QtWidgets.QPushButton("■ 停止")
        self.btn_stop.setToolTip("跑完手上这个就停，不再取下一个")
        self.btn_stop.clicked.connect(self.stop)
        self.btn_stop.setEnabled(False)
        bar.addWidget(self.btn_stop, 0)

        bar.addSpacing(10)
        self.progress = QtWidgets.QProgressBar()
        self.progress.setRange(0, 100)
        self.progress.setValue(0)
        self.progress.setTextVisible(True)
        self.progress.setMinimumWidth(180)
        self.progress.setMaximumHeight(18)
        bar.addWidget(self.progress, 1)

        self.lb_count = QtWidgets.QLabel("共 0 张卡片")
        self.lb_count.setStyleSheet("color:%s;" % C["text_dim"])
        bar.addWidget(self.lb_count, 0)
        return bar

    def _build_filter_bar(self):
        """筛选条：分类、搜索、只显示默认启用、全选/清空。"""
        bar = QtWidgets.QHBoxLayout()
        bar.setSpacing(6)

        bar.addWidget(QtWidgets.QLabel("筛选"))
        self.cb_category = QtWidgets.QComboBox()
        self.cb_category.setMinimumWidth(160)
        self.cb_category.setToolTip("按 Task.category 自动收集")
        self.cb_category.currentIndexChanged.connect(
            lambda _i: self.refresh_cards())
        bar.addWidget(self.cb_category, 0)

        self.ed_search = QtWidgets.QLineEdit()
        self.ed_search.setPlaceholderText("搜索任务名 / key / 说明…")
        self.ed_search.setClearButtonEnabled(True)
        # 防抖：连续打字不每键重建 88 张卡片
        self._search_timer = QtCore.QTimer(self)
        self._search_timer.setSingleShot(True)
        self._search_timer.setInterval(220)
        self._search_timer.timeout.connect(lambda: self.refresh_cards())
        self.ed_search.textChanged.connect(
            lambda _s: self._search_timer.start())
        bar.addWidget(self.ed_search, 1)

        self.chk_default_only = QtWidgets.QCheckBox("只显示默认启用")
        self.chk_default_only.setToolTip(
            "只看 Task.default=True 的任务（默认勾选的那批）")
        self.chk_default_only.stateChanged.connect(
            lambda _v: self.refresh_cards())
        bar.addWidget(self.chk_default_only, 0)

        self.btn_check_all = QtWidgets.QPushButton("全选")
        self.btn_check_all.setToolTip("把当前筛选出的任务全部勾上")
        self.btn_check_all.clicked.connect(lambda: self.set_all_checked(True))
        bar.addWidget(self.btn_check_all, 0)

        self.btn_check_none = QtWidgets.QPushButton("清空")
        self.btn_check_none.setToolTip("取消当前筛选出的任务的勾选")
        self.btn_check_none.clicked.connect(lambda: self.set_all_checked(False))
        bar.addWidget(self.btn_check_none, 0)
        return bar

    def _build_daily_bar(self):
        """★★★ 日常预设工具条（`daily_presets.py`）。

        ## 和下面「参数预设」的区别
        | | 参数预设 | 日常预设 |
        |---|---|---|
        | 存什么 | 只存参数值 | **任务清单 + 参数 + 来历说明** |
        | 用法 | 批量铺到筛选出的任务 | **一键走完一天流程** |
        | 文件 | task_param_presets.json | daily_presets.json |

        ## 内置 4 个（来自真实对话历史）
        - 💎 刷钻石优先  — 2026-10-19「派遣只要蓝色以上钻石」
        - 📋 日常全量      — 2026-10-18「所有号领挂机+点金+日常」
        - 🔥 周末重活      — 加精英赛/组队竞技/公会战
        - 🛡 只领不花      — 钻石见底时全 dry_run
        """
        bar = QtWidgets.QHBoxLayout()
        bar.setSpacing(6)
        lb = QtWidgets.QLabel("★ 日常预设")
        lb.setStyleSheet("color:%s;font-weight:bold;" % C.get("text", "#ddd"))
        bar.addWidget(lb, 0)

        self.cb_daily = QtWidgets.QComboBox()
        self.cb_daily.setMinimumWidth(210)
        self.cb_daily.setToolTip(
            "日常全流程预设（daily_presets.json）\n"
            "每个预设 = 一套完整任务清单 + 参数覆盖 + 来历说明")
        bar.addWidget(self.cb_daily, 0)

        self.btn_daily_info = QtWidgets.QPushButton("看详情")
        self.btn_daily_info.setToolTip("显示该预设的来历 / 要点 / 完整任务清单")
        self.btn_daily_info.clicked.connect(self._on_daily_info)
        bar.addWidget(self.btn_daily_info, 0)

        self.btn_daily_apply = QtWidgets.QPushButton("套用")
        self.btn_daily_apply.setToolTip(
            "把该预设的参数合并进 task_params.json（会先备份）")
        self.btn_daily_apply.clicked.connect(self._on_daily_apply)
        bar.addWidget(self.btn_daily_apply, 0)

        self.btn_daily_run = QtWidgets.QPushButton("★ 套用并跑全流程")
        self.btn_daily_run.setToolTip(
            "套用参数 → 按该预设的任务清单顺序执行")
        self.btn_daily_run.clicked.connect(self._on_daily_apply_and_run)
        bar.addWidget(self.btn_daily_run, 0)

        self.btn_daily_revert = QtWidgets.QPushButton("撤销")
        self.btn_daily_revert.setToolTip("从备份还原上一次套用前的参数")
        self.btn_daily_revert.clicked.connect(self._on_daily_revert)
        bar.addWidget(self.btn_daily_revert, 0)

        self.lb_daily_hint = QtWidgets.QLabel("")
        self.lb_daily_hint.setStyleSheet("color:%s;font-size:10px;"
                                         % C.get("text_mute", "#888"))
        bar.addWidget(self.lb_daily_hint, 1)
        self.reload_daily()
        return bar

    def reload_daily(self):
        """刷新「日常预设」下拉。"""
        cb = getattr(self, "cb_daily", None)
        if cb is None:
            return
        keep = cb.currentData()
        try:
            import daily_presets as DP
            items = DP.list_presets()
        except Exception as e:
            cb.blockSignals(True)
            cb.clear()
            cb.addItem("(预设模块不可用)", None)
            cb.blockSignals(False)
            self.append_log("预设模块导入失败: %s" % e)
            return
        cb.blockSignals(True)
        cb.clear()
        for k, nm, ic, n, desc in items:
            cb.addItem("%s %s (%d任务)" % (ic, nm, n), k)
            cb.setItemData(cb.count() - 1, desc or "", QtCore.Qt.ToolTipRole)
        cb.blockSignals(False)
        if keep:
            j = cb.findData(keep)
            if j >= 0:
                cb.setCurrentIndex(j)
        if items:
            self.lb_daily_hint.setText("共 %d 个预设，选中后点「看详情」看来历"
                                       % len(items))

    def _daily_key(self):
        cb = getattr(self, "cb_daily", None)
        return (cb.currentData() if cb else None) or ""

    def _on_daily_info(self):
        key = self._daily_key()
        if not key:
            self.append_log("请先选一个日常预设")
            return
        try:
            import daily_presets as DP
            txt = DP.render_text(key)
        except Exception as e:
            self.append_log("读取失败: %s" % e)
            return
        if _headless():
            self.append_log("[预设详情] " + txt)
            return
        dlg = QtWidgets.QDialog(self)
        dlg.setWindowTitle("日常预设详情 - " + key)
        dlg.resize(760, 640)
        v = QtWidgets.QVBoxLayout(dlg)
        te = QtWidgets.QPlainTextEdit()
        te.setReadOnly(True)
        te.setPlainText(txt)
        v.addWidget(te, 1)
        h = QtWidgets.QHBoxLayout()
        h.addStretch(1)
        b = QtWidgets.QPushButton("关闭")
        b.clicked.connect(dlg.accept)
        h.addWidget(b)
        v.addLayout(h)
        dlg.exec_()

    def _on_daily_apply(self):
        if (getattr(self, "_login_busy", False) or getattr(self, "_task_busy", False)
                or self._worker is not None and self._worker.isRunning()):
            self.append_log("[提示] 已有任务在跑，未修改预设参数")
            return
        key = self._daily_key()
        if not key:
            self.append_log("请先选一个日常预设")
            return
        try:
            import daily_presets as DP
        except Exception as e:
            self.append_log("预设模块不可用: %s" % e)
            return
        r = DP.apply(key, log=lambda s: self.append_log(str(s)))
        if r.get("ok"):
            import task_config as TC
            self._params = TC.load_params()
            self.append_log("★ 已套用 %s：%d 项参数变更"
                           % (key, len(r.get("params_changed") or [])))
            self._refresh_cards_params()
        else:
            self.append_log("套用失败: " + str(r.get("msg")))

    def _on_daily_apply_and_run(self):
        """套用 + 按预设清单跑。"""
        if (getattr(self, "_login_busy", False) or getattr(self, "_task_busy", False)
                or self._worker is not None and self._worker.isRunning()):
            self.append_log("[提示] 已有任务在跑，未修改预设参数")
            return
        key = self._daily_key()
        if not key:
            self.append_log("请先选一个日常预设")
            return
        try:
            import daily_presets as DP
            r = DP.apply(key, log=lambda s: self.append_log(str(s)))
        except Exception as e:
            self.append_log("套用失败: %s" % e)
            return
        if not r.get("ok"):
            self.append_log("套用失败: " + str(r.get("msg")))
            return
        import task_config as TC
        self._params = TC.load_params()
        self._refresh_cards_params()
        tasks = r.get("tasks") or []
        self.append_log("★ 按预设清单执行 %d 个任务" % len(tasks))
        self.run_keys(tasks)

    def _on_daily_revert(self):
        if (getattr(self, "_login_busy", False) or getattr(self, "_task_busy", False)
                or self._worker is not None and self._worker.isRunning()):
            self.append_log("[提示] 已有任务在跑，未撤销预设参数")
            return
        try:
            import daily_presets as DP
            r = DP.revert(log=lambda s: self.append_log(str(s)))
        except Exception as e:
            self.append_log("撤销失败: %s" % e)
            return
        if r.get("ok"):
            import task_config as TC
            self._params = TC.load_params()
            self.append_log("★ 已撤销（参数已还原）")
            self._refresh_cards_params()
        else:
            self.append_log(str(r.get("msg")))

    def _refresh_cards_params(self):
        """参数改了 → 刷新卡片上的值。"""
        for card in (getattr(self, "_cards", None) or {}).values():
            for fn in ("reload_params_from_disk", "refresh_params"):
                f = getattr(card, fn, None)
                if callable(f):
                    try:
                        f()
                    except Exception:
                        pass
                    break

    def _run_one_key(self, tk):
        """Use the shared background executor independently of visible cards."""
        return self.run_keys([tk])

    def _build_param_bar(self):
        """参数工具条：预设下拉 + 套用到当前筛选 + 存为新预设。

        卡片里的「⚙ 参数」是**单任务**编辑；这里是**批量**套预设
        （如「稳重模式」「激进模式」一键铺到当前筛选出的所有任务）。
        """
        bar = QtWidgets.QHBoxLayout()
        bar.setSpacing(6)
        lb = QtWidgets.QLabel("参数预设")
        lb.setStyleSheet("color:%s;" % C["text_dim"])
        bar.addWidget(lb, 0)

        self.cb_preset = QtWidgets.QComboBox()
        self.cb_preset.setMinimumWidth(170)
        self.cb_preset.setToolTip(
            "参数预设（task_param_presets.json）\n"
            "存在卡片「⚙ 参数」里；这里选一个可批量套到当前筛选")
        bar.addWidget(self.cb_preset, 0)

        self.btn_preset_apply = QtWidgets.QPushButton("套用到筛选")
        self.btn_preset_apply.setToolTip("把所选预设套到当前筛选出的全部任务并立即存盘")
        self.btn_preset_apply.clicked.connect(self._on_apply_preset)
        bar.addWidget(self.btn_preset_apply, 0)

        self.btn_preset_save = QtWidgets.QPushButton("当前存为预设")
        self.btn_preset_save.setToolTip("把当前筛选出的任务参数整体存成一个预设")
        self.btn_preset_save.clicked.connect(self._on_save_preset)
        bar.addWidget(self.btn_preset_save, 0)

        self.lb_preset_hint = QtWidgets.QLabel(
            "卡片上「⚙ 参数」可直接改，改完立刻存盘")
        self.lb_preset_hint.setStyleSheet("color:%s;font-size:10px;"
                                          % C["text_mute"])
        bar.addWidget(self.lb_preset_hint, 1)
        self.reload_presets()
        return bar

    def reload_presets(self):
        """刷新顶部预设下拉（读 task_param_presets.json）。"""
        cb = getattr(self, "cb_preset", None)
        if cb is None:
            return
        keep = cb.currentData()
        data = load_presets()
        cb.blockSignals(True)
        cb.clear()
        if not data:
            cb.addItem("（还没有预设）", None)
        else:
            for name in sorted(data):
                v = data[name] if isinstance(data[name], dict) else {}
                cb.addItem("%s（%d 个任务）" % (name, len(v)), name)
        if keep:
            i = cb.findData(keep)
            if i >= 0:
                cb.setCurrentIndex(i)
        cb.blockSignals(False)
        # 卡片里的预设下拉也一起刷（已建的那些）
        for card in list(getattr(self, "_cards", {}).values()):
            try:
                card.reload_presets()
            except Exception:
                pass

    def _on_apply_preset(self):
        """顶部「套用到筛选」。"""
        name = self.cb_preset.currentData()
        if not name:
            self.append_log("[预设] 还没有任何预设，可点「当前存为预设」先存一个")
            return 0
        return self.apply_preset(name)

    def _on_save_preset(self):
        """顶部「当前存为预设」。"""
        name = ""
        n = len(load_presets()) + 1
        if not _headless() and self.isVisible():
            try:
                text, ok = QtWidgets.QInputDialog.getText(
                    self.window(), "存为预设",
                    "预设名（如：稳重模式 / 激进模式）",
                    QtWidgets.QLineEdit.Normal, "预设%d" % n)
                name = str(text or "").strip() if ok else ""
            except Exception:
                name = ""
        if not name:
            name = "预设%d" % n
        ok = self.save_preset_from_current(name)
        self.reload_presets()
        if ok:
            i = self.cb_preset.findData(name)
            if i >= 0:
                self.cb_preset.setCurrentIndex(i)
        return ok

    def _build_card_area(self):
        """中间：QScrollArea + FlowLayout 卡片网格。"""
        self.scroll = QtWidgets.QScrollArea()
        self.scroll.setWidgetResizable(True)
        self.scroll.setFrameShape(QtWidgets.QFrame.NoFrame)
        self.scroll.setHorizontalScrollBarPolicy(QtCore.Qt.ScrollBarAlwaysOff)
        self.scroll.setStyleSheet(
            "QScrollArea{background:%s;border:1px solid %s;"
            "border-radius:6px;}" % (C["bg"], C["border"]))
        self.flow = FlowLayout(parent=None, margin=8, h_spacing=8, v_spacing=8)
        self.flow_host = _FlowHost(self.flow)
        self.flow_host.setStyleSheet("background:%s;" % C["bg"])
        self.scroll.setWidget(self.flow_host)
        # 滚动到底 → 继续建下一批（懒加载）
        self.scroll.verticalScrollBar().valueChanged.connect(
            lambda _v: self._maybe_load_more())
        return self.scroll

    def _build_log_area(self):
        """底部：实时日志框。"""
        box = QtWidgets.QWidget()
        v = QtWidgets.QVBoxLayout(box)
        v.setContentsMargins(0, 2, 0, 0)
        v.setSpacing(2)

        row = QtWidgets.QHBoxLayout()
        row.setSpacing(6)
        lb = QtWidgets.QLabel("实时日志")
        lb.setStyleSheet("color:%s;" % C["text_dim"])
        row.addWidget(lb, 0)
        row.addStretch(1)
        btn_clear = QtWidgets.QPushButton("清空日志")
        btn_clear.clicked.connect(lambda: self.log_box.clear())
        row.addWidget(btn_clear, 0)
        v.addLayout(row)

        self.log_box = QtWidgets.QPlainTextEdit()
        self.log_box.setReadOnly(True)
        self.log_box.setMaximumBlockCount(LOG_MAX_LINES)
        self.log_box.setPlaceholderText("任务日志会实时出现在这里…")
        f = QtGui.QFont("Consolas")
        f.setStyleHint(QtGui.QFont.Monospace)
        f.setPointSizeF(8.5)
        self.log_box.setFont(f)
        self.log_box.setStyleSheet(
            "QPlainTextEdit{background:%s;color:%s;border:1px solid %s;"
            "border-radius:6px;}" % (C["bg2"], C["text_dim"], C["border"]))
        v.addWidget(self.log_box, 1)
        return box

    # ================================================================
    # 数据装载
    # ================================================================
    def _load_tasks(self):
        """载入 88 个任务 + 参数，并初始化勾选状态。"""
        self._tasks = {}
        try:
            import task_runner as TR
            self._tasks = dict(TR.build_tasks())
        except Exception as e:
            self.append_log("[错误] build_tasks 失败：%s: %s"
                            % (type(e).__name__, e))
        try:
            import task_config as TC
            self._params = TC.load_params()
        except Exception:
            self._params = None
        # 默认勾选 = Task.default
        self._checked = set(k for k, t in self._tasks.items()
                            if bool(getattr(t, "default", True)))
        self._fill_categories()

    def _fill_categories(self):
        """按 Task.category 自动填分类下拉（带数量）。"""
        self.cb_category.blockSignals(True)
        self.cb_category.clear()
        self.cb_category.addItem("全部分类（%d）" % len(self._tasks), None)
        counts = {}
        for t in self._tasks.values():
            c = str(getattr(t, "category", "") or "未分类")
            counts[c] = counts.get(c, 0) + 1
        ordered = sorted(counts, key=lambda c: (_CATEGORY_RANK.get(c, 999), c))
        for c in ordered:
            self.cb_category.addItem("%s（%d）" % (c, counts[c]), c)
        self.cb_category.blockSignals(False)
        self._category_counts = counts

    def _fill_accounts(self):
        """填账号下拉（账号池，可选依赖，失败就留空可手打）。"""
        try:
            import panel_window as PW
            pool = PW.load_account_pool()
        except Exception as e:
            self.append_log("[提示] 账号池不可用：%s: %s"
                            % (type(e).__name__, e))
            return
        self._pool = {}
        self.cb_account.clear()
        for e in pool or []:
            acc = str(e.get("account") or "").strip()
            if not acc:
                continue
            self._pool[acc] = e
            self.cb_account.addItem((e.get("primary_role") or {}).get("name")
                                    or e.get("note") or acc, e)
        self._account_changed()
        self.append_log("[账号池] %d 个账号" % len(self._pool))

    def _selected_account(self):
        data = self.cb_account.currentData()
        return data if (isinstance(data, dict) and self.cb_account.currentText()
                        == self.cb_account.itemText(self.cb_account.currentIndex())) else None

    def _account_changed(self, *_):
        data = self._selected_account()
        self.ed_password.setText(data.get("password", "") if data else "")

    def _account_text_changed(self, text):
        if text != self.cb_account.itemText(self.cb_account.currentIndex()):
            self.ed_password.clear()

    # ================================================================
    # 筛选 + 卡片重建（懒加载）
    # ================================================================
    def _matches(self, task):
        """当前筛选条件下这个任务是否显示。"""
        cat = self.cb_category.currentData()
        if cat is not None and str(getattr(task, "category", "")) != str(cat):
            return False
        if self.chk_default_only.isChecked() and not bool(
                getattr(task, "default", True)):
            return False
        kw = self.ed_search.text().strip().lower()
        if kw:
            hay = " ".join([
                str(getattr(task, "name", "")),
                str(getattr(task, "key", "")),
                str(getattr(task, "category", "")),
                str(getattr(task, "desc", "")),
            ]).lower()
            if kw not in hay:
                return False
        return True

    def refresh_cards(self):
        """按当前筛选条件重建卡片（先建首屏，剩下的滚动再建）。"""
        self._clear_cards()
        if (getattr(self, "_host_closing", False) or self._login_busy or self._task_busy):
            return
        self._filtered = [k for k, t in self._tasks.items() if self._matches(t)]
        self._shown = 0
        self._render_batch(FIRST_BATCH)
        self._update_count()
        # 内容不够一屏时，继续补到能填满视口为止
        self._fill_viewport()

    def _clear_cards(self):
        """清掉所有已建卡片（从布局与字典里都摘掉）。"""
        try:
            self.flow_host.setUpdatesEnabled(False)
        except Exception:
            pass
        while self.flow.count():
            item = self.flow.takeAt(0)
            w = item.widget() if item is not None else None
            if w is not None:
                w.setParent(None)
                w.deleteLater()
        self._cards.clear()
        self._shown = 0
        try:
            self.flow_host.setMinimumHeight(0)
            self.flow_host.setUpdatesEnabled(True)
        except Exception:
            pass

    def _render_batch(self, n):
        """再建 n 张卡片（按筛选顺序往后取）。

        参数：
            n —— 本次最多建几张
        返回：
            实际新建张数
        """
        made = 0
        total = len(self._filtered)
        while made < n and self._shown < total:
            key = self._filtered[self._shown]
            task = self._tasks.get(key)
            self._shown += 1
            if task is None:
                continue
            card = self._make_card(task)
            if card is not None:
                made += 1
        self._update_count()
        return made

    def _make_card(self, task):
        """建一张卡片并把已知状态/参数灌进去。

        参数：
            task —— Task 实例
        返回：
            TaskCard 或 None
        """
        try:
            card = TaskCard(task, runner_getter=self._runner_getter,
                            parent=self.flow_host)
        except Exception as e:
            self.append_log("[错误] 建卡片失败 %s：%s: %s"
                            % (getattr(task, "key", "?"),
                               type(e).__name__, e))
            return None
        card.set_host(self)
        card.set_checked(task.key in self._checked)
        # ★ 把当前参数灌进卡片（正面直接显示「主要参数：…」）
        try:
            card.set_params(self._params_for(task.key))
        except Exception as e:
            self.append_log("[提示] %s 参数装载失败：%s: %s"
                            % (getattr(task, "key", "?"),
                               type(e).__name__, e))
        card.checked_changed.connect(
            lambda k=task.key, c=card: self._on_card_checked(k, c))
        card.params_changed.connect(
            lambda k=task.key: self._on_card_params_changed(k))
        st = self._status.get(task.key)
        if st:
            card.set_state(st.get("state", "todo"), st.get("text", ""))
        self.flow.addWidget(card)
        self._cards[task.key] = card
        return card

    def _params_for(self, key):
        """取某个任务的当前参数（宿主缓存优先，缺失回落到默认值）。"""
        vals = None
        if isinstance(self._params, dict):
            vals = self._params.get(key)
        if not isinstance(vals, dict):
            vals = {}
            try:
                import task_config as TC
                vals = TC.defaults(key)
            except Exception:
                vals = {}
        return dict(vals)

    def _on_card_params_changed(self, key):
        """卡片里改了参数 → 本地缓存同步（落盘由卡片自己做）+ 计数刷新。"""
        card = self._cards.get(key)
        if card is not None:
            try:
                if not isinstance(self._params, dict):
                    self._params = {}
                self._params[key] = card.param_values()
            except Exception:
                pass
        mods = 0
        for k in self._cards:
            c = self._cards.get(k)
            try:
                if c is not None and c.modified_names():
                    mods += 1
            except Exception:
                pass
        self._params_modified = mods
        self._update_count()

    def _relayout_card(self, card=None):
        """卡片高度变了（展开/收起参数区）→ 让 FlowLayout 重算高度。"""
        try:
            if card is not None:
                card.adjustSize()
            host = self.flow_host
            host.updateGeometry()
            h = self.flow.heightForWidth(max(1, host.width()))
            if h > 0 and host.minimumHeight() != h:
                host.setMinimumHeight(h)
            if card is not None:
                # 卡片撑高后可能超出视口底部 ⇒ 顺手补一批（不影响懒加载语义）
                self._maybe_load_more()
        except Exception:
            pass

    # ---------- 参数预设（全局，一次性套到当前筛选）----------
    def apply_preset(self, name, keys=None):
        """把某个预设套到一批任务上（默认当前筛选出的全部）。

        参数：
            name —— 预设名（task_param_presets.json 的 key）
            keys —— 限定任务 key 列表（None ⇒ 当前筛选）
        返回：
            实际改了几个任务
        """
        if self.has_active_work() or getattr(self, "_host_closing", False):
            return 0
        data = load_presets().get(str(name)) or {}
        if not isinstance(data, dict):
            self.append_log("[预设] 没有这个预设：%s" % name)
            return 0
        keys = keys if keys is not None else self.visible_keys()
        n = 0
        touched = {}
        for key in keys:
            vals = data.get(key)
            if not isinstance(vals, dict):
                continue
            cur = self._params_for(key)
            before = dict(cur)
            cur.update({k: v for k, v in vals.items() if k in cur})
            if cur == before:
                continue
            touched[key] = cur
            n += 1
            card = self._cards.get(key)
            if card is not None:
                card._apply_params(cur, note="套用预设「%s」" % name)
        if touched:
            try:
                import task_config as TC
                pd = TC.load_params()
                for k, v in touched.items():
                    pd[k] = dict(v)
                TC.save_params(pd)
                if not isinstance(self._params, dict):
                    self._params = {}
                self._params.update(touched)
            except Exception as e:
                self.append_log("[预设] 存盘失败：%s: %s"
                                % (type(e).__name__, e))
        self.append_log("[预设] 「%s」套用到 %d 个任务" % (name, n))
        self._update_count()
        return n

    def save_preset_from_current(self, name, keys=None, merge=True):
        """把当前（筛选内的）参数存成预设。"""
        keys = keys if keys is not None else self.visible_keys()
        subset = {}
        for key in keys:
            if not _has_param_panel(key):
                continue
            subset[key] = self._params_for(key)
        ok = preset_save(name, subset, merge=merge)
        self.append_log("[预设] %s「%s」：%d 个任务"
                        % ("已保存" if ok else "保存失败", name, len(subset)))
        return ok

    def _on_card_checked(self, key, card):
        """卡片勾选变化 → 同步到 `self._checked` 集合。"""
        if card.is_checked():
            self._checked.add(key)
        else:
            self._checked.discard(key)
        self._update_count()

    def _maybe_load_more(self):
        """滚动条接近底部时补建下一批；没有滚动条就说明还没铺满，继续铺。"""
        sb = self.scroll.verticalScrollBar()
        if sb.maximum() <= 0:
            # ★ 关键：没滚动条 = 内容还没填满视口，用户根本滚不动，
            #   这里必须继续补卡，否则会永远停在首屏那 24 张。
            self._fill_viewport()
            return
        if sb.value() >= sb.maximum() - 120:
            if self._render_batch(BATCH):
                self._fill_viewport()

    def _fill_viewport(self):
        """视口没铺满就继续建（否则用户看不到滚动条、永远触发不了懒加载）。"""
        for _ in range(8):
            if self._shown >= len(self._filtered):
                return
            vp = self.scroll.viewport().height()
            need = self.flow.heightForWidth(max(1, self.scroll.viewport().width()))
            if need >= vp:
                return
            if not self._render_batch(BATCH):
                return

    def ensure_all_cards(self):
        """强制把当前筛选下所有卡片都建出来（自检 / 全量状态同步用）。

        返回：
            实际建出的卡片总数
        """
        while self._shown < len(self._filtered):
            if not self._render_batch(BATCH):
                break
        QtWidgets.QApplication.processEvents()
        return len(self._cards)

    def _update_count(self):
        """刷新「共 N 张 / 已跑 M」计数标签。"""
        total = len(self._filtered)
        built = len(self._cards)
        done = sum(1 for v in self._status.values()
                   if v.get("state") in ("done", "ready", "fail", "skip"))
        text = ("显示 %d/%d 张（已建 %d）· 已跑 %d · 勾选 %d"
                % (total, len(self._tasks), built, done, len(self._checked)))
        if getattr(self, "_params_modified", 0):
            text += " · 参数已改 %d" % self._params_modified
        self.lb_count.setText(text)

    def set_all_checked(self, checked):
        """全选 / 清空当前筛选出的任务。

        参数：
            checked —— True 全选，False 全清
        """
        for key in self._filtered:
            card = self._cards.get(key)
            if checked:
                self._checked.add(key)
            else:
                self._checked.discard(key)
            if card is not None:
                card.set_checked(checked)
        self._update_count()

    def visible_keys(self):
        """当前筛选出的 key 列表。"""
        return list(self._filtered)

    def checked_keys(self):
        """当前筛选出且勾选的 key 列表（找不到卡片的也算，靠 `self._checked`）。"""
        return [k for k in self._filtered if k in self._checked]

    # ================================================================
    # 运行调度
    # ================================================================
    def _current_bot(self):
        """取当前可用的 bot：先看本面板登录的，再问外部 getter。"""
        if getattr(self, "_host_closing", False) or self._login_busy or self._login_blocked:
            return None
        if self._shared_login is not None:
            from panel_window import shared_panel_bot
            return shared_panel_bot(self)
        if self._bot is not None:
            if getattr(self._bot, "cli", None) is not None:
                return self._bot
            self._bot = None
        if self._login_attempted:
            return None
        try:
            b = self.bot_getter()
        except Exception:
            b = None
        return b

    def _runner_getter(self):
        """给卡片用的 Runner 工厂：有 bot 才造，没有返回 None（= 未登录）。"""
        bot = self._current_bot()
        if bot is None:
            return None
        try:
            import task_runner as TR
            return TR.Runner(bot, log=self.append_log, params=self._params,
                             formation=self._formation)
        except Exception as e:
            self.append_log("[错误] 建 Runner 失败：%s: %s"
                            % (type(e).__name__, e))
            return None

    def run_all(self):
        """运行当前筛选出的全部任务（不受勾选影响）。"""
        from task_registry import automatic_task_keys
        keys = automatic_task_keys(self.visible_keys())
        if not keys:
            self.append_log("[提示] 当前筛选下没有任务")
            return
        self.run_keys(keys)

    def run_selected(self):
        """运行打了勾的任务（只在当前筛选内）。"""
        keys = self.checked_keys()
        if not keys:
            self.append_log("[提示] 没有勾选任何任务（可点「全选」）")
            return
        self.run_keys(keys)

    def run_keys(self, keys):
        """启动后台线程跑一串任务。

        参数：
            keys —— 任务 key 列表
        返回：
            True 已启动 / False 没启动（未登录、已有线程在跑等）
        """
        keys = list(keys or [])
        if not keys:
            return False
        if (getattr(self, "_host_closing", False) or getattr(self, "_login_busy", False)
                or getattr(self, "_task_busy", False)
                or self._worker is not None and self._worker.isRunning()):
            self.append_log("[提示] 已有任务在跑，先「停止」或等它跑完")
            return False
        bot = self._current_bot()
        if bot is None:
            self._not_logged_in(keys)
            return False
        if isinstance(self, TaskConsolePanel) and not self._begin_operation():
            return False
        # 清空这批任务的上次结果
        for k in keys:
            self._status.pop(k, None)
            card = self._cards.get(k)
            if card is not None:
                card.set_state("todo", "")
        self._ensure_cards(keys)
        self.progress.setRange(0, len(keys))
        self.progress.setValue(0)
        self.progress.setFormat("%v/%m")
        from copy import deepcopy
        self._task_busy = True
        self._pending_totals = None
        try:
            self._worker = _RunWorker(bot, keys, params=deepcopy(self._params),
                                      formation=self._formation)
            self._worker.line.connect(self.append_log)
            self._worker.task_done.connect(self._on_task_done)
            self._worker.progress.connect(self._on_progress)
            self._worker.all_done.connect(self._on_all_done)
            self._worker.finished.connect(self._on_thread_finished)
            self._set_running_ui(True)
            self._worker.start()
        except Exception as error:
            self.append_log("[执行器] 启动失败：" + type(error).__name__)
            for key in keys:
                self._status[key] = {"state": "fail", "text": "执行器启动失败：" + type(error).__name__}
                card = self._cards.get(key)
                if card is not None:
                    card.set_state("fail", self._status[key]["text"])
            self._pending_totals = (0, len(keys))
            self._on_thread_finished()
            return False
        return True

    def _ensure_cards(self, keys):
        """确保这批 key 的卡片都已建出来（否则状态更新到不了界面）。"""
        for key in keys:
            if key in self._cards:
                continue
            task = self._tasks.get(key)
            if task is None:
                continue
            if not self._matches(task):
                continue      # 不在当前筛选里，跑完只看日志
            self._make_card(task)

    def stop(self):
        """请求停止当前运行线程。"""
        if self._login_worker is not None:
            self._login_worker.requestInterruption()
            self._login_error = "已停止登录"
        w = self._worker
        if w is None:
            return
        self.append_log("[停止] 已请求停止，当前任务跑完就退出…")
        w.stop()

    # ---------- 信号槽 ----------
    def _on_task_done(self, key, ok, status_text):
        """收到一个任务的结果 → 更新卡片与统计。"""
        state = _state_of_status_text(ok, status_text)
        detail = ""
        w = self._worker
        if w is not None:
            detail = str(w.details.get(key, "") or "")
        self._status[key] = {"state": state, "text": detail or status_text}
        card = self._cards.get(key)
        if card is not None:
            card.set_state(state, detail or status_text)
        self._update_count()

    def _on_progress(self, done, total):
        """进度条推进。"""
        self.progress.setRange(0, max(1, total))
        self.progress.setValue(done)
        self.progress.setFormat("%d/%d" % (done, total))

    def _on_all_done(self, ok_n, total):
        self._pending_totals = (ok_n, total)

    def _on_thread_finished(self):
        """线程对象退出：清引用，避免残留。"""
        w = self._worker
        if w is not None and w.isRunning():
            return
        self._worker = None
        totals = self._pending_totals or (0, len(w.keys) if w is not None else 0)
        self._pending_totals = None
        self._task_busy = False
        self.append_log("[汇总] %d/%d 个任务成功或已就绪" % totals)
        self._end_operation()
        self.tasks_finished.emit(*totals)
        self._finish_close()

    def _set_running_ui(self, running):
        """运行中禁用重复启动的按钮。"""
        self.btn_run_all.setEnabled(not running)
        self.btn_run_sel.setEnabled(not running)
        self.btn_stop.setEnabled(bool(running))

    # ================================================================
    # 登录
    # ================================================================
    def do_login(self):
        """登录并进服（子线程，复用 panel_window.login_and_connect）。"""
        if getattr(self, "_host_closing", False) or self.has_active_work() or not self.isEnabled():
            return
        if self._login_worker is not None and self._login_worker.isRunning():
            return
        ent = self._selected_account() or {}
        acc = ent.get("account") or self.cb_account.currentText().strip()
        if not acc:
            self.append_log("[登录] 账号为空")
            return
        pw = self.ed_password.text()
        srv = None
        if not pw:
            pw = ent.get("password") or ""
        srv = ent.get("srv") or None
        ch = ent.get("channel") or None
        if not pw:
            self.append_log("[登录] 请填密码")
            return
        import panel_window as PW
        binding = ent.get("primary_role")
        try:
            existing = PW.shared_panel_login(self, acc, ch, binding, self._bot)
        except RuntimeError as error:
            self._login_blocked = True
            self.append_log("[登录] " + str(error))
            self.login_failed.emit(str(error))
            return
        self._login_blocked = False
        if existing is not None:
            if existing is not self._bot:
                self.release_owned_session()
                from copy import deepcopy
                self._shared_login = (acc, ch, deepcopy(binding))
            self._login_attempted = True
            self.append_log("[登录] 已复用现有会话，未重复登录：" + str(existing.role.get("name") or ""))
            self.login_ready.emit(existing)
            return
        if not self._begin_operation():
            return
        self.release_owned_session()
        self._shared_login = None
        self._login_attempted = True
        self._login_busy = True
        self._login_candidate = None
        self._login_error = ""
        self._login_secrets = (acc, pw)
        self.append_log("[登录] 正在连接所选账号…")
        try:
            self._login_worker = _LoginWorker(
                acc, pw, channel=ch, srv=srv, parent=self, role_binding=ent.get("primary_role"))
            self._login_worker.line.connect(self._on_login_log)
            self._login_worker.bot_ready.connect(self._on_bot_ready)
            self._login_worker.failed.connect(self._on_login_failed)
            self._login_worker.finished.connect(self._finish_login)
            self._login_worker.start()
        except Exception as error:
            self._login_error = type(error).__name__
            self._finish_login()

    def _on_login_log(self, text):
        from session_log import redact
        self.append_log(redact(text, secrets=self._login_secrets or self._session_secrets))

    def _on_bot_ready(self, bot):
        self._login_candidate = bot

    def _on_login_failed(self, msg):
        from session_log import redact
        self._login_error = redact(msg, secrets=self._login_secrets)

    def _finish_login(self):
        if not self._login_busy or (self._login_worker is not None and self._login_worker.isRunning()):
            return
        worker, self._login_worker = self._login_worker, None
        candidate, self._login_candidate = self._login_candidate, None
        error = self._login_error
        if getattr(self, "_host_closing", False) or (worker is not None and worker.isInterruptionRequested()):
            error = "已停止登录"
        if candidate is not None and not error:
            self._bot = candidate
            self._session_worker = worker
            self._session_secrets = self._login_secrets
            self.append_log("[登录] 已进服：" + str((candidate.role or {}).get("name") or ""))
        else:
            if candidate is not None:
                candidate.close()
            error = error or "未返回有效连接"
            self.append_log("[登录] 未完成：" + error)
        self._login_busy = False
        self._login_secrets = ()
        self._end_operation()
        if worker is not None and worker is not self._session_worker:
            worker.deleteLater()
        if self._bot is not None:
            self.login_ready.emit(self._bot)
        else:
            self.login_failed.emit(error)
        self._finish_close()

    def _not_logged_in(self, keys=None):
        """未登录时的统一提示（无头只写日志）。

        参数：
            keys —— 本次想跑的任务 key；给了就顺手把这些卡片标成「未登录」，
                    让用户一眼看出没跑起来，而不是停在 ⬜ 未跑。
        """
        msg = ("还没有可用的 bot：先在上方选账号点「登录」，"
               "或把已有 bot 通过 bot_getter 传进来。")
        self.append_log("[未登录] " + msg)
        for key in (keys or []):
            self._status[key] = {"state": "skip", "text": "未登录"}
            card = self._cards.get(key)
            if card is not None:
                card.set_state("skip", "未登录")
        self._update_count()
        if self.isVisible():
            _notify(self, "未登录", msg)

    # ================================================================
    # 日志
    # ================================================================
    def append_log(self, s):
        """写一行到日志框（同时转发给外部 log 回调）。"""
        text = str(s)
        try:
            self.log_box.appendPlainText(text)
            sb = self.log_box.verticalScrollBar()
            sb.setValue(sb.maximum())
        except Exception:
            pass
        if callable(self._ext_log):
            try:
                self._ext_log(text)
            except Exception:
                pass

    def log(self, s):
        """`append_log` 的别名（Runner/log 回调习惯用这个名字）。"""
        self.append_log(s)

    # ================================================================
    # 生命周期
    # ================================================================
    def release_owned_session(self):
        if self.has_active_work():
            return False
        if self._bot is not None:
            self._bot.close()
            self._bot = None
        if self._session_worker is not None:
            self._session_worker.deleteLater()
            self._session_worker = None
        self._session_secrets = ()
        return True

    def set_bot(self, bot):
        if self._shared_login is not None or self._login_blocked:
            return
        if self._bot is None and not self.has_active_work():
            self._login_attempted = False

    def has_active_work(self):
        return self._login_busy or self._task_busy or any(
            worker is not None and worker.isRunning() for worker in (self._worker, self._login_worker))

    def _begin_operation(self):
        host = self.window()
        acquire = getattr(host, "acquire_panel_operation", None)
        if callable(acquire):
            if not acquire(self):
                self.append_log("[提示] 数据窗口已有操作，未启动")
                return False
            self._operation_host = host
        self._search_timer.stop()
        controls = [self.flow_host] + [
            widget for widget in self.findChildren(QtWidgets.QWidget)
            if isinstance(widget, (QtWidgets.QAbstractButton, QtWidgets.QComboBox,
                                   QtWidgets.QLineEdit, QtWidgets.QAbstractSpinBox))
            and widget is not self.btn_stop]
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
        if not getattr(self, "_host_closing", False):
            self._search_timer.start(0)

    def _finish_close(self):
        if self._closing and not self.has_active_work():
            self._close_timer.start(0)

    def resizeEvent(self, ev):
        """窗口变化 → 补建卡片填满视口、重算流式高度。"""
        super().resizeEvent(ev)
        try:
            self._fill_viewport()
        except Exception:
            pass

    def closeEvent(self, ev):
        self._closing = self._host_closing = True
        self._search_timer.stop()
        self.stop()
        if self.has_active_work():
            self._close_timer.start(100)
            ev.ignore()
            return
        self._close_timer.stop()
        self.release_owned_session()
        super().closeEvent(ev)


# ======================================================================
# 自检 & 主入口
# ======================================================================
def selftest(verbose=True):
    """无头自检：建面板 → 全量建卡 → 校验数量/布局/筛选。

    返回：
        0 通过，非 0 失败（可直接当进程退出码）
    """
    import task_runner as TR

    app = QtWidgets.QApplication.instance() or QtWidgets.QApplication(sys.argv)
    if _THEME is not None:
        try:
            _THEME.apply(app)
        except Exception:
            pass

    t0 = time.time()
    panel = TaskConsolePanel(bot_getter=lambda: None)
    panel.resize(1440, 900)
    panel.show()
    app.processEvents()
    t_build = time.time() - t0

    want = len(TR.build_tasks())
    got_tasks = len(panel._tasks)
    t1 = time.time()
    n_cards = panel.ensure_all_cards()
    t_cards = time.time() - t1
    app.processEvents()

    # 布局换行验证：卡片不应全在同一行
    ys = set()
    for k, card in panel._cards.items():
        g = card.geometry()
        ys.add(g.y())
    rows = len(ys)

    # 分类列表
    cats = []
    for i in range(panel.cb_category.count()):
        cats.append(panel.cb_category.itemText(i))

    # 筛选验证：切到某个分类，卡片数应等于该分类任务数
    ok_filter = True
    filter_msg = ""
    if panel.cb_category.count() > 1:
        panel.cb_category.setCurrentIndex(1)
        app.processEvents()
        n1 = panel.ensure_all_cards()
        want1 = panel._category_counts.get(panel.cb_category.currentData(), -1)
        ok_filter = (n1 == want1)
        filter_msg = "分类「%s」筛选：卡片 %d / 应为 %d" % (
            panel.cb_category.currentData(), n1, want1)
        panel.cb_category.setCurrentIndex(0)
        app.processEvents()
        panel.ensure_all_cards()

    # 搜索验证（搜索框有 220ms 防抖，自检里直接调 refresh_cards 绕过等待）
    panel.ed_search.setText("签到")
    panel.refresh_cards()
    app.processEvents()
    n_search = panel.ensure_all_cards()
    panel.ed_search.setText("")
    panel.refresh_cards()
    # ★ 关键：防抖定时器还挂着会在后面某个 processEvents() 里突然
    #   refresh_cards()，把卡片整个重建一遍（参数编辑区也就跟着没了）。
    try:
        panel._search_timer.stop()
    except Exception:
        pass
    app.processEvents()
    panel.ensure_all_cards()

    # 未登录点运行：不该崩
    ok_nologin = True
    try:
        panel.run_keys([list(panel._tasks)[0]])
    except Exception as e:
        ok_nologin = False
        filter_msg += " 未登录运行异常：%s" % e

    # ================================================================
    # 内联参数编辑区（C 批次）
    # ================================================================
    # ★ 自检会真改 task_params.json 来验证「改完即时落盘」，
    #   所以先整文件备份，最后无论如何都还原 —— 自检不许动用户的存盘。
    import shutil
    try:
        import task_config as _TC0
        _bak = _TC0.PARAMS_FILE + ".selftest.bak"
        _have_bak = os.path.exists(_TC0.PARAMS_FILE)
        if _have_bak:
            shutil.copyfile(_TC0.PARAMS_FILE, _bak)
        _preset_bak = (shutil.copyfile(PRESET_FILE, PRESET_FILE + ".selftest.bak")
                       if os.path.exists(PRESET_FILE) else None)
    except Exception:
        _bak, _have_bak, _preset_bak = None, False, None

    cfg_keys = [k for k in panel._tasks if _has_param_panel(k)]
    nocfg_keys = [k for k in panel._tasks if not _has_param_panel(k)]
    n_editors = 0
    type_cov = {}
    ok_params = True
    param_msg = []
    t2 = time.time()
    for key in cfg_keys:
        card = panel._cards.get(key)
        if card is None:
            card = panel._make_card(panel._tasks[key])
        if card is None:
            ok_params = False
            param_msg.append("建卡片失败：%s" % key)
            continue
        card.set_params_expanded(True)
        ed = card._editor
        if ed is None:
            ok_params = False
            param_msg.append("编辑区没建出来：%s" % key)
            continue
        n_editors += 1
        for t, n in ed.type_stats().items():
            type_cov[t] = type_cov.get(t, 0) + n
        got = len(ed.values())
        want_n = len(_spec_params(key))
        if got != want_n:
            ok_params = False
            param_msg.append("%s 参数项 %d != %d" % (key, got, want_n))
    t_editors = time.time() - t2
    app.processEvents()

    # ① 无配置的 16 个任务：按钮必须是禁用的「无可配参数」
    bad_nocfg = []
    for key in nocfg_keys:
        card = panel._cards.get(key)
        if card is None:
            continue
        if card.btn_params.isEnabled() or card.btn_params.text() != "无可配参数":
            bad_nocfg.append(key)
    if bad_nocfg:
        ok_params = False
        param_msg.append("无配置任务按钮未禁用：%s" % bad_nocfg[:5])

    # ② 改一个 int / bool → 立刻存盘 + 卡片有「已改」标记
    ok_save = True
    probe_key = next((k for k in cfg_keys
                      for s in _spec_params(k)
                      if str(s.get("type")) == "int"), None)
    probe_name = ""
    if probe_key:
        for s in _spec_params(probe_key):
            if str(s.get("type")) == "int":
                probe_name = s.get("name")
                break
    if probe_key and probe_name:
        import json as _json
        import task_config as TC
        before_file = None
        try:
            before_file = _json.load(open(TC.PARAMS_FILE, encoding="utf-8"))
        except Exception:
            before_file = {}
        card = panel._cards.get(probe_key)
        if not card.is_params_expanded():
            card.set_params_expanded(True)
        ed = card._editor
        if ed is None:
            ok_save = False
            param_msg.append("%s 改值探测：编辑器没建出来" % probe_key)
            w = None
        else:
            w = ed.widget_of(probe_name)
        if w is None:
            ok_save = False
            param_msg.append("%s.%s 拿不到控件" % (probe_key, probe_name))
        else:
            old_val = w.value()
            new_val = old_val + 1 if old_val < w.maximum() else old_val - 1
            w.setValue(new_val)
            app.processEvents()
            try:
                after_file = _json.load(open(TC.PARAMS_FILE, encoding="utf-8"))
            except Exception:
                after_file = {}
            saved_val = (after_file.get(probe_key) or {}).get(probe_name)
            if saved_val != new_val:
                ok_save = False
                param_msg.append("改 %s.%s 没落盘（文件里是 %r）"
                                 % (probe_key, probe_name, saved_val))
            if "已改" not in card.lb_sum.text() and card.modified_names():
                ok_save = False
                param_msg.append("%s 卡片没显示「已改」" % probe_key)
            # 恢复默认 → 文件里回到默认值
            card.reset_params()
            app.processEvents()
            try:
                reset_file = _json.load(open(TC.PARAMS_FILE, encoding="utf-8"))
            except Exception:
                reset_file = {}
            dft = {s.get("name"): s.get("default")
                   for s in _spec_params(probe_key)}
            if (reset_file.get(probe_key) or {}).get(probe_name) != dft.get(
                    probe_name):
                ok_save = False
                param_msg.append("恢复默认没写回（文件里是 %r）"
                                 % (reset_file.get(probe_key)
                                    or {}).get(probe_name))
            # 改回原值，别把用户存盘弄脏
            w = card._editor.widget_of(probe_name)
            if w is not None:
                w.setValue(old_val)
                app.processEvents()

    # ③ 预设：存 → 读 → 套用（文件级，真读写 task_param_presets.json）
    ok_preset = True
    preset_name = "__selftest__"
    try:
        preset_save(preset_name, {probe_key: {probe_name: 7}}, merge=False)
        got = (load_presets().get(preset_name) or {}).get(probe_key) or {}
        if got.get(probe_name) != 7:
            ok_preset = False
            param_msg.append("预设存入读回不一致：%r" % got)
        n_applied = panel.apply_preset(preset_name)
        if n_applied < 1:
            ok_preset = False
            param_msg.append("预设套用没命中任何任务")
    except Exception as e:
        ok_preset = False
        param_msg.append("预设流程异常：%s: %s" % (type(e).__name__, e))
    finally:
        preset_delete(preset_name)
        try:
            panel._cards[probe_key].reset_params()
        except Exception:
            pass

    headless_note = "（无头）" if _headless() else ""
    n_types_total = sum(type_cov.values())
    covered = {t: n for t, n in type_cov.items()}
    ok_params = (ok_params and ok_save and ok_preset and n_editors == len(cfg_keys))

    # 还原自检期间动过的存盘文件
    try:
        import task_config as _TC1
        if _have_bak and _bak:
            shutil.copyfile(_bak, _TC1.PARAMS_FILE)
        if _preset_bak:
            shutil.copyfile(PRESET_FILE + ".selftest.bak", PRESET_FILE)
        elif os.path.exists(PRESET_FILE):
            os.remove(PRESET_FILE)
        for p in (_bak, PRESET_FILE + ".selftest.bak"):
            if p and os.path.exists(p):
                os.remove(p)
    except Exception as e:
        print("⚠ 自检还原存盘失败：%s: %s" % (type(e).__name__, e))

    ok = (got_tasks == want and n_cards == want and rows > 1 and ok_filter
          and ok_nologin and ok_params)

    if verbose:
        print("=" * 62)
        print("任务操作台 —— 无头自检")
        print("=" * 62)
        print("平台            : %s" % os.environ.get("QT_QPA_PLATFORM", "(默认)"))
        print("任务总数        : %d（build_tasks 报 %d）" % (got_tasks, want))
        print("建出卡片        : %d 张" % n_cards)
        print("面板构建耗时    : %.2fs；全量建卡耗时 %.2fs" % (t_build, t_cards))
        print("流式布局        : %d 行（>1 说明确实换行了）" % rows)
        print("宿主控件高度    : %d px" % panel.flow_host.height())
        print("分类数          : %d（含「全部分类」）" % len(cats))
        for c in cats:
            print("   · %s" % c)
        print(filter_msg)
        print("搜索「签到」     : %d 张卡片" % n_search)
        print("未登录点运行    : %s" % ("不崩 ✅" if ok_nologin else "崩了 ❌"))
        print("-" * 62)
        print("参数编辑区建出 %d 个 %s" % (n_editors, headless_note))
        print("可配参数任务    : %d / %d（无配置 %d 个 ⇒ 按钮禁用）"
              % (len(cfg_keys), got_tasks, len(nocfg_keys)))
        print("参数控件总数    : %d 个，类型覆盖：%s"
              % (n_types_total, "  ".join(
                  "%s=%d" % (k, covered[k]) for k in sorted(covered))))
        print("改值即时存盘    : %s" % ("✅ 已落盘" if ok_save else "❌ 失败"))
        print("预设 存/读/套用 : %s" % ("✅" if ok_preset else "❌ 失败"))
        for m in param_msg[:8]:
            print("   ⚠ %s" % m)
        print("结果            : %s" % ("PASS ✅" if ok else "FAIL ❌"))
        print("=" * 62)

    try:
        panel.close()
    except Exception:
        pass
    app.processEvents()
    return 0 if ok else 1


def main(argv=None):
    """命令行入口：默认开窗口，带 --selftest 则跑无头自检。"""
    argv = list(sys.argv if argv is None else argv)
    app = QtWidgets.QApplication.instance() or QtWidgets.QApplication(argv)
    if _THEME is not None:
        try:
            _THEME.apply(app)
        except Exception:
            pass
    if "--selftest" in argv:
        return selftest(True)
    panel = TaskConsolePanel(bot_getter=lambda: None)
    panel.setWindowTitle("任务操作台 —— %d 个任务"
                         % len(panel._tasks))
    panel.resize(1460, 940)
    panel.show()
    return app.exec_()


if __name__ == "__main__":
    sys.exit(main())
