#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★ ClickGUI 风格主题 —— 深色现代 UI（含 OpenZen 风格）。

## 为什么

用户原话：
> 「UI 走 clickgui 吧？或者整个好看点的 UI，**这个太素了**，
>   你可以深度抄袭雷小伊，我见他那个挺完善了，**二级界面之类的**」

原来的界面是 **Qt 默认样式**（灰白、直角、无层次）—— 确实很素。
这里做成 **ClickGUI 风格**：深色底 + 霓虹强调色 + 圆角 + 悬停/按下反馈。

## ★★ 第二版：抄袭 OpenZen（用户点名）

用户原话：
> 「https://github.com/Margele/OpenZen 你可以抄袭一下这个仓库的 UI，
>   我见这个 UI 还行」

从 OpenZen 源码（`src/main/java/shit/zen/gui/panel/`）提取的真实规格：

| 元素 | OpenZen 取值 | 出处 |
|---|---|---|
| 面板宽 | `160 * scale` | ModuleListPanel L110 |
| 圆角 | `4 * scale` | L115 |
| 标题栏高 | `30 * scale` | L169 |
| 行高 | `18 * scale` | L233 |
| 面板底 | `rgba(255,255,255,20)` 半透明玻璃 | `HOVER_BG_COLOR` L29 |
| 悬停底 | `rgba(255,255,255,20)` | L29 |
| **启用项** | **纯白 `#FFFFFF` + 粗体 + 发光** | L249-250 |
| **未启用项** | **`#AAAAAA`** | L266-268 |
| 未启用·悬停 | **`#CCCCCC`** | L269-271 |
| 副标题 | `#AAAAAA` 12px | L224 |
| 标题 | 20px 粗体 | L219 |
| 项名字号 | 16px（启用粗体/未启用常规）| L241 |

★ 关键设计思想（我要抄的）：
  ① **启用态不加背景色**，只改**字重 + 颜色 + 发光**
  ② **多列并排**，每类一列独立面板
  ③ 每列顶部有**标题（左）+ 副标题（右）**
  ④ **半透明玻璃底**（我们窗口不透明，用深色近似）
  ⑤ 行高紧凑（18px），信息密度高

## 设计语言

| 元素 | 取值 |
|---|---|
| 主背景 | `#0d1117`（近黑，偏蓝） |
| 面板/卡片 | `#161b22` → `#1c2333` 渐变 |
| 边框 | `#30363d`（常态）/ `#58a6ff`（聚焦） |
| **主强调色** | `#58a6ff`（蓝） |
| 成功 | `#3fb950`（绿） |
| 警告 | `#d29922`（黄） |
| 危险 | `#f85149`（红） |
| 双周/特殊 | `#a371f7`（紫） |
| 文字 | `#e6edf3`（主）/ `#8b949e`（次） |
| 圆角 | 6px（控件）/ 10px（卡片） |

**参考**：GitHub Dark + ClickGUI + **OpenZen**（见 `OPENZEN_UI_SPEC.md`）。

## 用法

```python
import theme
app = QtWidgets.QApplication([])
theme.apply(app)            # 全局样式
theme.card(widget)          # 给一个 widget 加卡片样式
theme.accent_button(btn)    # 强调按钮
```

## ★ 素材

