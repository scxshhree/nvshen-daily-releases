#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★ 图鉴数据扩展 —— 把游戏「其余图鉴」全部解析出来。

## 为什么

`gamedata.py` 只覆盖 4 类（物品 4056 / 伙伴 113 / 技能 1268 / 头像 49）。
参考工具「雷小伊」有 **7 类图鉴 / 5.3 万条**。本模块补齐这个最大缺口，
从 `src_lua/config/*.lua`（**明文**）解析出另外 10 类图鉴。

**不改 `gamedata.py`**，本模块完全独立。

## 数据来源（全部在 src_lua\\config\\）

| 图鉴 | 文件 | 主表 |
|---|---|---|
| 装备 | `partner_eqm_data.lua` | `data_partner_eqm_table`（位置数组，key `"2_100"`） |
| 神圣装备 | `partner_holy_eqm_data.lua` | `data_base_info_table`（位置数组，1680） |
| 宝石/星盘 | `partner_gemstone_data.lua` | `data_upgrade_dial` + `data_upgrade` |
| 精炼 | `partner_refine_data.lua` | `data_partner_refine`（两层 `[set][id]`） |
| 觉醒 | `partner_awaken_data.lua` | `data_awake_list`（三层 `[组][阶][序]`） |
| 星魂/星盘 | `star_data.lua` | `data_star_base` + `data_star_lev_table` 等 7 张 |
| 星座技能 | `constellation_skill_data.lua` | `data_get_spirit` + `data_skill_info` |
| 神器 | `partner_artifact_data.lua` | `data_artifact_data` + `data_artifact_attr` |
| 徽章 | `halidom_data.lua` | `data_base` + `data_lvup`/`data_step`/`data_skill` |
| 公会技能 | `guild_skill_data.lua` | `data_info_table` + `data_group` + pvp 两张 |

## ★ 解析要点（复刻手册第一节）

**类型 A 字段名形式**
```lua
[1] = {id=1, name="鈷藍之靈", camp=1, ...}
```

**类型 B 位置数组形式**
```lua
["2_100"] = [[{2, 100, {{10102,1889}}, {{'atk',708}}, ...}]],
```
- 字段位置在**同文件的 function 里**（权威）：
  ```lua
  data_partner_eqm = function(key)
      ... = { type = base[1], lev = base[2], expend = base[3], ... }
  end
  ```
- **Lua 1-based → Python 0-based**
- 切分前**必须先剥掉最外层花括号**，否则所有逗号都在 depth=1 上切不开
- 找表必须搜 `"表名 = {"`（**带等号**）——直接搜表名会命中 function 里的引用

本模块实现了一个**小型 Lua 字面量解析器**（`_grab` / `_split` / `_split_kv` / `_val`），
同时吃下 A、B 两种结构，支持嵌套表、`[[ ]]` 长字符串、转义字符串。

## 名字来源（哪些表没有名字）

- **有名字**：神圣装备（`show_name`）、星座机师（`spirit_name`）、
  神器/技能芯片（借 `gamedata.name_of`）、徽章（`name`）、公会技能（`name`）
- **没有名字**：
  - `equip` —— 只有 `type/lev/expend/add/sell`。type 名借
    `item_data.lua` 的 `data_item_type`（1 武器 / 2 手套 / 3 衣服 / 4 頭盔），
    展示成 `手套 Lv.100`；**表里确实没有装备名**。
  - `refine` —— 只有属性代号（`atk`/`def`/`hp_max`…），没有中文名。
  - `awaken` —— 只有组/阶/序号 + 属性，没有名字。
  - `gemstone` 星盘等级 —— 只有 `lev`；宝石本体借物品表（`1級攻擊寶石`）。
  - `star` 星魂 —— `data_star_name` 只给 12 星座名；命格 bid（如 61143）
    在配置里没有名字。

## 用法

```python
import codex as C
C.load()                     # 解析并缓存到 codex_cache.json（带源文件指纹）
C.stats()                    # {'equip': 400, 'holy_equip': 1680, ...}
C.equip("2_100")             # 装备（type_lev）
C.holy_equip(14100204)       # 神圣装备（战斗义肢）
C.gemstone(10)               # 星盘等级
C.refine(1, 51001)           # 精炼 (set_id, rid)
C.awaken(30001)              # 觉醒（组）
C.star(61143)                # 星魂
C.spirit(1)                  # 星座技能 / 机师
C.artifact(10451)            # 神器（技能芯片）
C.halidom(1)                 # 徽章
C.guild_skill(40406)         # 公会技能
C.search("攻擊", 30)         # 跨类搜索
```

CLI：

    python codex.py                 # 每类数量 + 每类前 3 条样例
    python codex.py --cat equip     # 看某一类
    python codex.py --find 攻擊     # 搜名字
    python codex.py --force         # 强制重解析
    python codex.py --json          # 机器可读汇总
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
except Exception:
    pass

