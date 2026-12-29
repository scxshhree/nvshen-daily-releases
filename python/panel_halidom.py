#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""圣器（徽章）只读面板 —— 22200 拉徽章现状 + 配置表算「还能注能几次」。

## 名称澄清（很重要，别搞混）

游戏里有两个都叫「圣器 / 圣物」的系统，本面板做的是**后者**：

| 模块 | 命令段 | 是什么 | 本项目任务 |
|---|---|---|---|
| `game/hallows/` | 24100~24135 / 29500~ | **神兵**（圣灵穿戴 / 进阶 / 精炼 / 幻化） | `mk_hallows` |
| `game/halidom/` | **22200~22205** | **徽章**（也叫基础徽章 / 元素徽章，5 个阵营各一个） | `mk_halidom` ★本面板 |

`halidom_data.lua` 的常量原文就叫 `halidom_open_lev = {val=90,
desc="90級開啟元素徽章"}`，所以面板标题写「圣器 / 徽章」两个词都给出来。

## 协议依据（逐行对过客户端 Lua）

```text
22200 {}   -> {list:[{id:uint8, lev:uint16, exp:uint32, step:uint8,
                      all_attr:[{name:uint8, val:uint32}]}]}
               出处 src_lua/game/halidom/halidom_controller.lua:73-83
                    （sender22200 / handle22200 → model:setAllHalidomData）

22201 {id,lev,exp,step,all_attr}    纯 s2c 推送（没有 sender），
               出处 同文件 :86-94 handle22201
               本面板**不发**，也不依赖它 —— 每次刷新只发一次 22200。

22202 {id, list:[{id:uint32}]}      激活徽章（会吃 1 个 4 星同阵营夥伴）
22203 {id}                          注能（升 exp；一次加一格）
22204 {id, list1:[{id}], list2:[{id}]}  进阶（吃夥伴）
22205 {id}                          纯 s2c；没有 send 表，发不出去
```

★ 本面板**只读**：只发 `22200`。`22202/22203/22204` 一律不发
  （注能/激活/进阶由 `task_feature.mk_halidom` 负责，且默认关）。

## 配置补全（协议只给数字，名字/上限/消耗要本地配表）

```text
src_lua/config/halidom_data.lua
    data_const["halidom_open_lev"]   = 90        开启等级
    data_base[id]    = {id, name="鈷藍之靈", camp=1, loss={{1,4,1}}}   5 条
    data_max_lev[id] = 100                       等级上限
    data_max_step[id]= 10                        进阶上限
    data_lvup[id][lev] = {loss={{17001,5},{1,50000}}, exp=10, total_exp=20,
                          attr={{'hp_max',968},{'atk',73}}, exp_attr={...}}
        → loss[1] = 本级注能要的「徽章能量」bid（17001..17005 按阵营分）
        → loss[2] = 铜钱（bid=1）
        → exp     = 注能一次涨多少经验（22203 一次 = +exp）
        → total_exp = 升一级需要多少经验
        → exp_attr  = 每注能一次额外给的属性（面板里给出「每点能量换多少属性」）

src_lua/config/attr_data.lua
    data_id_to_key  = {101→atk, 104→hp_max, …}   22200.all_attr[].name 是**这个 id**
    data_key_to_name= {atk→"攻擊", hp_max→"生命", …}
    data_type       = {…→1 绝对值 / 2 百分比}     type==2 的值要 /10 显示成 %
    data_power      = {…→power=2000,…}            战力 = Σ val*power*0.001
                                                  （partner_calculate.lua:75-97）

src_lua/config/item_data*.lua → 物品中文名（复用 panel_bag.load_item_names）

src_lua/game/backpack/backpack_const.lua:4-12  Bag_Code
    1=BACKPACK（道具背包，10500） 2=STORAGE（10501）
    3=EQUIPS（装备背包，10502）    4=HOME（家园，10503）

★ 徽章能量（17001..17005）与铜钱（1）都落在 **10500 道具背包**里
  （`halidom_main_panel.lua:443` 用的是 `getItemNumByBid(bid)`，默认
   `BACKPACK`），所以算「还能注几次」要读 10500，不是 10502。
```

## 两个 Tab

```text
Tab1 圣器列表：徽章ID | 名称 | 阵营 | 等级 | exp/需求 | 阶 | 等级上限 |
              本阶注能消耗 | 战力估算 | 属性明细
Tab2 注能材料：材料ID | 名称 | 持有 | 每次注能消耗 | 还能注几次 | 说明
```

「还能注几次」= `min(能量//每次能量, 铜钱//每次铜钱)`，
按**每级实际消耗**算（等级越低消耗越少，所以同时给出「升满这一级还需几次」）。

## 用法

```bash
python -X utf8 panel_halidom.py                  # 开窗（演示数据）
python -X utf8 panel_halidom.py --headless       # 不开窗，打印文本表（自检）
python -X utf8 panel_halidom.py --selftest       # 只验配置解析
python -X utf8 panel_halidom.py -a 账号 -p 密码 --srv ns_471   # 真账号
```