如果 `ui_assets/` 里有游戏素材（agent 在抓），
`load_asset(name)` 会优先用它；没有就用纯样式表画。
⇒ **两条路都走得通**，不依赖素材。
"""
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)

from PyQt5 import QtCore, QtGui, QtWidgets  # noqa: E402

# ======================================================================
# 调色板
# ======================================================================
C = {
    "bg":        "#0d1117",     # 主背景
    "bg2":       "#11161d",     # 次级背景
    "panel":     "#161b22",     # 面板
    "panel2":    "#1c2333",     # 面板（亮）
    "card":      "#1a2029",     # 卡片
    "border":    "#30363d",     # 边框
    "border_hi": "#58a6ff",     # 聚焦边框
    "text":      "#e6edf3",     # 主文字
    "text_dim":  "#8b949e",     # 次文字
    "text_mute": "#6e7681",     # 更弱
    "accent":    "#58a6ff",     # 主强调（蓝）
    "accent_dk": "#1f6feb",     # 强调（按下）
    "selection_bg": "#1f6feb",
    "selection_fg": "#ffffff",
    "ok":        "#3fb950",     # 成功
    "warn":      "#d29922",     # 警告
    "err":       "#f85149",     # 危险
    "purple":    "#a371f7",     # 特殊（双周等）
    "gold":      "#e3b341",     # 金
}

# ★★ OpenZen 风格调色板（用户点名要抄的）
#
# 来源：`src/main/java/shit/zen/gui/panel/ModuleListPanel.java`
#   · 面板底  rgba(255,255,255,20) —— 半透明玻璃（叠在游戏画面上）
#   · 启用项  纯白 #FFFFFF + 粗体 + 发光
#   · 未启用  #AAAAAA（170,170,170）
#   · 悬停    #CCCCCC（204,204,204）
#
# ★ 我们窗口是不透明的，所以把「半透明白叠游戏」换算成
#   深色底上的等效灰：`rgba(255,255,255,20)` 叠在 #1a1a1a 上 ≈ #2e2e2e
CZ = {
    "bg":        "#141414",     # 近黑（OpenZen 面板之外的地方）
    "bg2":       "#1a1a1a",     # 次级底
    "panel":     "#2e2e2e",     # ★ 等效玻璃底（白 8% 叠深灰）
    "panel2":    "#383838",     # 面板（亮/悬停）
    "card":      "#2e2e2e",     # 卡片
    "border":    "#3d3d3d",     # 边框（OpenZen 几乎不描边）
    "border_hi": "#cccccc",     # 聚焦边框（OpenZen 的悬停色）
    "text":      "#ffffff",     # ★ 启用项 = 纯白
    "text_dim":  "#aaaaaa",     # ★ 未启用项 = #AAAAAA
    "text_mute": "#888888",     # 分类图标常态（-7829368）
    "accent":    "#cccccc",     # ★ OpenZen 的悬停色
    "accent_dk": "#aaaaaa",
    "selection_bg": "#555555",
    "selection_fg": "#ffffff",
    "ok":        "#3fb950",
    "warn":      "#d29922",
    "err":       "#f85149",
    "purple":    "#a371f7",
    "gold":      "#e3b341",
}

# 当前生效的调色板名（"github" = 默认 / "openzen"）
THEME_NAME = "github"


def palette():
    """返回当前调色板。"""
    return CZ if THEME_NAME == "openzen" else C


def set_theme(name):
    """★ 切换主题（"github" / "openzen"）。"""
    global THEME_NAME
    THEME_NAME = "openzen" if str(name).lower() == "openzen" else "github"
    return THEME_NAME

# 素材目录（agent 抓的游戏 UI 素材）
ASSET_DIR = os.path.join(HERE, "ui_assets")
_asset_cache = {}


def load_asset(rel, size=None):
    """按相对路径取游戏素材（`ui_assets/` 下）。

    返回 `QPixmap` 或 `None`（没素材时调用方走纯样式表）。
    """
    key = (rel, size)
    if key in _asset_cache:
        return _asset_cache[key]
    p = os.path.join(ASSET_DIR, rel.replace("/", os.sep))
    if not os.path.exists(p):
        _asset_cache[key] = None
        return None
    pm = QtGui.QPixmap(p)
    if pm.isNull():
        _asset_cache[key] = None
        return None
    if size:
        pm = pm.scaled(size[0], size[1], QtCore.Qt.KeepAspectRatio,
                       QtCore.Qt.SmoothTransformation)
    _asset_cache[key] = pm
    return pm


def has_assets():
    """有没有抓到游戏素材。"""
    return os.path.isdir(ASSET_DIR) and bool(os.listdir(ASSET_DIR))


# ======================================================================
# ★★ 游戏素材（由 `ui_fetch` agent 从游戏图集切出）
#
# `ui_assets/_sliced/<图集名>/<图集名>_<原帧名>.png`
#   例：`_sliced/common/common_common_1027.png`
#
# 精选（`ui_assets_manifest.json` 的 `curated`，57 个带用途说明）：
#   panel  深色切角面板 1027 / 白色圆角面板 1049 / 青色发光框 1071（选中态）
#   button 蓝色 ＋ 1015 / 深色 ＋ 1098 / 黄色播放 1100
#   icon   放大镜 1095 / 白色 X 1093 / 绿色对勾 1043 / 问号 1082
#   label  「領取」/「售罄」/「SKIP」/「返回」等美术字
#
# ★ 设计：**只把素材用在「点睛」处**（图标 + 选中态高亮），
#   底/边框仍用样式表 —— 这样既统一又不会因九宫格拉伸变形。
# ======================================================================
ASSETS = {
    "overview": "_sliced/common/common_common_90074.png",
    "event": "_sliced/mainui/mainui_mainui_1009.png",
    "ship": "_sliced/common/common_common_90020.png",
    "report": "_sliced/mainui/mainui_mainui_1002.png",
    # 图标
    "search":    "_sliced/common/common_common_1093.png",   # 放大镜
    "close":     "_sliced/common/common_common_1112.png",   # 白色 X
    "check":     "_sliced/common/common_common_1043.png",   # 绿色对勾
    "help":      "_sliced/common/common_common_1061.png",   # 问号
    "play":      "_sliced/common/common_common_90020.png",  # 黄色播放三角
    "plus":      "_sliced/common/common_common_1015.png",   # 蓝色 ＋
    "minus":     "_sliced/common/common_common_1015_1.png",  # 蓝色 －
    "arrow_l":   "_sliced/common/common_common_1041.png",   # 绿色左箭头
    # 面板/边框（备用：需要时给 widget 贴图）
    "panel_dark": "_sliced/common/common_common_1027.png",  # 深色切角面板
    "panel_white": "_sliced/common/common_common_1049.png",  # 白色圆角面板
    "frame_glow": "_sliced/common/common_common_1071.png",  # 青色发光框
    "frame_gold": "_sliced/common/common_common_90019.png",  # 金色边框
    # ★★ 品质珠（英雄卡品质底，6 档：灰→绿→蓝→紫→金→红）

    "q0": "_sliced/common/common_common_1005.png",
    "q1": "_sliced/common/common_common_1006.png",
    "q2": "_sliced/common/common_common_1007.png",
    "q3": "_sliced/common/common_common_1008.png",
    "q4": "_sliced/common/common_common_1009.png",
    "q5": "_sliced/common/common_common_1010.png",
}

# ★ 品质珠的「有游戏味」配色（agent 从素材实测提取）
GAME_COLORS = {
    "bg":       "#202040",
    "bg2":      "#101040",
    "panel":    "#203040",
    "gold":     "#F0E090",
    "btn":      "#E09040",
    "btn2":     "#E0B050",
}


def icon(name, size=(16, 16)):
    """★ 取一个游戏图标（`ASSETS` 里的名字）。

    返回 `QIcon`（没有素材时返回空 `QIcon`，调用方退化到文字）。
    """
    rel = ASSETS.get(name)
    if not rel:
        return QtGui.QIcon()
    pm = load_asset(rel, size)
    return QtGui.QIcon(pm) if pm and not pm.isNull() else QtGui.QIcon()


def icon_pixmap(name, size=(16, 16)):
    rel = ASSETS.get(name)
    if not rel:
        return None
    return load_asset(rel, size)


def styled_button(text, icon_name=None, slot=None, kind="accent"):
    """★ 带游戏图标的按钮。"""
    b = QtWidgets.QPushButton(text)
    if kind:
        b.setProperty(kind, True)
    ic = icon(icon_name, (15, 15)) if icon_name else None
    if ic and not ic.isNull():
        b.setIcon(ic)
        b.setIconSize(QtCore.QSize(15, 15))
    if slot:
        b.clicked.connect(slot)
    return b


def paint_panel(widget, asset="panel_dark", margin=12):
    """给一个 widget 画游戏面板底（九宫格贴图）。

    ★ 只在素材存在时贴；否则保持样式表的圆角背景。
    """
    pm = load_asset(asset)
    if not pm or pm.isNull():
        return False
    widget.setStyleSheet(
        f"background:transparent;border-image:url({pm.cacheKey()});")
    return True


# ======================================================================
# 全局样式表
# ======================================================================
def build_qss(pal=None):
    """★ 按调色板生成样式表（支持主题切换）。

    ★ 为什么改成函数（用户要求抄 OpenZen UI）：
        原来 QSS 是模块级 f-string，用 C[...] 展开
        ⇒ 切主题时样式表不会变。
        改成函数：每次传入调色板，重建样式表。
    """
    pal = pal or palette()
    return f"""