CFG_DIRS = [
    os.path.join(os.path.dirname(HERE), "src_lua", "config"),
    os.path.join(HERE, "src_lua", "config"),
    r"..\src_lua\config",
]
CACHE = os.path.join(HERE, "codex_cache.json")

CATS = ["equip", "holy_equip", "gemstone", "refine", "awaken",
        "star", "spirit", "artifact", "halidom", "guild_skill"]

CAT_CN = {
    "equip": "装备", "holy_equip": "神圣装备", "gemstone": "宝石/星盘",
    "refine": "精炼", "awaken": "觉醒", "star": "星魂/星盘",
    "spirit": "星座技能/机师", "artifact": "神器/技能芯片",
    "halidom": "徽章/圣物", "guild_skill": "公会技能",
}

# 源文件（缓存指纹用）。item_data.lua 只为装备补部位名（跨表引用）。
SRC_FILES = [
    "partner_eqm_data.lua", "partner_holy_eqm_data.lua",
    "partner_gemstone_data.lua", "partner_refine_data.lua",
    "partner_awaken_data.lua", "star_data.lua",
    "constellation_skill_data.lua", "partner_artifact_data.lua",
    "halidom_data.lua", "guild_skill_data.lua", "item_data.lua",
]

# 「名字」字段候选（有些表确实没有名字，只有属性）
NAME_FIELDS = {
    "equip": (),                                  # ★ 装备只有属性，无名字
    "holy_equip": ("show_name", "unlock_desc"),
    "gemstone": ("title",),
    "refine": ("attr",),
    "awaken": (),
    "star": ("star_desc",),
    "spirit": ("spirit_name",),
    "artifact": ("name",),
    "halidom": ("name",),
    "guild_skill": ("name",),
}


def cfg_dir():
    for d in CFG_DIRS:
        if os.path.isdir(d):
            return d
    return None


# ================================================================ Lua 字面量解析
def _skip_str(s, i):
    """s[i] 是引号或 '[' → 返回字符串结束后的下标；不是字符串则 None。"""
    n = len(s)
    c = s[i]
    if c in "\"'":
        j = i + 1
        while j < n:
            if s[j] == "\\":
                j += 2
                continue
            if s[j] == c:
                return j + 1
            j += 1
        return n
    if c == "[":
        k = i + 1
        eq = 0
        while k < n and s[k] == "=":
            eq += 1
            k += 1
        if k < n and s[k] == "[":
            close = "]" + "=" * eq + "]"
            j = s.find(close, k + 1)
            return (j + len(close)) if j >= 0 else n
    return None


def _grab(s, i):
    """从 s[i]=='{' 开始，返回配对的完整 `{...}`（识别字符串/长括号）。"""
    depth = 0
    k = i
    n = len(s)
    while k < n:
        c = s[k]
        if c in "\"'[":
            e = _skip_str(s, k)
            if e is not None:
                k = e
                continue
        if c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
            if depth == 0:
                return s[i:k + 1]
        k += 1
    return s[i:]


def _split(s):
    """按**顶层**逗号切分。★ 调用前须剥掉最外层花括号。"""
    parts = []
    buf = []
    depth = 0
    i = 0
    n = len(s)
    while i < n:
        c = s[i]
        if c in "\"'[":
            e = _skip_str(s, i)
            if e is not None:
                buf.append(s[i:e])
                i = e
                continue
        if c in "{(":
            depth += 1
            buf.append(c)
        elif c in ")}":
            depth -= 1
            buf.append(c)
        elif c == "," and depth == 0:
            parts.append("".join(buf).strip())
            buf = []
        else:
            buf.append(c)
        i += 1
    if buf:
        parts.append("".join(buf).strip())
    return [p for p in parts if p != ""]


def _split_kv(tok):
    """顶层 `k = v` → (k, v)；没有顶层等号 → (None, tok)。"""
    depth = 0
    i = 0
    n = len(tok)
    while i < n:
        c = tok[i]
        if c in "\"'[":
            e = _skip_str(tok, i)
            if e is not None:
                i = e
                continue
        if c in "{(":
            depth += 1
        elif c in ")}":
            depth -= 1
        elif c == "=" and depth == 0:
            if i + 1 < n and tok[i + 1] == "=":
                return None, tok
            return tok[:i].strip(), tok[i + 1:].strip()
        i += 1
    return None, tok


def _unquote(tok):
    if len(tok) >= 2 and tok[0] in "\"'" and tok[-1] == tok[0]:
        body = tok[1:-1]
        out = []
        i = 0
        n = len(body)
        while i < n:
            if body[i] == "\\" and i + 1 < n:
                nx = body[i + 1]
                out.append({"n": "\n", "t": "\t", "r": "\r",
                            "\\": "\\", '"': '"', "'": "'"}.get(nx, nx))
                i += 2
                continue
            out.append(body[i])
            i += 1
        return "".join(out)
    return tok