```python
from panel_halidom import HalidomPanel
w = HalidomPanel(bot_getter=lambda: my_bot, log=print)
w.refresh()
```
"""
import argparse
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")      # ★ EXE 兼容
except Exception:
    pass

# ---------------- 协议号（本面板只发第一个）----------------
CMD_HALIDOM = 22200        # 徽章数据（只读；本源）
CMD_UPDATE = 22201         # 纯 s2c 推送（不发）
CMD_UNLOCK = 22202         # 激活（吃夥伴，本面板不发）
CMD_ENERGIZE = 22203       # 注能（本面板不发）
CMD_ADVANCE = 22204        # 进阶（吃夥伴，本面板不发）
CMD_LVUP_PUSH = 22205      # 纯 s2c（无 send 表）

# 背包 / 资源命令（只读）
CMD_BAG_PROP = 10500       # 道具背包（徽章能量在这里）
CMD_BAG_EQUIP = 10502      # 装备背包（本面板不用，留作对照）
CMD_ASSETS = 10302         # 资源面板（★ 铜钱 coin 只在这里）

# ---------------- 配置 ----------------
CAMP_NAME = {1: "冰海軍", 2: "熔岩團", 3: "暴風隊", 4: "登神者", 5: "異化魔"}
CAMP_SHORT = {1: "冰海", 2: "熔岩", 3: "暴風", 4: "光", 5: "暗"}
#: 每个阵营徽章对应的「徽章能量」物品 id（halidom_data.lua data_lvup[].loss[1][1]）
CAMP_ENERGY = {1: 17001, 2: 17002, 3: 17003, 4: 17004, 5: 17005}
#: 万能能量（data_const.halidom_cost 里 17011，可替代任意阵营能量）
ENERGY_ANY = 17011
#: 铜钱 bid（item_data.lua data_assets_id2label[1] == 'coin'）
COIN_BID = 1

CFG_CANDS = [
    os.path.join(HERE, "src_lua", "config"),
    os.path.normpath(os.path.join(HERE, "..", "src_lua", "config")),
    os.path.normpath(os.path.join(HERE, "..", "..", "src_lua", "config")),
    r"..\src_lua\config",
]

_CACHE = {}


# ======================================================================
# 一、配置目录 / 读文件
# ======================================================================
def cfg_dir():
    """返回客户端配置目录（`src_lua/config`），找不到返回空串。

    优先级：环境变量 `NVSEN_CONFIG_DIR` > 本目录 `src_lua/config` >
    上两级 `../src_lua/config` > 任务书里给的绝对路径。
    判定标准是「里面真有 halidom_data.lua」，避免选中空壳目录。
    """
    env = (os.environ.get("NVSEN_CONFIG_DIR") or "").strip()
    cands = ([env] if env else []) + CFG_CANDS
    for p in cands:
        try:
            if os.path.isfile(os.path.join(p, "halidom_data.lua")):
                return os.path.normpath(p)
        except OSError:
            continue
    return ""


def _read(fn):
    """读配置目录下的一个 lua 文件；读不到返回空串（不抛）。"""
    d = cfg_dir()
    if not d:
        return ""
    try:
        with open(os.path.join(d, fn), encoding="utf-8",
                  errors="replace") as fp:
            return fp.read()
    except OSError:
        return ""


def _section(text, name):
    """按 `-- -------------------name_start` / `_end` 注释标记切出配置段。

    ★ 为什么不用 `find("data_lvup = {")` 直接找：
      `data_lvup` / `data_max_lev` / `data_step` 这些名字会**互相包含**
      （`data_lvup` 是 `data_lvup_fun` 的前缀），先找 `{` 再找 `_fun`
      很容易跨段。数据工具生成的注释分隔符是稳定的，用它最可靠。
    """
    i = text.find("-------------------%s_start" % name)
    j = text.find("-------------------%s_end" % name)
    if i < 0 or j < 0 or j <= i:
        return ""
    return text[i:j]


# ======================================================================
# 二、圣器配置（halidom_data.lua）
# ======================================================================
_RE_BASE = re.compile(r'\[(\d+)\]\s*=\s*\{id=(\d+), name="([^"]+)", '
                      r'camp=(\d+), loss=\{\{(\d+),(\d+),(\d+)\}\}')
_RE_LVUP = re.compile(r'\[(\d+)\]\s*=\s*\{id=(\d+), lev=(\d+), '
                      r'loss=\{\{(\d+),(\d+)\},\{(\d+),(\d+)\}\}, exp=(\d+), '
                      r'total_exp=(\d+)')
_RE_STEP = re.compile(
    r'\[(\d+)\]\s*=\s*\{id=(\d+), step=(\d+), conds=\{(.*?)\}, '
    r'loss_fixed=\{(.*?)\}, loss_rand=\{(.*?)\}, '
    r'loss_items=\{(.*?)\}, dynamic_attr=\{(.*?)\}, fixed_attr=\{(.*?)\}',
    re.S)
_RE_PAIR = re.compile(r'\[(\d+)\]\s*=\s*(\d+)')


def load_halidom_cfg(use_cache=True):
    """解析 `halidom_data.lua`，返回圣器静态配置。

    Returns:
        dict::

            {
              "ok": bool, "path": "...", "error": "",
              "open_lev": 90,                       # data_const.halidom_open_lev
              "energy_ids": [17001..17005, 17011, 1],  # data_const.halidom_cost
              "base": {1: {"id","name","camp","camp_name","camp_short",
                           "lock_loss":[camp,star,num]}},
              "max_lev": {1: 100},
              "max_step": {1: 10},
              "lvup": {1: {1: {"lev","energy_bid","energy_num","coin",
                               "exp","total_exp","attr":[(key,val)],
                               "exp_attr":[(key,val)]}}},
              "step": {1: {1: {"step","cond_lev","loss_rand","loss_items"}}},
            }

    出处（行号为 `src_lua/config/halidom_data.lua` 当前版本）：
        第 11-20 行   `data_const`（halidom_open_lev / halidom_cost / halidom_rule）
        第 33-39 行   `data_base`   5 个徽章
        第 52-58 行   `data_max_lev` 全 100
        第 64-70 行   `data_max_step` 全 10
        第 76-587 行  `data_lvup`    5 × 100 级
        第 593-659 行 `data_step`    5 × 11 阶（含 step=0 占位）

    读不到配置时返回 `{"ok": False, ...}`，面板降级成「只有 id 没有名字」。
    """
    if use_cache and "halidom" in _CACHE:
        return _CACHE["halidom"]
    out = {"ok": False, "path": "", "error": "",
           "open_lev": 0, "energy_ids": [],
           "base": {}, "max_lev": {}, "max_step": {},
           "lvup": {}, "step": {}}
    d = cfg_dir()
    if not d:
        out["error"] = "找不到配置目录（含 halidom_data.lua 的 src_lua/config）"
        _CACHE["halidom"] = out
        return out
    out["path"] = os.path.join(d, "halidom_data.lua")
    text = _read("halidom_data.lua")
    if not text:
        out["error"] = "halidom_data.lua 读取失败"
        _CACHE["halidom"] = out
        return out

    # ---- data_const ----
    sec = _section(text, "const")
    m = re.search(r'\["halidom_open_lev"\]\s*=\s*\{val=(\d+)', sec)
    if m:
        out["open_lev"] = int(m.group(1))
    m = re.search(r'\["halidom_cost"\]\s*=\s*\{val=\{([^}]*)\}', sec)
    if m:
        out["energy_ids"] = [int(x) for x in m.group(1).split(",")
                             if x.strip().isdigit()]

    # ---- data_base ----
    for m in _RE_BASE.finditer(_section(text, "base")):
        bid = int(m.group(2))
        camp = int(m.group(4))
        out["base"][bid] = {
            "id": bid,
            "name": m.group(3),
            "camp": camp,
            "camp_name": CAMP_NAME.get(camp, "?"),
            "camp_short": CAMP_SHORT.get(camp, "?"),
            "lock_loss": [int(m.group(5)), int(m.group(6)), int(m.group(7))],
        }

    # ---- data_max_lev / data_max_step ----
    for k, v in _RE_PAIR.findall(_section(text, "max_lev")):
        out["max_lev"][int(k)] = int(v)
    for k, v in _RE_PAIR.findall(_section(text, "max_step")):
        out["max_step"][int(k)] = int(v)

    # ---- data_lvup ----
    for m in _RE_LVUP.finditer(_section(text, "lvup")):
        hid, lev = int(m.group(2)), int(m.group(3))
        out["lvup"].setdefault(hid, {})[lev] = {
            "lev": lev,
            "energy_bid": int(m.group(4)),
            "energy_num": int(m.group(5)),
            "coin_bid": int(m.group(6)),
            "coin": int(m.group(7)),
            "exp": int(m.group(8)),
            "total_exp": int(m.group(9)),
            "attr": [],           # ★ 见下方 _lvup_extra()
            "exp_attr": [],
        }

    # ---- data_step ----
    for m in _RE_STEP.finditer(_section(text, "step")):
        hid, step = int(m.group(2)), int(m.group(3))
        cond = re.search(r"'(\w+)'\s*,\s*(\d+)", m.group(4) or "")
        out["step"].setdefault(hid, {})[step] = {
            "step": step,
            "cond_key": cond.group(1) if cond else "",
            "cond_lev": int(cond.group(2)) if cond else 0,
            "loss_rand": m.group(6) or "",
            "loss_items": m.group(7) or "",
        }

    out["ok"] = bool(out["base"])
    if not out["ok"]:
        out["error"] = out["error"] or "data_base 段没解析出内容（配置格式变了？）"

    # ★ 补 attr / exp_attr（同一个正则里塞不下三元组，单独扫一遍）
    try:
        _fill_lvup_attr(text, out)
    except Exception as e:                                # noqa: BLE001
        out["error"] = (out["error"] + " / attr 解析失败：%s" % e).strip(" /")

    _CACHE["halidom"] = out
    return out


_RE_LVUP_FULL = re.compile(
    r'\[(\d+)\]\s*=\s*\{id=(\d+), lev=(\d+), loss=\{\{(\d+),(\d+)\},'
    r'\{(\d+),(\d+)\}\}, exp=(\d+), total_exp=(\d+), exp_attr=\{(.*?)\}, '
    r'show_attr=\{(.*?)\}, attr=\{(.*?)\}\}', re.S)
_RE_ATTR_PAIR = re.compile(r"'(\w+)'\s*,\s*(\d+)")


def _fill_lvup_attr(text, out):
    """把 `data_lvup` 里的 `attr` / `exp_attr` 三元组补进 out["lvup"]。

    属性格式（原文）：`attr={{'hp_max',968},{'atk',73}}`
        → key 是 **字符串**（不是 attr_data 的数字 id；
          数字 id 是协议 `22200.all_attr[].name` 用的，两者要走不同表换算）
    """
    for m in _RE_LVUP_FULL.finditer(_section(text, "lvup")):
        hid, lev = int(m.group(2)), int(m.group(3))
        row = (out["lvup"].get(hid) or {}).get(lev)
        if not row:
            continue
        row["exp_attr"] = [(k, int(v))
                          for k, v in _RE_ATTR_PAIR.findall(m.group(10))]
        row["attr"] = [(k, int(v))
                       for k, v in _RE_ATTR_PAIR.findall(m.group(12))]


def load_attr_cfg(use_cache=True):
    """解析 `attr_data.lua`，返回属性 id/键/名称/类型/战力权重。

    Returns:
        dict::

            {"ok": bool,
             "id2key": {101:"atk", 104:"hp_max", …},    # 22200.all_attr[].name 用
             "key2name": {"atk":"攻擊", …},
             "type": {"atk":1, "hit_rate":2, …},       # 2 = 百分比
             "power": {"atk":2000, "hp_max":400, …}}

    出处（`src_lua/config/attr_data.lua`）：
        第 11-42 行   `data_id_to_key`
        第 143-174 行 `data_key_to_name`
        第 230-269 行 `data_type`（客户端 `isShowPerByStr` 判 `== 2` 时按 % 展示）
        第 186-225 行 `data_power`（战力 = Σ val × power × 0.001，
                      `partner_calculate.lua:89-96` 原文 `value*radio*0.001`）
    """
    if use_cache and "attr" in _CACHE:
        return _CACHE["attr"]
    out = {"ok": False, "id2key": {}, "key2name": {}, "type": {}, "power": {}}
    text = _read("attr_data.lua")
    if not text:
        _CACHE["attr"] = out
        return out
    for k, v in re.findall(r'\[(\d+)\]\s*=\s*"(\w+)"',
                           _section(text, "id_to_key")):
        out["id2key"][int(k)] = v
    for k, v in re.findall(r'\["(\w+)"\]\s*=\s*"([^"]+)"',
                           _section(text, "key_to_name")):
        out["key2name"][k] = v
    for k, v in re.findall(r'\["(\w+)"\]\s*=\s*(\d)\s*,?\s*\n',
                           _section(text, "type")):
        out["type"][k] = int(v)
    for k, v in re.findall(r'\["(\w+)"\]\s*=\s*\{power=(\d+)',
                           _section(text, "power")):
        out["power"][k] = int(v)
    out["ok"] = bool(out["id2key"])
    _CACHE["attr"] = out
    return out


def attr_name(key, names=None):
    """属性 key → 中文名（`atk` → `攻擊`）；取不到返回 key 本身。"""
    ac = names if names is not None else load_attr_cfg()
    return (ac.get("key2name") or {}).get(key) or str(key)


def fmt_attr(val, key, ac=None):
    """按属性类型格式化数值：type==2（百分比）→ `val/10` 加 `%`。

    出处 `halidom_main_panel.lua:333-336`：
        `if is_per == true then attr_val = (attr_val/10) .."%" end`
    """
    ac = ac if ac is not None else load_attr_cfg()
    try:
        v = int(val)
    except (TypeError, ValueError):
        return str(val)
    if (ac.get("type") or {}).get(key) == 2:
        whole, rest = divmod(abs(v), 10)
        sign = "-" if v < 0 else ""
        return ("%s%d.%d%%" % (sign, whole, rest)) if rest else \
               ("%s%d%%" % (sign, whole))
    return "{:,}".format(v)


def attr_power(attr_list, ac=None):
    """估算一组属性的战力（客户端同款公式）。

    Args:
        attr_list: `[(key, val), …]`，key 是字符串（`atk` / `hp_max` …）。
        ac: 现成的 attr 配置；None = 自动读。

    Returns:
        int：`ceil(Σ (val - not_to_power) × power × 0.001)`。
        未知属性按 0 计（客户端 `data_power[key]` 为 nil 时也是跳过）。

    ★ 出处 `partner_calculate.lua:75-97` `calculatePower`：
        `total_power = total_power + value*radio*0.001`，最后 `math.ceil`。
    """
    ac = ac if ac is not None else load_attr_cfg()
    pw = ac.get("power") or {}
    total = 0.0
    for key, val in (attr_list or []):
        r = pw.get(key)
        if not r:
            continue
        try:
            total += float(val) * r * 0.001
        except (TypeError, ValueError):
            continue
    return int(total + 0.999) if total > 0 else 0


def item_names():
    """复用 `panel_bag.load_item_names()` 的道具名表（读不到返回空 dict）。"""
    try:
        import panel_bag
        return panel_bag.load_item_names()
    except Exception:                                     # noqa: BLE001
        return {}


def iname(bid, names=None):
    """道具 id → 中文名；查不到返回 `#bid`。"""
    tb = names if names is not None else item_names()
    if bid is None:
        return "—"
    nm = tb.get(int(bid)) if tb else None
    return nm or ("#%s" % bid)


# ======================================================================
# 三、协议层（只读）
# ======================================================================
def _as_dict(x):
    """回包强制成 dict。"""
    return x if isinstance(x, dict) else {}


def fetch_halidom(r, secs=8.0):
    """发 `22200 {}` 拉徽章数据（**本面板唯一的发包**）。

    Args:
        r: `task_feature.make_r(bot, log)` 造的 R 对象（有 `.send(cmd, body, secs)`）。
        secs: 等回包秒数。

    Returns:
        list[dict]：每个徽章一条原始记录 `{id, lev, exp, step, all_attr}`；
        无回包 / 字段异常返回 `[]`（不抛）。

    ★ 只发 22200：`22201/22205` 是服务端推送（无 sender），
      `22202/22203/22204` 会改状态，本面板绝不发（见 `panel_halidom` 顶部说明）。
    """
    try:
        d = _as_dict(r.send(CMD_HALIDOM, {}, secs=secs))
    except Exception:                                     # noqa: BLE001
        return []
    out = []
    for it in (d.get("list") or []):
        if not isinstance(it, dict) or it.get("id") is None:
            continue
        out.append(it)
    return out


def fetch_bag_prop(r, secs=8.0):
    """发 `10500 {}` 拉道具背包，返回 `{base_id: 数量}`（用于算「还能注几次」）。

    Args:
        r: R 对象。
        secs: 等回包秒数。

    Returns:
        dict[int, int]：`{17002: 4396, 17011: 4541, …}`。无回包返回 `{}`。

    ★ 为什么是 10500 而不是 10502/10501：
      `halidom_main_panel.lua:443` 用的是 `getItemNumByBid(bid)`，
      该函数默认 `bag_type = BACKPACK`（`backpack_model.lua:getItemNumByBid`），
      即 **10500 道具背包**。10501 是装备背包（EQUIPS），10502 是家园（HOME）。
    """
    try:
        d = _as_dict(r.send(CMD_BAG_PROP, {}, secs=secs))
    except Exception:                                     # noqa: BLE001
        return {}
    bag = {}
    for it in (d.get("item_list") or []):
        if not isinstance(it, dict):
            continue
        try:
            bid = int(it.get("base_id") or it.get("bid") or 0)
            qty = int(it.get("quantity") or it.get("num") or 0)
        except (TypeError, ValueError):
            continue
        if bid:
            bag[bid] = bag.get(bid, 0) + qty
    return bag


def _has_send_schema(cmd, use_cache=True):
    """该命令号在 `protos.json` 的 **send** 表里是否存在（能不能主动发）。

    Returns:
        bool。`protos.json` 读不到时返回 True（乐观，让调用方照常试）。

    ★ 为什么需要：
        `10302` 在 `protos.json` 里 **send = null**（只有 recv 字段表）——
        它是**服务端推送**，客户端发不出去。
        直接 `r.send(10302)` 会让 `codec.body()` 抛 `KeyError`，
        被 `task_feature._ask` 记进 `_ENCODE_ERRORS`，看起来像故障。
        ⇒ 发之前先问一句，能发才发。
    """
    key = "send_schema"
    if use_cache and key in _CACHE:
        tb = _CACHE[key]
    else:
        tb = None
        try:
            import json
            p = os.path.join(HERE, "protos.json")
            with open(p, encoding="utf-8") as fp:
                d = json.load(fp)
            tb = d.get("send") or {}
        except Exception:                                 # noqa: BLE001
            tb = None
        _CACHE[key] = tb
    if tb is None:
        return True
    return tb.get(str(cmd)) is not None


def fetch_assets(r, secs=6.0):
    """取资源面板 `10302`（**铜钱必须从这里读，不在背包里**）。

    Args:
        r: `task_feature.make_r(bot, log)` 的 R 对象。优先用它的
           `.assets()`（会扫帧缓存，比盲发更可靠）；没有就发 10302。
        secs: 等回包秒数。

    Returns:
        dict：`{lev, exp, gold, coin, energy, activity, …}`；失败返回 `{}`。

    ★ 为什么铜钱要从 10302 读（关键，踩过就错）：
      `backpack_model.lua:getItemNumByBid(bid)` 开头第一段是：

      ```lua
      if Config.ItemData.data_assets_id2label[bid] then
          local str = Config.ItemData.data_assets_id2label[bid]
          return role_vo[str]          -- ★ 走「角色资源」，不是背包
      ```

      `item_data.lua:data_assets_id2label[1] = 'coin'`
      ⇒ 铜钱（bid=1）**永远不在 10500/10501 的 item_list 里**，
        必须读 `10302.coin`。只读背包会把铜钱当成 0，
        算出来的「还能注几次」全是 0（这个坑很容易静默发生）。

    ★★ 取数顺序（很重要）：
      `10302` 在 `protos.json` 里 **没有 send 表**（服务端推送），
      所以**先走 `r.assets()`**（它会扫 `cli.frames` 拿服务端推的那份，
      并顺手发 10300 触发一次），**只有确认 send 表存在**时才退回去发 10302。
      否则每次刷新都会白记一条 `_ENCODE_ERRORS`。
    """
    d = {}
    fn = getattr(r, "assets", None)
    if callable(fn):
        try:
            d = _as_dict(fn(secs=min(2.5, max(1.0, float(secs))),
                            refresh=True))
        except TypeError:                                 # 签名不同（无 secs）
            try:
                d = _as_dict(fn())
            except Exception:                             # noqa: BLE001
                d = {}
        except Exception:                                 # noqa: BLE001
            d = {}
    if not d and _has_send_schema(CMD_ASSETS):
        try:
            d = _as_dict(r.send(CMD_ASSETS, {}, secs=secs))
        except Exception:                                 # noqa: BLE001
            return {}
    return d


def fetch_resources(r, want_bag=True, secs=8.0):
    """一次拿齐「注能余量」需要的两类数据：道具背包 + 角色资源。

    Args:
        r: R 对象。
        want_bag: False 时只拿资源（少一次 10500）。
        secs: 背包等回包秒数。

    Returns:
        tuple(dict, dict)：
            `(bag, assets)` —— bag 里已把 `assets["coin"]` 折进 `bag[1]`，
            这样上层算「还能注几次」时只看 bag 一个数就够了。
    """
    bag = fetch_bag_prop(r, secs=secs) if want_bag else {}
    assets = fetch_assets(r)
    try:
        coin = int(assets.get("coin") or 0)
    except (TypeError, ValueError):
        coin = 0
    if coin:
        bag[COIN_BID] = coin
    return bag, assets


# ======================================================================
# 四、组装行数据（GUI 与 headless 共用，纯函数好测）
# ======================================================================
def _lvup_row(cfg, hid, lev):
    """取某徽章某级的 lvup 配置（超上限返回空 dict）。"""
    return ((cfg.get("lvup") or {}).get(hid) or {}).get(lev) or {}


def next_step_row(cfg, hid, cur_step):
    """取「下一阶」的 data_step 配置（`data_step[id][cur+1]`）。

    出处 `halidom_vo.lua:60` `local step_cfg = all_step_cfg[self.step + 1]`
    —— 客户端判断「能否进阶」看的是**下一阶**的配置。
    """
    return ((cfg.get("step") or {}).get(hid) or {}).get(cur_step + 1) or {}


def build_halidom_rows(raw_list, cfg=None, names=None, bag=None):
    """把 22200 原始记录组装成面板行（Tab1）。

    Args:
        raw_list: `fetch_halidom()` 的返回值。
        cfg: `load_halidom_cfg()`；None = 自动读。
        names: 道具名表；None = 自动读（`panel_bag.load_item_names()`）。
        bag: `fetch_bag_prop()` 的 `{bid: qty}`；None / 空 = 不显示「还能注几次」。

    Returns:
        list[dict]，每行字段见下（含 `raw` 便于二次加工）：

            id, name, camp, camp_name, camp_short,
            lev, exp, total_exp, exp_need, step, max_lev, max_step,
            energy_bid, energy_name, energy_num, coin,
            exp_per_hit, can_energize, can_energy, power, attrs(str),
            attrs_list

        ★ `can_energize` = min(能量够几次, 铜钱够几次)，
          `can_energy`   = 只看能量够几次（调试/对照用）。
    """
    cfg = cfg if cfg is not None else load_halidom_cfg()
    names = names if names is not None else item_names()
    ac = load_attr_cfg()
    bag = bag or {}
    base = cfg.get("base") or {}
    max_lev = cfg.get("max_lev") or {}
    max_step = cfg.get("max_step") or {}
    out = []
    for it in (raw_list or []):
        if not isinstance(it, dict):
            continue
        try:
            hid = int(it.get("id"))
        except (TypeError, ValueError):
            continue
        b = base.get(hid) or {}
        lev = int(it.get("lev") or 0)
        lr = _lvup_row(cfg, hid, lev) or _lvup_row(cfg, hid, max(1, lev))
        camp = b.get("camp") or hid
        e_bid = lr.get("energy_bid") or CAMP_ENERGY.get(camp) or 0
        e_num = int(lr.get("energy_num") or 0)
        coin = int(lr.get("coin") or 0)
        exp = int(it.get("exp") or 0)
        need = int(lr.get("total_exp") or 0)
        # ---- 还能注几次：能量、铜钱、万能能量 三者取最小 ----
        can = 0
        if e_num and bag:
            have_e = bag.get(e_bid, 0) + bag.get(ENERGY_ANY, 0)
            can = have_e // e_num
            if coin:
                can = min(can, bag.get(COIN_BID, 0) // coin)
        # ---- 属性：22200.all_attr[].name 是 attr_data 的数字 id ----
        attrs_list, attrs_txt = [], []
        for a in (it.get("all_attr") or []):
            if not isinstance(a, dict):
                continue
            key = (ac.get("id2key") or {}).get(int(a.get("name") or 0) if
                                               str(a.get("name") or "").isdigit()
                                               else 0)
            if not key:
                key = str(a.get("name"))
            val = a.get("val")
            attrs_list.append((key, val))
            attrs_txt.append("%s %s" % (attr_name(key, ac),
                                        fmt_attr(val, key, ac)))
        # ---- 每注能一次涨多少属性（exp_attr，原文 = 每格经验给的属性） ----
        exp_attr = lr.get("exp_attr") or []
        exp_hit = "/".join("%s+%s" % (attr_name(k, ac), fmt_attr(v, k, ac))
                           for k, v in exp_attr) or "—"
        out.append({
            "id": hid,
            "name": b.get("name") or ("徽章%s" % hid),
            "camp": camp,
            "camp_name": b.get("camp_name") or CAMP_NAME.get(camp, "?"),
            "camp_short": b.get("camp_short") or CAMP_SHORT.get(camp, "?"),
            "lev": lev,
            "exp": exp,
            "total_exp": need,
            "exp_need": max(0, need - exp),
            "step": int(it.get("step") or 0),
            "max_lev": int(max_lev.get(hid) or 0),
            "max_step": int(max_step.get(hid) or 0),
            "energy_bid": e_bid,
            "energy_name": iname(e_bid, names),
            "energy_num": e_num,
            "coin": coin,
            "exp_per_hit": int(lr.get("exp") or 0),
            "can_energize": can,
            "can_energy": 0,
            "power": attr_power(attrs_list, ac),
            "attrs": " / ".join(attrs_txt) or "—",
            "attrs_list": attrs_list,
            "raw": it,
        })
    # ★ 「还能注」= min(能量够几次, 铜钱够几次)。
    #   铜钱按**该行自己的**每次消耗算（等级越高越贵，不能用一个统一值，
    #   否则低级徽章的余量会被高级徽章的高消耗低估）。
    for r in out:
        r["can_energy"] = r["can_energize"]
        per_coin = int(r.get("coin") or 0)
        if per_coin:
            r["can_energize"] = min(r["can_energize"],
                                    int(bag.get(COIN_BID, 0)) // per_coin)
    out.sort(key=lambda x: x["id"])
    return out


def build_material_rows(rows, cfg=None, names=None, bag=None):
    """组装 Tab2「注能材料」行。

    Args:
        rows: `build_halidom_rows()` 的结果（用来知道每个徽章要哪种能量）。
        cfg, names, bag: 同上。

    Returns:
        list[dict]：`{bid, name, have, per, can, desc, camp, camp_name, ids}`

    口径：
        `per`    = 该阵营徽章**当前等级**下每次注能消耗的能量数
                   （`data_lvup[id][lev].loss[1][2]`；等级越高越贵）
        `can`    = `min(have // per, 铜钱 // 每次铜钱)`
                   —— 注能同时要能量和铜钱，两个都够才算「还能注几次」；
                      只算能量会给出偏乐观的数字（这是很容易犯的错）
        同一材料可能被多个徽章共用（实际不会 —— 5 个阵营各一种），
        所以按 bid 聚合，把用它的徽章 id 列在 `ids` 里。
    """
    cfg = cfg if cfg is not None else load_halidom_cfg()
    names = names if names is not None else item_names()
    bag = bag or {}
    coin_per = max([int(r.get("coin") or 0) for r in (rows or [])] or [0])
    coin_have = int(bag.get(COIN_BID, 0))
    coin_cap = (coin_have // coin_per) if coin_per else 0
    agg = {}
    for r in (rows or []):
        bid = r.get("energy_bid")
        if not bid:
            continue
        a = agg.setdefault(bid, {"bid": bid,
                                 "per": 0, "ids": [],
                                 "camp": r.get("camp"),
                                 "camp_name": r.get("camp_name")})
        a["per"] = max(a["per"], int(r.get("energy_num") or 0))
        a["ids"].append(r.get("id"))
    out = []
    for bid, a in sorted(agg.items()):
        have = int(bag.get(bid, 0))
        per = int(a["per"] or 0)
        by_energy = (have // per) if per else 0
        # 能量材料本身只看「能量够几次」；铜钱够不够由 Tab1 每行单独算
        # （每个徽章的铜钱消耗不同）。能量 = 自己的 + 万能能量可替代的那份。
        can = by_energy + ((int(bag.get(ENERGY_ANY, 0)) // per)
                           if per and bid != ENERGY_ANY else 0)
        desc = "阵营徽章能量（注能用）"
        if bid != ENERGY_ANY and bag.get(ENERGY_ANY):
            desc += "；另可用全能能量 %s 个（≈+%d 次）" % (
                fmt_num(bag.get(ENERGY_ANY)), int(bag.get(ENERGY_ANY)) // per
                if per else 0)
        desc += "；★ 真实可注次数还受铜钱限制，看 Tab1「还能注」"
        out.append({
            "bid": bid,
            "name": iname(bid, names),
            "have": have,
            "per": per,
            "can": can,
            "can_energy": by_energy,
            "camp": a.get("camp"),
            "camp_name": a.get("camp_name") or "",
            "ids": a.get("ids") or [],
            "desc": desc,
        })
    # ★ 万能能量单列一行（能替代任意阵营能量，见 item_data 物品说明）
    if bag.get(ENERGY_ANY) or any(ENERGY_ANY == r.get("energy_bid")
                                  for r in (rows or [])):
        per = max([int(r.get("energy_num") or 0) for r in (rows or [])] or [0])
        have = int(bag.get(ENERGY_ANY, 0))
        by_energy = (have // per) if per else 0
        out.append({
            "bid": ENERGY_ANY,
            "name": iname(ENERGY_ANY, names),
            "have": have,
            "per": per,
            "can": by_energy,
            "can_energy": by_energy,
            "camp": 0,
            "camp_name": "通用",
            "ids": [r.get("id") for r in (rows or [])],
            "desc": "可替代任意阵营能量（全部徽章通用）；★ 上面每种能量的"
                    "「还能注」已把这一份算进去，别重复加",
        })
    # ★ 铜钱也消耗，单列出来，方便看「是被铜钱卡住还是被能量卡住」
    out.append({
        "bid": COIN_BID,
        "name": iname(COIN_BID, names),
        "have": coin_have,
        "per": coin_per,
        "can": coin_cap,
        "can_energy": coin_cap,
        "camp": 0,
        "camp_name": "货币",
        "ids": [r.get("id") for r in (rows or [])],
        "desc": "注能固定消耗铜钱（等级越高越贵）；★ 来源是 10302.coin，不在背包",
    })
    return out


def summarize(rows):
    """统计一行摘要（顶部提示用）。

    Returns:
        dict：`{"n":徽章数, "max_lev":最高等级, "sum_lev":等级和,
               "power":战力合计, "can":可注能次数合计, "camps":[阵营名...]}`
    """
    rows = rows or []
    levs = [r.get("lev") or 0 for r in rows]
    return {
        "n": len(rows),
        "max_lev": max(levs) if levs else 0,
        "sum_lev": sum(levs),
        "power": sum(int(r.get("power") or 0) for r in rows),
        "can": sum(int(r.get("can_energize") or 0) for r in rows),
        "camps": [r.get("camp_name") for r in rows if r.get("camp_name")],
    }


def fmt_summary(st):
    """把 `summarize()` 结果拼成一行中文摘要。"""
    st = st or {}
    if not st.get("n"):
        return "圣器 0 个（未激活 / 未到 90 级 / 22200 无回包）"
    return ("圣器 %d 个（%s）· 最高 Lv.%s · 等级和 %s · 战力≈%s · 可注能 %s 次"
            % (st.get("n"), "/".join(st.get("camps") or []),
               st.get("max_lev"), st.get("sum_lev"),
               "{:,}".format(st.get("power") or 0), st.get("can")))


def fmt_num(v):
    """数字千分位；非数字原样返回。"""
    try:
        return "{:,}".format(int(v))
    except (TypeError, ValueError):
        return str(v)


# ======================================================================
# 五、Qt 面板（PyQt5 缺失时降级成占位类，协议函数仍可用）
# ======================================================================
def _qt():
    """延迟导入 PyQt5（headless 自检时不需要 Qt）。"""
    from PyQt5 import QtCore, QtGui, QtWidgets
    return QtCore, QtGui, QtWidgets


TABLE1_COLS = ("徽章ID", "名称", "阵营", "等级", "经验/升级需求", "阶",
               "上限", "每次注能消耗", "还能注", "战力≈", "属性")
(C1_ID, C1_NAME, C1_CAMP, C1_LEV, C1_EXP, C1_STEP, C1_CAP,
 C1_COST, C1_CAN, C1_POW, C1_ATTR) = range(len(TABLE1_COLS))

TABLE2_COLS = ("材料ID", "名称", "持有", "每次消耗", "还能注", "所属", "说明")
(C2_ID, C2_NAME, C2_HAVE, C2_PER, C2_CAN, C2_CAMP, C2_DESC) = range(
    len(TABLE2_COLS))


try:
    _QtCore, _QtGui, _QtWidgets = _qt()

    class _NumItem(_QtWidgets.QTableWidgetItem):
        """数值单元格：显示可带千分位，排序按数值（`UserRole` 存原值）。"""

        def __init__(self, text, number=None):
            super(_NumItem, self).__init__(str(text))
            self._num = number
            self.setData(_QtCore.Qt.UserRole, number)
            self.setTextAlignment(_QtCore.Qt.AlignRight
                                  | _QtCore.Qt.AlignVCenter)
            self.setFlags(_QtCore.Qt.ItemIsEnabled | _QtCore.Qt.ItemIsSelectable)

        def __lt__(self, other):
            """按 `UserRole` 的数值比较；拿不到就退回字符串比较。"""
            try:
                return float(self._num) < float(other.data(_QtCore.Qt.UserRole))
            except (TypeError, ValueError):
                return super(_NumItem, self).__lt__(other)

    class _Worker(_QtCore.QThread):
        """后台拉数据（22200 + 10500），避免 RTT 卡界面。

        ★ 为什么放线程里：`RShim.send` 每次至少等 `secs` 级超时，
          两个命令串行起来一旦服务端慢就 5~16 秒，主线程会假死。
        """

        done = _QtCore.pyqtSignal(object, object, object)  # (raw, bag, assets)
        failed = _QtCore.pyqtSignal(str)
        logged = _QtCore.pyqtSignal(str)

        def __init__(self, r, want_bag=True, parent=None):
            super(_Worker, self).__init__(parent)
            self.r = r
            self.want_bag = want_bag

        def run(self):
            """线程体：22200 → 10500/10302 → emit (raw, bag, assets)。"""
            try:
                self.logged.emit("拉 22200 徽章数据 …")
                raw = fetch_halidom(self.r)
                bag = {}
                assets = {}
                if self.want_bag:
                    self.logged.emit("拉 10500 道具背包 + 10302 资源（铜钱）…")
                    bag, assets = fetch_resources(self.r)
                self.done.emit(raw, bag, assets)
            except Exception as e:                        # noqa: BLE001
                self.failed.emit("%s: %s" % (type(e).__name__, e))

    class HalidomPanel(_QtWidgets.QWidget):
        """圣器（徽章）只读面板。

        Tab1 圣器列表：徽章ID / 名称 / 阵营 / 等级 / 经验 / 阶 / 上限 /
                       每次注能消耗 / 还能注 / 战力≈ / 属性
        Tab2 注能材料：材料ID / 名称 / 持有 / 每次消耗 / 还能注 / 所属 / 说明

        Args:
            bot_getter: 无参函数，返回带 `.cli` 的 bot；None = 只能用 `set_data`。
            parent: 父控件。
            log: 日志回调（缺省写状态栏 + stdout）。

        ★ 只读：全程只发 `22200` 与 `10500`，**绝不发** 22202/22203/22204。
        """

        def __init__(self, bot_getter=None, parent=None, log=None):
            super(HalidomPanel, self).__init__(parent)
            self._bot_getter = bot_getter
            self._log_fn = log
            self._worker = None
            self._rows = []
            self._mats = []
            self._bag = {}
            self._assets = {}
            self._stat = {}
            self._cfg = load_halidom_cfg()
            self._names = item_names()
            self._build_ui()

        # ------------------------------------------------ UI
        def _build_ui(self):
            """搭界面：工具条 + 两个 Tab + 状态栏。"""
            v = _QtWidgets.QVBoxLayout(self)
            v.setContentsMargins(8, 8, 8, 8)
            v.setSpacing(6)

            bar = _QtWidgets.QHBoxLayout()
            self.btn_refresh = _QtWidgets.QPushButton("刷新（22200 + 10500）")
            self.btn_refresh.setToolTip(
                "只发 22200 读徽章 + 10500 读道具背包；不发注能/解锁/进阶")
            self.btn_refresh.clicked.connect(self.refresh)
            bar.addWidget(self.btn_refresh)

            self.chk_bag = _QtWidgets.QCheckBox("顺带读背包算注能余量")
            self.chk_bag.setChecked(True)
            self.chk_bag.setToolTip("多一次 10500；不勾就只有等级/属性没有「还能注几次」")
            bar.addWidget(self.chk_bag)

            bar.addSpacing(12)
            self.lb_sum = _QtWidgets.QLabel("未加载")
            self.lb_sum.setWordWrap(True)
            bar.addWidget(self.lb_sum, 1)
            v.addLayout(bar)

            self.tabs = _QtWidgets.QTabWidget()
            self.tb_h = self._make_table(TABLE1_COLS, stretch=C1_ATTR)
            self.tb_m = self._make_table(TABLE2_COLS, stretch=C2_DESC)
            self.tabs.addTab(self.tb_h, "圣器列表")
            self.tabs.addTab(self.tb_m, "注能材料")
            v.addWidget(self.tabs, 1)

            self.lb_status = _QtWidgets.QLabel(
                "就绪（只读：只发 22200 / 10500；22202/22203/22204 一律不发）")
            self.lb_status.setWordWrap(True)
            self.lb_status.setStyleSheet("color:#8b949e;")
            v.addWidget(self.lb_status)

        def _make_table(self, cols, stretch=-1):
            """造一个统一风格的只读表（排序开、整行选、表头不显示行号）。"""
            tb = _QtWidgets.QTableWidget(0, len(cols))
            tb.setHorizontalHeaderLabels(list(cols))
            tb.setEditTriggers(_QtWidgets.QAbstractItemView.NoEditTriggers)
            tb.setSelectionBehavior(_QtWidgets.QAbstractItemView.SelectRows)
            tb.setSelectionMode(_QtWidgets.QAbstractItemView.SingleSelection)
            tb.setAlternatingRowColors(True)
            tb.setSortingEnabled(True)
            tb.verticalHeader().setVisible(False)
            hh = tb.horizontalHeader()
            for i in range(len(cols)):
                hh.setSectionResizeMode(i, _QtWidgets.QHeaderView.ResizeToContents)
            if 0 <= stretch < len(cols):
                hh.setSectionResizeMode(stretch, _QtWidgets.QHeaderView.Stretch)
            return tb

        # ------------------------------------------------ 基础
        def _say(self, msg):
            """写状态栏 + 外部日志 + stdout（面板里没有 console）。"""
            try:
                self.lb_status.setText(str(msg))
            except Exception:                             # noqa: BLE001
                pass
            if callable(self._log_fn):
                try:
                    self._log_fn(str(msg))
                except Exception:                         # noqa: BLE001
                    pass
            try:
                print(msg)
            except Exception:                             # noqa: BLE001
                pass

        def _make_r(self):
            """从 `bot_getter` 造 R；没有 bot 返回 None。"""
            if not callable(self._bot_getter):
                return None
            try:
                bot = self._bot_getter()
            except Exception as e:                        # noqa: BLE001
                self._say("取 bot 失败：%s" % e)
                return None
            if bot is None:
                return None
            try:
                import task_feature as TF
                return TF.make_r(bot, self._say)
            except Exception as e:                        # noqa: BLE001
                self._say("make_r 失败 %s: %s" % (type(e).__name__, e))
                return None

        def stop(self):
            """停后台线程（关窗前 / 宿主退出前调用；防 QThread 析构 abort）。"""
            w = self._worker
            if w is None:
                return
            try:
                if w.isRunning():
                    w.requestInterruption()
                    w.quit()
                    w.wait(1500)
            except Exception:                             # noqa: BLE001
                pass
            self._worker = None

        # 宿主（panel_window）用的别名
        def wait_workers(self, msec=3000):
            """兼容宿主的多线程收尾钩子（等价 `stop()`）。"""
            self.stop()

        # ------------------------------------------------ 刷新
        def refresh(self):
            """刷新：后台发 22200（+10500），回来填两个 Tab。"""
            r = self._make_r()
            if r is None:
                self._say("没有可用 bot —— 只能用演示数据 / set_data 注入")
                return None
            self.stop()
            self.btn_refresh.setEnabled(False)
            self._say("刷新中 …")
            w = _Worker(r, want_bag=self.chk_bag.isChecked(), parent=None)
            w.logged.connect(self._say)
            w.done.connect(self._on_done)
            w.failed.connect(self._on_failed)
            w.finished.connect(lambda: self.btn_refresh.setEnabled(True))
            w.finished.connect(self._clear_worker)
            self._worker = w
            w.start()
            return True

        def _clear_worker(self):
            """线程结束后松引用（本身不 deleteLater，避免和 finished 抢对象）。"""
            self._worker = None

        def _on_failed(self, msg):
            """后台失败 → 状态栏说明原因。"""
            self._say("刷新失败：%s" % msg)

        def _on_done(self, raw, bag, assets):
            """后台成功 → 组装行 + 填表。"""
            self._bag = bag or {}
            self._assets = assets or {}
            self.set_data(
                raw, bag=self._bag,
                note=("" if self._bag else
                      "未读背包/资源（无法算注能余量）"))

        def set_data(self, raw_list, bag=None, assets=None, note=""):
            """直接灌数据（演示 / 自检 / 注入用，不发协议）。

            Args:
                raw_list: 22200 的 `list`（`[{id,lev,exp,step,all_attr}]`）。
                bag: `{bid: qty}`；None = 沿用上次。铜钱（bid=1）可以塞在这里，
                     也可以放 `assets["coin"]`（后者优先）。
                assets: 10302 资源 dict；给了就用里面的 `coin` 覆盖 `bag[1]`。
                note: 追加到状态栏的说明。
            """
            if bag is not None:
                self._bag = dict(bag)
            if assets is not None:
                self._assets = dict(assets)
                try:
                    coin = int((self._assets or {}).get("coin") or 0)
                except (TypeError, ValueError):
                    coin = 0
                if coin:
                    self._bag[COIN_BID] = coin
            self._rows = build_halidom_rows(raw_list, self._cfg,
                                            self._names, self._bag)
            self._mats = build_material_rows(self._rows, self._cfg,
                                             self._names, self._bag)
            self._stat = summarize(self._rows)
            self.lb_sum.setText(fmt_summary(self._stat))
            self._fill_halidom()
            self._fill_material()
            if note:
                self._say(note)
            else:
                self._say("已加载 %d 个圣器 / %d 种注能材料"
                          % (len(self._rows), len(self._mats)))
            return self._rows

        # ------------------------------------------------ 渲染
        def _fill_halidom(self):
            """填 Tab1。"""
            tb = self.tb_h
            tb.setSortingEnabled(False)
            tb.setRowCount(0)
            tb.setRowCount(len(self._rows))
            for i, r in enumerate(self._rows):
                cap = ("Lv.%s / 阶%s" % (r["max_lev"], r["max_step"])
                       if r["max_lev"] else "—")
                cost = ("%s x%s + 铜钱 %s"
                        % (r["energy_name"], r["energy_num"],
                           fmt_num(r["coin"])) if r["energy_num"] else "—")
                exp_txt = ("%s / %s（还差 %s）"
                           % (fmt_num(r["exp"]), fmt_num(r["total_exp"]),
                              fmt_num(r["exp_need"]))
                           if r["total_exp"] else fmt_num(r["exp"]))
                cells = [
                    _NumItem(r["id"], r["id"]),
                    _QtWidgets.QTableWidgetItem(r["name"]),
                    _QtWidgets.QTableWidgetItem(r["camp_name"]),
                    _NumItem("Lv.%s" % r["lev"], r["lev"]),
                    _QtWidgets.QTableWidgetItem(exp_txt),
                    _NumItem(r["step"], r["step"]),
                    _QtWidgets.QTableWidgetItem(cap),
                    _QtWidgets.QTableWidgetItem(cost),
                    _NumItem(int(r["can_energize"]), r["can_energize"]),
                    _NumItem(fmt_num(r["power"]), r["power"]),
                    _QtWidgets.QTableWidgetItem(r["attrs"]),
                ]
                # 满级 / 满阶 灰掉；可注能标绿
                if r["max_lev"] and r["lev"] >= r["max_lev"]:
                    for c in (3, 4):
                        cells[c].setForeground(
                            _QtGui.QBrush(_QtGui.QColor("#8b949e")))
                if int(r["can_energize"]) > 0:
                    cells[C1_CAN].setForeground(
                        _QtGui.QBrush(_QtGui.QColor("#1a7f37")))
                for c, it in enumerate(cells):
                    tb.setItem(i, c, it)
            tb.setSortingEnabled(True)
            if self._rows:
                tb.sortItems(C1_LEV, _QtCore.Qt.AscendingOrder)

        def _fill_material(self):
            """填 Tab2。"""
            tb = self.tb_m
            tb.setSortingEnabled(False)
            tb.setRowCount(0)
            tb.setRowCount(len(self._mats))
            for i, m in enumerate(self._mats):
                cells = [
                    _NumItem(m["bid"], m["bid"]),
                    _QtWidgets.QTableWidgetItem(m["name"]),
                    _NumItem(fmt_num(m["have"]), m["have"]),
                    _NumItem(fmt_num(m["per"]), m["per"]),
                    _NumItem(int(m["can"]), m["can"]),
                    _QtWidgets.QTableWidgetItem(m["camp_name"]),
                    _QtWidgets.QTableWidgetItem(m["desc"]),
                ]
                if int(m["can"]) <= 0:
                    cells[C2_CAN].setForeground(
                        _QtGui.QBrush(_QtGui.QColor("#b62324")))
                else:
                    cells[C2_CAN].setForeground(
                        _QtGui.QBrush(_QtGui.QColor("#1a7f37")))
                for c, it in enumerate(cells):
                    tb.setItem(i, c, it)
            tb.setSortingEnabled(True)

        # ------------------------------------------------ 便捷
        def export_rows(self):
            """导出当前圣器行（list[dict]），给报告 / 外部用。"""
            return list(self._rows)

        def export_materials(self):
            """导出当前注能材料行。"""
            return list(self._mats)

except Exception as _qt_err:                                  # noqa: BLE001
    class HalidomPanel(object):                               # type: ignore
        """PyQt5 不可用时的占位类（保证 import 不失败，协议函数照常可用）。"""

        def __init__(self, *a, **kw):
            raise RuntimeError("PyQt5 不可用：%s" % _qt_err)


# ======================================================================
# 六、演示数据 / headless / 自检
# ======================================================================
def _demo_raw():
    """演示用的 22200 回包（数值取自 `_p1_verify.log` 实测，保证真实感）。

    实测参考（`_p1_verify.log:23-28`）：
        id=4 lev=53 exp=30 step=5 / id=1 lev=56 exp=40 step=5
        id=2 lev=61 exp=20 step=6 / id=3 lev=50 exp=30 step=5
        id=5 lev=56 exp=30 step=5
    """
    return [
        {"id": 1, "lev": 56, "exp": 40, "step": 5,
         "all_attr": [{"name": 101, "val": 7404},
                      {"name": 104, "val": 101163}]},
        {"id": 2, "lev": 61, "exp": 20, "step": 6,
         "all_attr": [{"name": 101, "val": 8112},
                      {"name": 104, "val": 112004}]},
        {"id": 3, "lev": 50, "exp": 30, "step": 5,
         "all_attr": [{"name": 101, "val": 6964},
                      {"name": 104, "val": 94870}]},
        {"id": 4, "lev": 53, "exp": 30, "step": 5,
         "all_attr": [{"name": 101, "val": 7917},
                      {"name": 104, "val": 104551}]},
        {"id": 5, "lev": 56, "exp": 30, "step": 5,
         "all_attr": [{"name": 101, "val": 7493},
                      {"name": 104, "val": 100315}]},
    ]


def _demo_bag():
    """演示用 10500 道具背包（能量数量参照 `bag_snaps/r8.json` 实测）。

    ★ 刻意**不含**铜钱（bid=1）—— 铜钱在 10302 的 `coin` 字段里，
      放到 `_demo_assets()` 才符合真实取数路径。
    """
    return {17001: 1200, 17002: 4396, 17003: 3100, 17004: 2600, 17005: 1800,
            17011: 4541}


def _demo_assets():
    """演示用 10302 资源（只取面板需要的几个字段）。"""
    return {"lev": 179, "coin": 12_000_000, "gold": 3200, "activity": 60,
            "energy": 240}


def _demo_bag_with_coin():
    """演示用「合并后的 bag」（铜钱已从 assets 折进来），供 headless 用。"""
    b = _demo_bag()
    b[COIN_BID] = int(_demo_assets().get("coin") or 0)
    return b


def print_headless(rows=None, mats=None, note=""):
    """文本表格输出（不依赖 Qt，CI / 快速核对用）。"""
    cfg = load_halidom_cfg()
    names = item_names()
    bag = _demo_bag_with_coin()
    rows = rows if rows is not None else build_halidom_rows(
        _demo_raw(), cfg, names, bag)
    mats = mats if mats is not None else build_material_rows(
        rows, cfg, names, bag)
    print("")
    print("[配置] %s" % (cfg.get("path") or "<未找到>"))
    print("[配置] data_base %d 个 / data_lvup %d 个徽章 / data_step %d 个徽章"
          % (len(cfg.get("base") or {}), len(cfg.get("lvup") or {}),
             len(cfg.get("step") or {})))
    print("[配置] 开放等级 %s（data_const.halidom_open_lev）"
          % (cfg.get("open_lev") or "?"))
    if cfg.get("error"):
        print("[配置] ⚠ %s" % cfg["error"])
    print("[统计] %s" % fmt_summary(summarize(rows)))
    if note:
        print("[说明] %s" % note)
    print("")
    print("== Tab1 圣器列表 ==")
    head = ("%4s %-10s %-5s %8s %16s %4s %-12s %-26s %6s %10s"
            % ("ID", "名称", "阵营", "等级", "经验/需求", "阶", "上限",
               "每次注能消耗", "还能注", "战力≈"))
    print(head)
    print("-" * 132)
    for r in rows:
        print("%4s %-10s %-5s %8s %16s %4s %-12s %-26s %6s %10s"
              % (r["id"], r["name"], r["camp_short"],
                 "Lv.%s" % r["lev"],
                 ("%s/%s" % (r["exp"], r["total_exp"])) if r["total_exp"]
                 else str(r["exp"]),
                 r["step"],
                 ("%s/阶%s" % (r["max_lev"], r["max_step"]))
                 if r["max_lev"] else "-",
                 ("%s x%s + %s" % (r["energy_name"], r["energy_num"],
                                   fmt_num(r["coin"])))
                 if r["energy_num"] else "-",
                 r["can_energize"], fmt_num(r["power"])))
        print("       属性：%s" % r["attrs"])
    print("")
    print("== Tab2 注能材料 ==")
    print("%8s %-16s %10s %8s %8s %-6s %s"
          % ("材料ID", "名称", "持有", "每次", "还能注", "所属", "说明"))
    print("-" * 96)
    for m in mats:
        print("%8s %-16s %10s %8s %8s %-6s %s"
              % (m["bid"], m["name"], fmt_num(m["have"]), fmt_num(m["per"]),
                 m["can"], m["camp_name"], m["desc"]))
    return rows, mats


def _selftest():
    """只验配置解析与换算，不开窗、不联网。返回退出码（0=过）。"""
    cfg = load_halidom_cfg()
    ac = load_attr_cfg()
    names = item_names()
    print("[selftest] 配置目录：%s" % (cfg_dir() or "<未找到>"))
    print("[selftest] base=%d  max_lev=%d  max_step=%d  lvup-id=%d  step-id=%d"
          % (len(cfg.get("base") or {}), len(cfg.get("max_lev") or {}),
             len(cfg.get("max_step") or {}), len(cfg.get("lvup") or {}),
             len(cfg.get("step") or {})))
    print("[selftest] attr id2key=%d  key2name=%d  power=%d"
          % (len(ac.get("id2key") or {}), len(ac.get("key2name") or {}),
             len(ac.get("power") or {})))
    print("[selftest] 名表 %d 条" % len(names))
    for hid in sorted(cfg.get("base") or {}):
        b = cfg["base"][hid]
        lr = _lvup_row(cfg, hid, 1)
        print("    id=%s %-6s camp=%s 能量=%s  Lv1 消耗=%s x%s + 铜钱 %s"
              % (hid, b["name"], b["camp_name"],
                 iname((lr or {}).get("energy_bid"), names),
                 iname((lr or {}).get("energy_bid"), names),
                 (lr or {}).get("energy_num"), fmt_num((lr or {}).get("coin"))))
    st = next_step_row(cfg, 1, 0)
    print("[selftest] data_step[1][1] = %s" % st)
    print("[selftest] 百分比换算：atk=%s  crit_rate=%s  hp_max_per=%s"
          % (fmt_attr(1234, "atk", ac), fmt_attr(278, "crit_rate", ac),
             fmt_attr(600, "hp_max_per", ac)))
    rows = build_halidom_rows(_demo_raw(), cfg, names, _demo_bag_with_coin())
    mats = build_material_rows(rows, cfg, names, _demo_bag_with_coin())
    print("[selftest] 演示行：圣器 %d / 材料 %d" % (len(rows), len(mats)))
    print("[selftest] 摘要：%s" % fmt_summary(summarize(rows)))
    ok = bool(cfg.get("base")) and bool(rows) and bool(mats)
    print("[selftest] %s" % ("通过" if ok else "失败：配置或组装有问题"))
    return 0 if ok else 2


def _login(account, password, srv, channel=None, log=print):
    """真实登录并返回 bot（失败返回 None）。

    走 `offline_login3.OfflineLogin(...).fetch_roles(srv)` → `.connect(role)`。
    """
    try:
        from offline_login3 import OfflineLogin
    except Exception as e:                                # noqa: BLE001
        log("导入 offline_login3 失败：%s" % e)
        return None
    try:
        ol = OfflineLogin(account, password, log=log, channel=channel)
        roles = ol.fetch_roles(srv)
    except Exception as e:                                # noqa: BLE001
        log("登录异常 %s: %s" % (type(e).__name__, e))
        return None
    if not roles:
        log("没拿到角色：%s" % (getattr(ol, "last_error", "") or "未知"))
        return None
    log("角色 %d 个，用第一个：%s"
        % (len(roles), roles[0].get("name") or roles[0].get("rid")))
    try:
        return ol.connect(roles[0])
    except Exception as e:                                # noqa: BLE001
        log("进服失败 %s: %s" % (type(e).__name__, e))
        return None


def main(argv=None):
    """命令行入口：演示 / 自检 / headless / 真实登录。返回退出码。"""
    ap = argparse.ArgumentParser(description="圣器（徽章）只读面板 22200")
    ap.add_argument("--headless", action="store_true",
                    help="不开窗，打印文本表格（自检）")
    ap.add_argument("--selftest", action="store_true", help="只验配置解析")
    ap.add_argument("-a", "--account", default="", help="账号（真数据时需要）")
    ap.add_argument("-p", "--password", default="", help="密码")
    ap.add_argument("--srv", default="ns_471", help="区服 id（默认 ns_471）")
    ap.add_argument("--channel", default=None,
                    help="渠道（gjx / h365 / plus18）")
    a = ap.parse_args(argv)

    if a.selftest:
        return _selftest()

    if a.headless:
        print_headless(note="演示数据（未联网）")
        return 0

    try:
        app = _QtWidgets.QApplication.instance() or \
            _QtWidgets.QApplication(sys.argv[:1])
    except NameError:
        print("未安装 PyQt5，改用 headless 输出")
        print_headless(note="演示数据（PyQt5 不可用）")
        return 0

    bot_box = {"bot": None}
    if a.account and a.password:
        print("[login] %s @ %s …" % (a.account, a.srv))
        bot_box["bot"] = _login(a.account, a.password, a.srv, a.channel)

    win = _QtWidgets.QWidget()
    win.setWindowTitle("圣器（徽章）面板%s"
                       % ("" if bot_box["bot"] else "（演示数据）"))
    win.resize(1180, 720)
    lay = _QtWidgets.QVBoxLayout(win)
    lay.setContentsMargins(0, 0, 0, 0)
    panel = HalidomPanel(bot_getter=lambda: bot_box["bot"], parent=win)
    lay.addWidget(panel)

    if bot_box["bot"] is not None:
        panel.refresh()
    else:
        panel.set_data(_demo_raw(), bag=_demo_bag(), assets=_demo_assets(),
                       note="演示数据（不登录）；真数据用 -a 账号 -p 密码")

    win.show()
    code = app.exec_()
    panel.stop()
    return code


if __name__ == "__main__":
    sys.exit(main())