/* ===== 全局 ===== */
QWidget {{
    background: {pal['bg']};
    color: {pal['text']};
    font-family: "Microsoft YaHei UI", "Microsoft YaHei", "Segoe UI", sans-serif;
    font-size: 12px;
}}
QMainWindow, QDialog {{ background: {pal['bg']}; }}

/* ===== 菜单栏 ===== */
QMenuBar {{
    background: {pal['panel']};
    border-bottom: 1px solid {pal['border']};
    padding: 2px 4px;
}}
QMenuBar::item {{
    padding: 5px 11px; background: transparent; border-radius: 5px;
}}
QMenuBar::item:selected {{ background: {pal['panel2']}; color: {pal['accent']}; }}
QMenu {{
    background: {pal['panel2']}; border: 1px solid {pal['border']};
    border-radius: 8px; padding: 5px;
}}
QMenu::item {{ padding: 6px 26px 6px 14px; border-radius: 5px; }}
QMenu::item:selected {{
    background: {pal['selection_bg']}; color: {pal['selection_fg']};
}}
QMenu::separator {{ height: 1px; background: {pal['border']}; margin: 5px 8px; }}

/* ===== 标签页（ClickGUI 风格：顶部胶囊）===== */
QTabWidget::pane {{
    border: 1px solid {pal['border']};
    border-radius: 8px;
    background: {pal['panel']};
    top: -1px;
}}
QTabBar {{ background: transparent; }}
QTabBar::tab {{
    background: {pal['bg2']};
    color: {pal['text_dim']};
    padding: 7px 15px;
    margin-right: 3px;
    border: 1px solid {pal['border']};
    border-bottom: none;
    border-top-left-radius: 7px;
    border-top-right-radius: 7px;
    min-width: 52px;
}}
QTabBar::tab:hover {{
    background: {pal['panel2']}; color: {pal['text']};
    border-color: {pal['border_hi']};
}}
QTabBar::tab:selected {{
    background: {pal['panel']};
    color: {pal['accent']};
    border-color: {pal['border_hi']};
    border-bottom: 2px solid {pal['accent']};
    font-weight: bold;
}}