def _long_str(tok):
    """`[[xxx]]` / `[=[xxx]=]` → xxx；不是长字符串返回 None。"""
    if not tok.startswith("["):
        return None
    k = 1
    eq = 0
    while k < len(tok) and tok[k] == "=":
        eq += 1
        k += 1
    if k >= len(tok) or tok[k] != "[":
        return None
    start = k + 1
    close = "]" + "=" * eq + "]"
    j = tok.rfind(close)
    if j < 0:
        return tok[start:]
    return tok[start:j]


def _norm_key(k):
    k = k.strip()
    if k.startswith("[") and k.endswith("]"):
        k = k[1:-1].strip()
    if len(k) >= 2 and k[0] in "\"'" and k[-1] == k[0]:
        return k[1:-1]
    try:
        return int(k)
    except ValueError:
        return k


def _val(tok):
    """Lua 字面量 → Python。"""
    tok = (tok or "").strip()
    if not tok:
        return None
    c = tok[0]
    if c == "{":
        inner = tok[1:-1] if tok.endswith("}") else tok[1:]
        return _table(inner)
    if c in "\"'":
        return _unquote(tok)
    if c == "[":
        ls = _long_str(tok)
        if ls is not None:
            return ls
        return tok
    if tok == "true":
        return True
    if tok == "false":
        return False
    if tok == "nil":
        return None
    try:
        return int(tok)
    except ValueError:
        pass
    try:
        return float(tok)
    except ValueError:
        pass
    return tok


def _table(inner):
    """解析表体（已剥掉最外层花括号）。有字段名 → dict；纯位置 → list。"""
    parts = _split(inner)
    if not parts:
        return {}
    kvs = [_split_kv(p) for p in parts]
    keyed = any(k is not None for k, _ in kvs)
    if not keyed:
        return [_val(p) for p in parts]
    d = {}
    arr = []
    for k, v in kvs:
        if k is None:
            arr.append(_val(v))
        else:
            d[_norm_key(k)] = _val(v)
    if arr:
        d["_arr"] = arr
    return d


# ================================================================ 表定位
_FILES = {}


def _read(path):
    if path not in _FILES:
        try:
            _FILES[path] = open(path, encoding="utf-8", errors="replace").read()
        except Exception:
            _FILES[path] = ""
    return _FILES[path]


def _find_table(text, name):
    """★ 必须搜 `表名 = {`（带等号）——否则命中 function 里的引用。"""
    m = re.search(re.escape(name) + r"\s*=\s*\{", text)
    if not m:
        return None
    return _grab(text, text.index("{", m.start()))


def _pos_map(text, func, table):
    """从 `func = function(key) … = { fld = base[N], … }` 取字段位置。

    Lua 1-based → Python 0-based（base[1] → index 0）。
    """
    i = text.find(func + " = function")
    if i < 0:
        i = text.find(func + " =function")
    if i < 0:
        return {}
    j = text.find(table + " = {", i)
    if j < 0:
        j = text.find(table + "={", i)
    chunk = text[i: j if j > i else i + 5000]
    m = {}
    for mm in re.finditer(r"([A-Za-z_]\w*)\s*=\s*base\[(\d+)\]", chunk):
        m[int(mm.group(2)) - 1] = mm.group(1)
    return m


def load_field(path, table):
    """类型 A：字段名形式 `[k] = {id=1, name="…"}`。"""
    body = _find_table(_read(path), table)
    if body is None:
        return None
    return _table(body[1:-1])


def load_pos(path, table, func):
    """类型 B：位置数组 `[k] = [[{…}]]`，字段名来自同文件的 function。"""
    text = _read(path)
    body = _find_table(text, table)
    if body is None:
        return None
    raw = _table(body[1:-1])
    amap = _pos_map(text, func, table)
    out = {}
    for k, v in raw.items():
        if isinstance(v, str):           # 长字符串 [[{…}]] → 再解析一次
            v = _val(v)
        if isinstance(v, list):
            rec = {}
            for idx, fname in amap.items():
                rec[fname] = v[idx] if idx < len(v) else None
            rec["_raw"] = v
            out[k] = rec
        elif isinstance(v, dict):
            out[k] = v
        else:
            out[k] = v
    return out


# ================================================================ 计数/遍历
def _is_leaf(rec):
    """记录本身是叶子（不含子表）。"""
    if not isinstance(rec, dict):
        return True
    for k, v in rec.items():
        if k not in ("_raw", "_arr") and isinstance(v, dict):
            return False
    return True


def _leaves(d, depth=1):
    """数叶子条目（嵌套表按指定层数展开）。"""
    if not isinstance(d, dict):
        return 0
    if depth <= 0:
        return len(d)
    nested = False
    n = 0
    for v in d.values():
        if isinstance(v, dict) and not _is_leaf(v):
            nested = True
            n += _leaves(v, depth - 1)
    return n if nested else len(d)


def _walk(d, prefix=""):
    """展平嵌套 dict/list → (路径, 叶子记录)。"""
    if not isinstance(d, dict):
        return
    scal = {}
    nested = []
    for k, v in d.items():
        if k in ("_raw", "_arr"):
            continue
        if isinstance(v, dict) and v:        # 空表 {} 当标量，别递归出空记录
            nested.append((k, v))
        elif isinstance(v, list) and any(isinstance(x, dict) for x in v):
            for i, x in enumerate(v):
                if isinstance(x, dict):
                    nested.append(("%s[%d]" % (k, i), x))
                else:
                    scal["%s[%d]" % (k, i)] = x
        else:
            scal[k] = v
    if scal or not nested:
        yield prefix, scal
    for k, v in nested:
        for item in _walk(v, "%s%s." % (prefix, k)):
            yield item


# ================================================================ 各类解析
_DATA = {}
_EXTRA = {}
_COUNT = {}
_ERRORS = {}
_LOADED = False


def _cfg(fn):
    cd = cfg_dir()
    return os.path.join(cd, fn) if cd else None


def _cat(name):
    """装饰器：单类解析失败只记录，不拖垮整体。"""
    def deco(fn):
        def run():
            try:
                main, extras, cnt = fn()
                _DATA[name] = main or {}
                _EXTRA[name] = extras or {}
                _COUNT[name] = int(cnt) if cnt is not None else _leaves(main or {})
            except Exception as e:
                _DATA[name] = {}
                _EXTRA[name] = {}
                _COUNT[name] = 0
                _ERRORS[name] = "%s: %s" % (type(e).__name__, e)
        return run
    return deco


def _item_type_names():
    """跨表引用：`item_data.lua` 的 `data_item_type`（装备部位名）。

    装备表本身**没有名字**，只有 type/lev。type 1..4 = 武器/手套/衣服/頭盔，
    名字来自 `Config.ItemData.data_item_type`（`equipmake_main_window.lua:205`
    就是用 `Config.ItemData.data_item_type[i]` 显示部位名的）。
    """
    p = _cfg("item_data.lua")
    if not p or not os.path.exists(p):
        return {}
    try:
        return load_field(p, "data_item_type") or {}
    except Exception:
        return {}


# ---- 1. 装备 ------------------------------------------------------------
@_cat("equip")
def _p_equip():
    p = _cfg("partner_eqm_data.lua")
    if not p or not os.path.exists(p):
        raise IOError("partner_eqm_data.lua 不存在")
    main = load_pos(p, "data_partner_eqm_table", "data_partner_eqm") or {}
    ex = {}
    for t in ("data_eqm_suit", "data_partner_score", "data_eqm_compose_id"):
        v = load_field(p, t)
        if v:
            ex[t] = v
    tn = _item_type_names()                # 跨表补名字
    if tn:
        ex["_type_name"] = tn
    return main, ex, len(main)


# ---- 2. 神圣装备（战斗义肢） --------------------------------------------
@_cat("holy_equip")
def _p_holy():
    p = _cfg("partner_holy_eqm_data.lua")
    if not p or not os.path.exists(p):
        raise IOError("partner_holy_eqm_data.lua 不存在")
    main = load_pos(p, "data_base_info_table", "data_base_info") or {}
    ex = {}
    for t in ("data_suit_info", "data_attr_max_info", "data_holy_attr_score",
              "data_suit_res_prefix", "data_holy_suit_manage"):
        v = load_field(p, t)
        if v:
            ex[t] = v
    return main, ex, len(main)


# ---- 3. 宝石 / 星盘 -----------------------------------------------------
@_cat("gemstone")
def _p_gem():
    p = _cfg("partner_gemstone_data.lua")
    if not p or not os.path.exists(p):
        raise IOError("partner_gemstone_data.lua 不存在")
    dial = load_field(p, "data_upgrade_dial") or {}
    gem = load_field(p, "data_upgrade") or {}
    main = {}
    if dial:
        main["dial"] = dial
    if gem:
        main["gem"] = gem
    ex = {}
    for t in ("data_explain", "data_piece_decompose"):
        v = load_field(p, t)
        if v:
            ex[t] = v
    return main, ex, len(dial) + len(gem)


# ---- 4. 精炼 ------------------------------------------------------------
@_cat("refine")
def _p_refine():
    p = _cfg("partner_refine_data.lua")
    if not p or not os.path.exists(p):
        raise IOError("partner_refine_data.lua 不存在")
    main = load_field(p, "data_partner_refine") or {}
    ex = {}
    for t in ("data_refine_set", "data_refine_sell"):
        v = load_field(p, t)
        if v:
            ex[t] = v
    return main, ex, _leaves(main, 1)


# ---- 5. 觉醒 ------------------------------------------------------------
@_cat("awaken")
def _p_awaken():
    p = _cfg("partner_awaken_data.lua")
    if not p or not os.path.exists(p):
        raise IOError("partner_awaken_data.lua 不存在")
    main = load_field(p, "data_awake_list") or {}
    return main, {}, _leaves(main, 2)