/* ===== 按钮 ===== */
QPushButton {{
    background: {pal['panel2']};
    color: {pal['text']};
    border: 1px solid {pal['border']};
    border-radius: 6px;
    padding: 6px 14px;
    min-height: 16px;
}}
QPushButton:hover {{
    background: #232c3d;
    border-color: {pal['border_hi']};
    color: {pal['accent']};
}}
QPushButton:pressed {{ background: {pal['accent_dk']}; color: #fff; }}
QPushButton:disabled {{
    background: {pal['bg2']}; color: {pal['text_mute']};
    border-color: #21262d;
}}
QPushButton:checked {{
    background: {pal['accent_dk']}; color: #fff; border-color: {pal['accent']};
}}
/* 强调按钮 */
QPushButton[accent="true"] {{
    background: {pal['accent_dk']}; color: #fff;
    border: 1px solid {pal['accent']}; font-weight: bold;
}}
QPushButton[accent="true"]:hover {{ background: {pal['accent']}; }}
/* 成功按钮 */
QPushButton[ok="true"] {{
    background: #1a7f37; color: #fff; border-color: {pal['ok']};
    font-weight: bold;
}}
QPushButton[ok="true"]:hover {{ background: {pal['ok']}; }}
/* 危险按钮 */
QPushButton[danger="true"] {{
    background: #8b2c27; color: #fff; border-color: {pal['err']};
}}
QPushButton[danger="true"]:hover {{ background: {pal['err']}; }}
QPushButton[accent="true"]:disabled,
QPushButton[ok="true"]:disabled,
QPushButton[danger="true"]:disabled {{
    background: {pal['bg2']}; color: {pal['text_mute']};
    border-color: {pal['border']};
}}

/* ===== 输入 ===== */
QLineEdit, QPlainTextEdit, QTextEdit, QSpinBox, QDoubleSpinBox {{
    background: {pal['bg2']};
    color: {pal['text']};
    border: 1px solid {pal['border']};
    border-radius: 6px;
    padding: 5px 8px;
    selection-background-color: {pal['selection_bg']};
}}
QLineEdit:focus, QPlainTextEdit:focus, QTextEdit:focus,
QSpinBox:focus, QDoubleSpinBox:focus {{
    border-color: {pal['border_hi']};
    background: #0b0f14;
}}
QLineEdit:disabled, QPlainTextEdit:disabled {{ color: {pal['text_mute']}; }}

/* ===== 下拉 ===== */
QComboBox {{
    background: {pal['panel2']};
    color: {pal['text']};
    border: 1px solid {pal['border']};
    border-radius: 6px;
    padding: 5px 10px;
    min-height: 16px;
}}
QComboBox:hover {{ border-color: {pal['border_hi']}; }}
QComboBox::drop-down {{
    border: none; width: 22px;
    border-top-right-radius: 6px; border-bottom-right-radius: 6px;
}}
QComboBox::down-arrow {{
    image: none;
    border-left: 4px solid transparent;
    border-right: 4px solid transparent;
    border-top: 5px solid {pal['text_dim']};
    margin-right: 7px;
}}
QComboBox QAbstractItemView {{
    background: {pal['panel2']};
    color: {pal['text']};
    border: 1px solid {pal['border_hi']};
    border-radius: 6px;
    selection-background-color: {pal['selection_bg']};
    selection-color: {pal['selection_fg']};
    outline: none;
    padding: 3px;
}}

/* ===== 表格 ===== */
QTableWidget, QTableView {{
    background: {pal['panel']};
    alternate-background-color: {pal['bg2']};
    gridline-color: #21262d;
    border: 1px solid {pal['border']};
    border-radius: 8px;
    selection-background-color: {pal['selection_bg']};
    selection-color: {pal['selection_fg']};
    outline: none;
}}
QTableWidget::item, QTableView::item {{ padding: 4px 6px; border: none; }}
QTableWidget::item:selected {{
    background: {pal['selection_bg']}; color: {pal['selection_fg']};
}}
QHeaderView {{ background: transparent; }}
QHeaderView::section {{
    background: {pal['panel2']};
    color: {pal['text_dim']};
    padding: 6px 8px;
    border: none;
    border-right: 1px solid {pal['border']};
    border-bottom: 1px solid {pal['border']};
    font-weight: bold;
}}
QHeaderView::section:first {{ border-top-left-radius: 8px; }}
QHeaderView::section:last {{ border-top-right-radius: 8px; }}
QTableCornerButton::section {{ background: {pal['panel2']}; border: none; }}

/* ===== 列表 ===== */
QListWidget, QListView {{
    background: {pal['panel']};
    border: 1px solid {pal['border']};
    border-radius: 8px;
    outline: none;
    padding: 3px;
}}
QListWidget::item {{ padding: 5px 8px; border-radius: 5px; }}
QListWidget::item:hover {{ background: {pal['panel2']}; }}
QListWidget::item:selected {{
    background: {pal['selection_bg']}; color: {pal['selection_fg']};
}}

/* ===== 树 ===== */
QTreeWidget, QTreeView {{
    background: {pal['panel']};
    border: 1px solid {pal['border']};
    border-radius: 8px;
    outline: none;
}}
QTreeWidget::item {{ padding: 4px; }}
QTreeWidget::item:selected {{
    background: {pal['selection_bg']}; color: {pal['selection_fg']};
}}

/* ===== 滚动条（细、圆）===== */
QScrollBar:vertical {{
    background: transparent; width: 10px; margin: 2px;
}}
QScrollBar::handle:vertical {{
    background: #30363d; border-radius: 5px; min-height: 28px;
}}
QScrollBar::handle:vertical:hover {{ background: {pal['accent_dk']}; }}
QScrollBar:horizontal {{
    background: transparent; height: 10px; margin: 2px;
}}
QScrollBar::handle:horizontal {{
    background: #30363d; border-radius: 5px; min-width: 28px;
}}
QScrollBar::handle:horizontal:hover {{ background: {pal['accent_dk']}; }}
QScrollBar::add-line, QScrollBar::sub-line {{ height: 0; width: 0; }}
QScrollBar::add-page, QScrollBar::sub-page {{ background: transparent; }}

/* ===== 复选框 / 单选 ===== */
QCheckBox, QRadioButton {{ spacing: 7px; padding: 2px; }}
QCheckBox::indicator, QRadioButton::indicator {{
    width: 15px; height: 15px;
    border: 1px solid {pal['border']};
    background: {pal['bg2']};
}}
QCheckBox::indicator {{ border-radius: 4px; }}
QRadioButton::indicator {{ border-radius: 8px; }}
QCheckBox::indicator:hover, QRadioButton::indicator:hover {{
    border-color: {pal['border_hi']};
}}
QCheckBox::indicator:checked {{
    background: {pal['accent']};
    border-color: {pal['accent']};
    image: none;
}}
QRadioButton::indicator:checked {{
    background: {pal['accent']};
    border: 4px solid {pal['panel']};
}}

/* ===== 进度条 ===== */
QProgressBar {{
    background: {pal['bg2']};
    border: 1px solid {pal['border']};
    border-radius: 6px;
    text-align: center;
    color: {pal['text']};
    height: 16px;
}}
QProgressBar::chunk {{
    background: qlineargradient(x1:0,y1:0,x2:1,y2:0,
                stop:0 {pal['accent_dk']}, stop:1 {pal['accent']});
    border-radius: 5px;
}}
QProgressBar#dailyProgress[outcome="pending"]::chunk {{ background: #5d4608; }}
QProgressBar#dailyProgress[outcome="error"]::chunk {{ background: #6b2727; }}
QProgressBar#dailyProgress[outcome="stopped"]::chunk {{ background: {pal['panel2']}; }}
QProgressBar#dailyProgress[outcome="complete"]::chunk {{ background: #205b32; }}

/* ===== 分组框 ===== */
QGroupBox {{
    border: 1px solid {pal['border']};
    border-radius: 8px;
    margin-top: 11px;
    padding-top: 9px;
    font-weight: bold;
}}
QGroupBox::title {{
    subcontrol-origin: margin;
    left: 11px; padding: 0 5px;
    color: {pal['accent']};
}}

/* ===== 分割线 / 状态栏 ===== */
QSplitter::handle {{ background: {pal['border']}; }}
QSplitter::handle:horizontal {{ width: 2px; }}
QSplitter::handle:vertical {{ height: 2px; }}
QStatusBar {{
    background: {pal['panel']};
    border-top: 1px solid {pal['border']};
    color: {pal['text_dim']};
}}
QToolTip {{
    background: {pal['panel2']};
    color: {pal['text']};
    border: 1px solid {pal['accent']};
    border-radius: 6px;
    padding: 5px 8px;
}}

/* ===== 滑块 ===== */
QSlider::groove:horizontal {{
    height: 5px; background: {pal['bg2']};
    border: 1px solid {pal['border']}; border-radius: 3px;
}}
QSlider::handle:horizontal {{
    background: {pal['accent']}; width: 13px; margin: -5px 0;
    border-radius: 7px;
}}
QSlider::handle:horizontal:hover {{ background: #79b8ff; }}

/* ===== ★★ OpenZen 风格专属（用户点名抄的）===== */
/* 出处：ModuleListPanel.java L241-282
   核心思想：**启用态不加背景色，只改字重+颜色+发光** */
QListWidget::item:selected, QTreeWidget::item:selected {{
    background: {pal['selection_bg']};
    color: {pal['selection_fg']};
}}
/* ★ 列表行紧凑（OpenZen 行高 18px） */
QListWidget::item, QTreeWidget::item {{
    height: 20px;
    padding-left: 2px;
}}
/* ★ 表格行紧凑 + 选中用半透明白（不是蓝色块） */
QTableWidget::item:selected, QTableView::item:selected {{
    background: {pal['selection_bg']};
    color: {pal['selection_fg']};
}}
QTableWidget::item:hover, QTableView::item:hover {{
    background: rgba(255, 255, 255, 14);
}}
/* ★ 副标题（OpenZen 的 "Sorting: A-Z"）*/
QLabel[role="subtitle"] {{
    color: {pal['text_dim']};
    font-size: 11px;
}}
/* ★ 启用态文字（OpenZen：纯白 + 粗体）*/
QLabel[role="enabled"] {{
    color: #ffffff;
    font-weight: bold;
}}
/* ★ 未启用态文字（OpenZen：#AAAAAA + 常规）*/
QLabel[role="disabled"] {{
    color: {pal['text_dim']};
    font-weight: normal;
}}
""" + workspace_qss(pal)


def workspace_qss(pal):
    return f"""
QGroupBox {{
    border: none; border-radius: 0; background: transparent;
    margin-top: 18px; padding-top: 6px;
}}
QGroupBox::title {{ color: {pal['text_dim']}; padding: 0 3px; }}
QTabWidget::pane {{ border: none; background: transparent; }}
QTabBar::tab {{
    border: 1px solid transparent; border-radius: 4px;
    margin: 2px; padding: 7px 12px; color: {pal['text_dim']};
    background: {pal['bg2']};
}}
QTabBar::tab:hover {{
    background: {pal['panel2']}; color: {pal['text']};
    border-color: {pal['border']};
}}
QTabBar::tab:selected {{
    background: {pal['panel']}; color: {pal['text']};
    border-color: {pal['accent']}; font-weight: bold;
}}
QPushButton, QToolButton {{
    border-radius: 4px;
}}
QPushButton:hover, QToolButton:hover {{
    background: {pal['panel2']}; color: {pal['text']};
    border-color: {pal['accent']};
}}
QPushButton#workspaceNavigation {{
    background: {pal['panel']}; color: {pal['text_dim']};
    padding: 5px 16px; border: 1px solid transparent;
}}
QPushButton#workspaceNavigation:hover {{
    background: {pal['panel2']}; color: {pal['text']};
    border-color: {pal['border']};
}}
QPushButton#workspaceNavigation:checked {{
    background: {pal['panel2']}; color: {pal['text']};
    border-color: {pal['accent']}; font-weight: bold;
}}
QHeaderView::section {{
    background: {pal['panel2']}; color: {pal['text_dim']};
    border: none; padding: 7px 8px; font-weight: 600;
}}
QTableWidget, QTableView, QListWidget, QTreeWidget {{
    border: none; border-radius: 4px;
}}
QTableWidget::item:selected, QTableView::item:selected,
QListWidget::item:selected, QTreeWidget::item:selected {{
    background: {pal['selection_bg']}; color: {pal['selection_fg']};
}}
QMenuBar {{ border: none; }}
QFrame[workspaceSection="true"] {{
    background: transparent; border: none; border-radius: 0;
}}
"""


# ★★ OpenZen 风格辅助：给控件打「启用/未启用」标记
#
# 出处：OpenZen `ModuleListPanel.java:241`
#     FontRenderer moduleFont = module.isEnabled()
#          ? FontPresets.axiformaBold(16 * scale)
#          : FontPresets.axiformaRegular(16 * scale);
#     int textColor = this.applyAlpha(-1, alpha);        // 启用 = 纯白
#     int rFrom = 170; ...                               // 未启用 = #AAAAAA
def mark_state(w, enabled):
    """★ 按 OpenZen 风格标记控件的「启用/未启用」态。

    OpenZen 的做法：**不加背景色**，只改
      ① 字重（启用=粗体 / 未启用=常规）
      ② 颜色（启用=纯白 / 未启用=#AAAAAA）
      ③ 发光（启用项加 8px 白色发光）

    Qt 里用动态属性 + 样式表选择器实现（`QLabel[role="enabled"]`）。
    """
    try:
        w.setProperty("role", "enabled" if enabled else "disabled")
        w.style().unpolish(w)
        w.style().polish(w)
        # ★ 启用项加发光（对应 OpenZen 的 drawGlowText）
        if enabled and hasattr(QtWidgets, "QGraphicsDropShadowEffect"):
            eff = QtWidgets.QGraphicsDropShadowEffect(w)
            eff.setBlurRadius(8)
            eff.setColor(QtGui.QColor(255, 255, 255, 90))
            eff.setOffset(0, 0)
            w.setGraphicsEffect(eff)
        elif hasattr(w, "setGraphicsEffect"):
            w.setGraphicsEffect(None)
    except Exception:
        pass


# ★ 向后兼容：模块级 QSS 用默认调色板（老代码 theme.QSS 仍可用）
QSS = build_qss()


def apply(app=None):
    """把主题应用到 app（或当前 app）。"""
    if app is None:
        app = QtWidgets.QApplication.instance()
    if app is None:
        return
    app.setStyle("Fusion")
    # Fusion 调色板兜底（有些控件样式表管不到）
    colors = palette()
    p = QtGui.QPalette()
    p.setColor(QtGui.QPalette.Window, QtGui.QColor(colors["bg"]))
    p.setColor(QtGui.QPalette.WindowText, QtGui.QColor(colors["text"]))
    p.setColor(QtGui.QPalette.Base, QtGui.QColor(colors["bg2"]))
    p.setColor(QtGui.QPalette.AlternateBase, QtGui.QColor(colors["panel"]))
    p.setColor(QtGui.QPalette.Text, QtGui.QColor(colors["text"]))
    p.setColor(QtGui.QPalette.Button, QtGui.QColor(colors["panel2"]))
    p.setColor(QtGui.QPalette.ButtonText, QtGui.QColor(colors["text"]))
    p.setColor(QtGui.QPalette.Highlight, QtGui.QColor(colors["selection_bg"]))
    p.setColor(QtGui.QPalette.HighlightedText, QtGui.QColor(colors["selection_fg"]))
    p.setColor(QtGui.QPalette.ToolTipBase, QtGui.QColor(colors["panel2"]))
    p.setColor(QtGui.QPalette.ToolTipText, QtGui.QColor(colors["text"]))
    app.setPalette(p)
    app.setStyleSheet(build_qss(palette()))


# ======================================================================
# 小工具
# ======================================================================
def card(w, title=None, accent=None):
    """把一个 widget 变成「卡片」（圆角 + 边框 + 可选标题）。"""
    ac = accent or C["border"]
    w.setStyleSheet(
        f"background:{C['card']};border:1px solid {ac};"
        f"border-radius:10px;")


def title_label(text, size=13, color=None):
    lb = QtWidgets.QLabel(text)
    f = lb.font()
    f.setPointSize(size)
    f.setBold(True)
    lb.setFont(f)
    lb.setStyleSheet(f"color:{color or C['accent']};background:transparent;")
    return lb


def dim_label(text):
    lb = QtWidgets.QLabel(text)
    lb.setStyleSheet(f"color:{C['text_dim']};background:transparent;")
    return lb


def big_number(value, caption, color=None):
    """大数字 + 小标题（仪表盘用）。"""
    box = QtWidgets.QFrame()
    box.setStyleSheet(
        f"QFrame{{background:{C['card']};border:1px solid {C['border']};"
        f"border-radius:10px;}}")
    v = QtWidgets.QVBoxLayout(box)
    v.setContentsMargins(10, 8, 10, 8)
    v.setSpacing(1)
    lb_n = QtWidgets.QLabel(str(value))
    f = lb_n.font()
    f.setPointSize(19)
    f.setBold(True)
    lb_n.setFont(f)
    lb_n.setStyleSheet(
        f"color:{color or C['accent']};background:transparent;border:none;")
    lb_n.setAlignment(QtCore.Qt.AlignCenter)
    lb_c = QtWidgets.QLabel(caption)
    lb_c.setStyleSheet(
        f"color:{C['text_dim']};background:transparent;border:none;"
        f"font-size:11px;")
    lb_c.setAlignment(QtCore.Qt.AlignCenter)
    v.addWidget(lb_n)
    v.addWidget(lb_c)
    box.value_label = lb_n
    return box


def accent_button(text, slot=None, kind="accent"):
    """强调按钮（`kind` = accent / ok / danger / 空）。"""
    b = QtWidgets.QPushButton(text)
    if kind:
        b.setProperty(kind, True)
    if slot:
        b.clicked.connect(slot)
    return b


def hline():
    ln = QtWidgets.QFrame()
    ln.setFrameShape(QtWidgets.QFrame.HLine)
    ln.setStyleSheet(f"color:{C['border']};background:{C['border']};"
                     f"max-height:1px;")
    return ln


def apply_recursive(widget):
    """给已存在的 widget 树重新套样式（动态创建后用）。"""
    widget.style().unpolish(widget)
    widget.style().polish(widget)
    for c in widget.findChildren(QtWidgets.QWidget):
        c.style().unpolish(c)
        c.style().polish(c)


if __name__ == "__main__":
    app = QtWidgets.QApplication(sys.argv)
    apply(app)
    w = QtWidgets.QWidget()
    w.setWindowTitle("主题预览")
    w.resize(700, 460)
    v = QtWidgets.QVBoxLayout(w)
    v.addWidget(title_label("ClickGUI 主题预览"))
    v.addWidget(dim_label("深色底 + 霓虹强调 + 圆角"))
    h = QtWidgets.QHBoxLayout()
    for txt, kind in (("强调", "accent"), ("成功", "ok"),
                      ("危险", "danger"), ("普通", "")):
        h.addWidget(accent_button(txt, kind=kind))
    v.addLayout(h)
    h2 = QtWidgets.QHBoxLayout()
    for val, cap, col in ((72, "任务", C["accent"]),
                          (15, "分类", C["ok"]),
                          (39, "活动", C["purple"]),
                          (8.8, "战力(百万)", C["gold"])):
        h2.addWidget(big_number(val, cap, col))
    v.addLayout(h2)
    tb = QtWidgets.QTableWidget(3, 3)
    tb.setHorizontalHeaderLabels(["名称", "状态", "说明"])
    for r in range(3):
        for c in range(3):
            tb.setItem(r, c, QtWidgets.QTableWidgetItem(f"r{r}c{c}"))
    v.addWidget(tb)
    v.addWidget(QtWidgets.QLineEdit("输入框"))
    v.addWidget(QtWidgets.QComboBox())
    w.show()
    w.grab().save(os.path.join(HERE, "_theme_preview.png"))
    print("已保存 _theme_preview.png")
    sys.exit(0)