# ---- 6. 星魂 / 星盘 -----------------------------------------------------
@_cat("star")
def _p_star():
    p = _cfg("star_data.lua")
    if not p or not os.path.exists(p):
        raise IOError("star_data.lua 不存在")
    main = {}
    for t, short in (("data_star_base", "base"), ("data_star_name", "name"),
                     ("data_star_max_lev", "max_lev")):
        v = load_field(p, t)
        if v:
            main[short] = v
    for t, f, short in (("data_set_attr_table", "data_set_attr", "set_attr"),
                        ("data_star_lev_table", "data_star_lev", "lev"),
                        ("data_star_up_table", "data_star_up", "up"),
                        ("data_star_break_table", "data_star_break", "break")):
        v = load_pos(p, t, f)
        if v:
            main[short] = v
    n = sum(len(v) for v in main.values())
    return main, {}, n


# ---- 7. 星座技能 / 机师 -------------------------------------------------
@_cat("spirit")
def _p_spirit():
    p = _cfg("constellation_skill_data.lua")
    if not p or not os.path.exists(p):
        raise IOError("constellation_skill_data.lua 不存在")
    main = {}
    sp = load_field(p, "data_get_spirit") or {}
    si = load_field(p, "data_skill_info") or {}
    if sp:
        main["spirit"] = sp
    if si:
        main["skill"] = si
    return main, {}, len(sp) + len(si)


# ---- 8. 神器（技能芯片） ------------------------------------------------
@_cat("artifact")
def _p_artifact():
    p = _cfg("partner_artifact_data.lua")
    if not p or not os.path.exists(p):
        raise IOError("partner_artifact_data.lua 不存在")
    main = load_field(p, "data_artifact_data") or {}
    ex = {}
    for t in ("data_artifact_attr", "data_artifact_attr_score",
              "data_artifact_compound", "data_artifact_resolve",
              "data_artifact_skill"):
        v = load_field(p, t)
        if v:
            ex[t] = v
    return main, ex, len(main)


# ---- 9. 徽章（圣物） ----------------------------------------------------
@_cat("halidom")
def _p_halidom():
    p = _cfg("halidom_data.lua")
    if not p or not os.path.exists(p):
        raise IOError("halidom_data.lua 不存在")
    main = load_field(p, "data_base") or {}
    ex = {}
    for t in ("data_lvup", "data_step", "data_skill", "data_max_lev",
              "data_max_step"):
        v = load_field(p, t)
        if v:
            ex[t] = v
    n = len(main)
    n += len(ex.get("data_max_lev") or {})
    n += len(ex.get("data_max_step") or {})
    for t in ("data_lvup", "data_step"):
        n += _leaves(ex.get(t) or {}, 1)
    n += len(ex.get("data_skill") or {})
    return main, ex, n


# ---- 10. 公会技能 -------------------------------------------------------
@_cat("guild_skill")
def _p_guild():
    p = _cfg("guild_skill_data.lua")
    if not p or not os.path.exists(p):
        raise IOError("guild_skill_data.lua 不存在")
    main = load_pos(p, "data_info_table", "data_info") or {}
    ex = {}
    for t in ("data_group", "data_group_sep", "data_career_list"):
        v = load_field(p, t)
        if v:
            ex[t] = v
    for t, f in (("data_pvp_attr_info_table", "data_pvp_attr_info"),
                 ("data_pvp_skill_info_table", "data_pvp_skill_info")):
        v = load_pos(p, t, f)
        if v:
            ex[t] = v
    n = len(main) + len(ex.get("data_group") or {})
    n += len(ex.get("data_pvp_attr_info_table") or {})
    n += len(ex.get("data_pvp_skill_info_table") or {})
    return main, ex, n


_PARSERS = [_p_equip, _p_holy, _p_gem, _p_refine, _p_awaken,
            _p_star, _p_spirit, _p_artifact, _p_halidom, _p_guild]


# ================================================================ 缓存
def _fingerprint(cd):
    fp = {}
    if not cd:
        return fp
    for fn in SRC_FILES:
        try:
            st = os.stat(os.path.join(cd, fn))
            fp[fn] = [st.st_size, int(st.st_mtime)]
        except Exception:
            fp[fn] = None
    return fp


def _enc(o):
    """递归序列化：dict 键加类型前缀（JSON 只吃字符串键）。

    `#3`=int 3、`=x`=str "x" —— 这样缓存往返后**逐字节等于直接解析**。
    """
    if isinstance(o, dict):
        out = {}
        for k, v in o.items():
            if isinstance(k, bool):
                kk = "?" + str(k)
            elif isinstance(k, int):
                kk = "#" + str(k)
            else:
                kk = "=" + str(k)
            out[kk] = _enc(v)
        return out
    if isinstance(o, list):
        return [_enc(x) for x in o]
    return o


def _restore(o):
    """缓存反序列化：还原键类型，保证与「直接解析」逐字节一致。"""
    if isinstance(o, dict):
        out = {}
        for k, v in o.items():
            if k[:1] == "#":
                try:
                    kk = int(k[1:])
                except ValueError:
                    kk = k[1:]
            elif k[:1] == "?":
                kk = (k[1:] == "True")
            elif k[:1] == "=":
                kk = k[1:]
            else:
                kk = k
            out[kk] = _restore(v)
        return out
    if isinstance(o, list):
        return [_restore(x) for x in o]
    return o


def _load_cache(c):
    _DATA.clear()
    _EXTRA.clear()
    _COUNT.clear()
    _ERRORS.clear()
    for k, v in (c.get("data") or {}).items():
        _DATA[k] = _restore(v)
    for k, v in (c.get("extra") or {}).items():
        _EXTRA[k] = _restore(v)
    _COUNT.update({k: int(v) for k, v in (c.get("count") or {}).items()})
    _ERRORS.update(c.get("errors") or {})


def load(force=False):
    """解析并缓存。返回 True 表示成功（至少一类非空）。"""
    global _LOADED
    if _LOADED and not force:
        return True
    cd = cfg_dir()
    fp = _fingerprint(cd)

    if not force and os.path.exists(CACHE):
        try:
            c = json.load(open(CACHE, encoding="utf-8"))
            if c.get("data") and (not cd or c.get("_fingerprint") == fp):
                _load_cache(c)
                _LOADED = True
                return True
        except Exception:
            pass

    if not cd:
        if os.path.exists(CACHE):          # 无 lua 源 → 尽量用缓存
            try:
                _load_cache(json.load(open(CACHE, encoding="utf-8")))
                _LOADED = bool(_DATA)
                return _LOADED
            except Exception:
                pass
        return False

    _FILES.clear()
    _DATA.clear()
    _EXTRA.clear()
    _COUNT.clear()
    _ERRORS.clear()
    for fn in _PARSERS:                    # ★ 单类异常已在装饰器里吞掉
        fn()

    try:
        json.dump({
            "_fingerprint": fp,
            "_src": cd,
            "data": {k: _enc(v) for k, v in _DATA.items()},
            "extra": {k: _enc(v) for k, v in _EXTRA.items()},
            "count": _COUNT,
            "errors": _ERRORS,
        }, open(CACHE, "w", encoding="utf-8"), ensure_ascii=False)
    except Exception:
        pass
    _LOADED = True
    return bool(_DATA)


def _need():
    if not _LOADED:
        load()


# ================================================================ 查询接口
def equip(bid, lev=None):
    """装备。bid 形如 `"2_100"`（type_lev）；也可 `equip(2, 100)`。

    ★ 装备表**没有名字字段**，只有 type / lev / expend / add / sell。
    """
    _need()
    key = ("%s_%s" % (bid, lev)) if lev is not None else bid
    d = _DATA.get("equip") or {}
    if key in d:
        return d[key]
    return d.get(str(key))


def equip_suit(sid):
    """装备套装（`data_eqm_suit`），sid 如 4007。"""
    _need()
    return ((_EXTRA.get("equip") or {}).get("data_eqm_suit") or {}).get(sid)


def holy_equip(bid):
    """神圣装备 / 战斗义肢（`data_base_info_table`），bid 如 14100204。"""
    _need()
    d = _DATA.get("holy_equip") or {}
    return d.get(bid) or d.get(str(bid))


def holy_suit(sid):
    """神圣装备套装（`data_suit_info`），sid 如 101。"""
    _need()
    return ((_EXTRA.get("holy_equip") or {}).get("data_suit_info") or {}).get(sid)


def gemstone(lev):
    """宝石/星盘。

    - 0..80 → 星盘等级（`data_upgrade_dial`）
    - 2000001 之类 → 宝石本体（`data_upgrade`）
    """
    _need()
    d = _DATA.get("gemstone") or {}
    return (d.get("dial") or {}).get(lev) or (d.get("gem") or {}).get(lev)


def gem(item_id):
    """宝石本体（`data_upgrade`）。"""
    _need()
    return ((_DATA.get("gemstone") or {}).get("gem") or {}).get(item_id)


def refine(set_id, rid=None):
    """精炼。`refine(set_id)` 返回该套全部；`refine(set_id, rid)` 返回单条。"""
    _need()
    d = (_DATA.get("refine") or {}).get(set_id)
    if rid is None:
        return d
    return (d or {}).get(rid)


def awaken(group):
    """觉醒。group 如 30001 → `{阶: {序号: 记录}}`。"""
    _need()
    return (_DATA.get("awaken") or {}).get(group)


def star(id):
    """星魂 / 星盘。

    - `star(1..12)` → 星座基础（`base`）+ 名称（`name`）
    - `star(61143)`  → 该星魂的 升星/突破/等级/星盘属性 四条线
    """
    _need()
    d = _DATA.get("star") or {}
    out = {}
    base = d.get("base") or {}
    names = d.get("name") or {}
    if id in base:
        out["base"] = dict(base[id])
        out["name"] = names.get(id)
    for t in ("up", "break", "lev", "set_attr"):
        rows = {}
        for k, v in (d.get(t) or {}).items():
            raw = v.get("_raw") if isinstance(v, dict) else None
            if raw and raw[0] == id:
                rows[k] = v
        if rows:
            out[t] = rows
    return out or None


def star_name(id):
    """星座名（1..12 → 白羊座…雙魚座）。"""
    _need()
    return ((_DATA.get("star") or {}).get("name") or {}).get(id)


def spirit(sid):
    """星座技能 / 机师。sid 如 1 → 机师信息 + 其全部技能等级。"""
    _need()
    d = _DATA.get("spirit") or {}
    sp = (d.get("spirit") or {}).get(sid)
    if sp is None:
        return None
    rows = {}
    for k, v in (d.get("skill") or {}).items():
        if isinstance(v, dict) and v.get("spirit_id") == sid:
            rows[k] = v
    out = dict(sp)
    out["skill_levels"] = rows
    return out


def artifact(id):
    """神器 / 技能芯片。id 如 10451。"""
    _need()
    d = _DATA.get("artifact") or {}
    a = d.get(id)
    if a is None:
        return None
    ex = _EXTRA.get("artifact") or {}
    out = dict(a)
    for t in ("data_artifact_attr", "data_artifact_attr_score",
              "data_artifact_compound", "data_artifact_resolve"):
        v = (ex.get(t) or {}).get(id)
        if v is not None:
            out[t.replace("data_artifact_", "")] = v
    return out


def halidom(id):
    """徽章 / 圣物。id 1..5。"""
    _need()
    d = _DATA.get("halidom") or {}
    b = d.get(id)
    if b is None:
        return None
    ex = _EXTRA.get("halidom") or {}
    out = dict(b)
    out["lvup"] = (ex.get("data_lvup") or {}).get(id) or {}
    out["step"] = (ex.get("data_step") or {}).get(id) or {}
    nm = b.get("name")
    out["skills"] = {k: v for k, v in (ex.get("data_skill") or {}).items()
                     if isinstance(v, dict) and v.get("name") == nm}
    return out


def guild_skill(id):
    """公会技能。id 如 40406。"""
    _need()
    return (_DATA.get("guild_skill") or {}).get(id)


# ================================================================ 统计 / 搜索
def stats():
    """每类条数（嵌套表按叶子条目计）。"""
    _need()
    return {c: int(_COUNT.get(c, 0)) for c in CATS}


def stats_detail():
    """每类明细：顶层条目 / 叶子条目 / 子表 / 错误。"""
    _need()
    out = {}
    for c in CATS:
        main = _DATA.get(c) or {}
        ex = _EXTRA.get(c) or {}
        out[c] = {
            "cn": CAT_CN.get(c, c),
            "top": len(main),
            "count": int(_COUNT.get(c, 0)),
            "extras": {k: len(v) for k, v in ex.items()
                       if isinstance(v, dict) and not k.startswith("_")},            "error": _ERRORS.get(c),
        }
    return out


def errors():
    _need()
    return dict(_ERRORS)


_ITEMNAME = {}


def _item_name(bid):
    """跨模块借名字：`gamedata.name_of(bid)`（**只读**，不改 gamedata.py）。

    ★ 它返回 `#数字` 表示未解析（该串 truthy，别直接采信）。
    """
    if not isinstance(bid, int):
        return ""
    if bid in _ITEMNAME:
        return _ITEMNAME[bid]
    nm = ""
    try:
        import gamedata as G
        if G.load():
            v = G.name_of(bid)
            if isinstance(v, str) and v and not v.startswith("#"):
                nm = v
    except Exception:
        nm = ""
    _ITEMNAME[bid] = nm
    return nm


def _name_of(cat, rec):
    if not isinstance(rec, dict):
        return ""
    if cat == "equip" and "type" in rec and "lev" in rec:
        tn = (_EXTRA.get("equip") or {}).get("_type_name") or {}
        nm = tn.get(rec.get("type"))
        if nm is None:
            nm = tn.get(str(rec.get("type")))
        if nm:
            return "%s Lv.%s" % (nm, rec.get("lev"))
    # 神器/宝石：表里没名字，名字在物品表（gamedata）
    if cat in ("artifact", "gemstone"):
        nm = _item_name(rec.get("id"))
        if nm:
            return nm
    for f in NAME_FIELDS.get(cat, ()) or ():
        v = rec.get(f)
        if isinstance(v, str) and v:
            return v
    for f in ("name", "spirit_name", "title", "show_name", "group_name",
              "attr", "star_desc"):
        v = rec.get(f)
        if isinstance(v, str) and v:
            return v
    return ""


def _blob(rec):
    try:
        return json.dumps(rec, ensure_ascii=False)
    except Exception:
        return str(rec)


def search(kw, limit=30):
    """跨类搜索（名字 / 描述 / 任意字段）。返回 [{cat, key, name, rec}]。"""
    _need()
    low = str(kw).lower()
    hits = []
    for c in CATS:
        for src in (_DATA.get(c) or {}, _EXTRA.get(c) or {}):
            for path, rec in _walk(src):
                nm = _name_of(c, rec)
                if nm and low in nm.lower():
                    hits.append({"cat": c, "key": path.rstrip("."),
                                 "name": nm, "rec": rec})
                else:
                    blob = _blob(rec)
                    if low not in blob.lower():
                        continue
                    hits.append({"cat": c, "key": path.rstrip("."),
                                 "name": nm or blob[:60], "rec": rec})
                if len(hits) >= limit:
                    return hits
    return hits


def _fmt(v):
    """标量/短列表 → 一行短串；长结构返回 None（不塞进样例行）。"""
    if isinstance(v, dict):
        return None
    if isinstance(v, list):
        if not v:
            return None
        if all(isinstance(x, (int, float, str)) for x in v):
            s = "[%s]" % ", ".join(str(x) for x in v)
        elif all(isinstance(x, list) for x in v):
            s = "[%s]" % ", ".join(" ".join(str(y) for y in x) for x in v)
        else:
            return None
        return s if len(s) <= 34 else s[:31] + "…]"
    if isinstance(v, str):
        return v if len(v) <= 24 else v[:21] + "…"
    return str(v)


def _brief(cat, key, rec):
    """一行摘要。"""
    if not isinstance(rec, dict):
        return "%-18s %s" % (key, rec)
    nm = _name_of(cat, rec)
    bits = []
    if nm:
        bits.append("name=%s" % nm)
    skip = {"name", "spirit_name", "group_name", "title", "show_name",
            "desc", "msc", "lock_desc", "tips_info", "arrt_desc",
            "skill_desc", "unlock_desc", "star_desc", "_raw", "_arr"}
    for k, v in rec.items():
        if len(bits) >= 6:
            break
        if k in skip or str(k).startswith("_"):
            continue
        if v in ("", None) or v == {} or v == []:
            continue
        s = _fmt(v)
        if s is not None:
            bits.append("%s=%s" % (k, s))
    if not bits:
        subs = [str(k) for k in rec if k not in ("_raw", "_arr")]
        bits.append("子表: " + ", ".join(subs[:6]) if subs else "(空)")
    return "%-18s %s" % (key, ", ".join(bits))


def _samples(cat, n=3):
    out = []
    for path, rec in _walk(_DATA.get(cat) or {}):
        out.append((path.rstrip("."), rec))
        if len(out) >= n:
            break
    return out


# ================================================================ CLI
def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    force = "--force" in argv
    as_json = "--json" in argv
    cat = find = None
    limit = 30
    for i, a in enumerate(argv):
        if a == "--cat" and i + 1 < len(argv):
            cat = argv[i + 1]
        if a in ("--find", "--search") and i + 1 < len(argv):
            find = argv[i + 1]
        if a == "--limit" and i + 1 < len(argv):
            limit = int(argv[i + 1])

    if not load(force=force):
        print("❌ 解析失败：找不到 lua 源目录，也没有可用缓存")
        print("   cfg_dir 候选：%s" % CFG_DIRS)
        return 1

    if as_json:
        print(json.dumps({"stats": stats(), "detail": stats_detail(),
                          "errors": errors()}, ensure_ascii=False, indent=2))
        return 0

    if find:
        hits = search(find, limit=limit)
        print("🔍 搜索 %r —— 命中 %d 条（上限 %d）" % (find, len(hits), limit))
        for h in hits:
            print("  [%-11s] %-24s %s" % (h["cat"], h["key"], h["name"]))
        if not hits:
            print("  （无）")
        return 0

    det = stats_detail()
    if cat:
        if cat not in CATS:
            print("未知类别 %r，可选：%s" % (cat, ", ".join(CATS)))
            return 1
        d = det[cat]
        print("📚 [%s] %s —— 顶层 %d 条 / 叶子 %d 条"
              % (cat, d["cn"], d["top"], d["count"]))
        if d["error"]:
            print("  ⚠️ 解析错误：%s" % d["error"])
        if d["extras"]:
            print("  子表：" + ", ".join("%s(%d)" % (k, v)
                                         for k, v in d["extras"].items()))
        print("  ---- 前 3 条样例 ----")
        for k, rec in _samples(cat):
            print("  " + _brief(cat, k, rec))
        return 0

    # 默认：全量概览
    total = 0
    print("=" * 80)
    print("图鉴数据总览   源：%s" % (cfg_dir() or "缓存"))
    print("=" * 80)
    for c in CATS:
        d = det[c]
        total += d["count"]
        print("\n%s [%s] %s   顶层 %d / 叶子 %d"
              % ("⚠️" if d["error"] else "✅", c, d["cn"], d["top"], d["count"]))
        if d["error"]:
            print("    解析错误：%s" % d["error"])
        if d["extras"]:
            print("    子表：" + ", ".join("%s(%d)" % (k, v)
                                           for k, v in d["extras"].items()))
        for k, rec in _samples(c, 3):
            print("    " + _brief(c, k, rec))
    print("\n" + "=" * 80)
    print("合计 %d 条 / %d 类" % (total, len(CATS)))
    if errors():
        print("⚠️ 失败类别：%s" % errors())
    print("=" * 80)
    return 0


if __name__ == "__main__":
    sys.exit(main())
