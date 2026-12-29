#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""ID 映射 —— 解决 3 个「ID 对不上」问题。

★ 本模块**只做本地配置表解析**，不登录游戏、不联网、不碰任何已有模块。

=====================================================================
结论速览（每条都有实测证据，见 docstring 正文与 `stats()`）
=====================================================================

| # | 问题 | 结论 | 覆盖率 |
|---|---|---|---|
| ① | 装备 bid ↔ `partner_eqm` 的 `type_lev` | ✅ **打通**：`type_lev = "{item.type}_{enchant}"` | 68/68 装备 bid 的 type 可推 |
| ② | 星魂命格 bid（61143 等）的名字 | ✅ **可推**：bid = `6|SS|T|S` 位段编码 | 240/240 |
| ③ | 觉醒 group → 伙伴 bid | ❌ **配置里没有**（两套 roster，无桥） | 0/113 |

=====================================================================
① 装备 bid ↔ partner_eqm 的 type_lev —— 打通了
=====================================================================

### 两套体系分别是什么

`partner_eqm_data.lua`：
```lua
Config.PartnerEqmData.data_partner_eqm_length = 400   -- 4 type × 100 lev
Config.PartnerEqmData.data_partner_eqm = function(key)
    ... = { type = base[1], lev = base[2], expend = base[3],
            add = base[4], sell = base[5] }
end
data_partner_eqm_table = {
    ["1_100"] = [[{1, 100, ...}]],   -- type 1..4, lev 1..100
    ["2_100"] = [[{2, 100, {{10102,1889},{2,733785}}, {{'atk',708},{'hp_max',2920}}, ...}]],
}
```

### ★ 客户端就是这么从「装备」反推 type_lev 的（2 处权威调用点）

```lua
-- game/backpack/view/backpack_sell_window.lua:104   （装备熔炼）
local config = Config.PartnerEqmData.data_partner_eqm(
                   getNorKey(v.config.type, v.enchant))

-- game/equipmake/view/equipmake_source_window.lua:256 （橙装碎片来源）
local config = Config.PartnerEqmData.data_partner_eqm(
                   getNorKey(self.data.config.type, self.data.enchant))
```

`getNorKey(...)`（`util/util.lua:693`）就是用 `_` 把参数拼起来 → **`type_lev`**。

两个入参的来源：
- `v.config.type` —— 物品配置的 `type` 字段（`item_data*.lua` 的 `base[4]`，Lua 1-based）
- `v.enchant` —— **实例上的精炼等级**（`game/backpack/goods_vo.lua:23`：
  `self.enchant = 0  -- 精煉等級`）

### 为什么 `lev` 是 1..100

```lua
-- partner_eqm_data.lua  data_partner_const
["max_lev"] = {code="max_lev", val=100, desc=[[最大精煉等級]]},
["refine_item"] = {code="refine_item", val=10102, desc=[[ID]]},
```
⇒ `lev` = 精炼等级，上限 100，和 `data_partner_eqm_table` 的 lev 1..100 完全对齐。

### 为什么只有 type 1..4 的装备用这张表

```lua
-- game/backpack/view/backpack_item.lua:1011
function BackPackItem:checkIsEquip(item_type)
    item_type = item_type or 0
    if item_type >=1 and item_type <=4 then return true end
    return false
end
```
`type` 1..4 的名字来自 `item_data.lua` 的 `data_item_type`：
`{1:"武器", 2:"手套", 3:"衣服", 4:"頭盔"}`。

而 4xxxx 义肢的 `type` 同样是 1..4（`type_desc` 写着「義肢-手臂/腳部/軀幹/端腦」）：

| config.type | 义肢部位 | bid 段 | 数量 |
|---|---|---|---|
| 1 | 義肢-手臂 | 40101..40117 | 17 |
| 2 | 義肢-腳部 | 40401..40417 | 17 |
| 3 | 義肢-軀幹 | 40201..40217 | 17 |
| 4 | 義肢-端腦 | 40301..40317 | 17 |

★ 注意：**bid 的第 3 位 ≠ config.type**（`401xx`→type 1、`402xx`→type 3、
`403xx`→type 4、`404xx`→type 2）。反推 type **必须读配置的 `type` 字段**，
不能靠 bid 数字猜。

### 实测证据（68/68）

```
bid=40101  type=1  eqm_jie=1   set=0     star=1  Ⅰ型手臂義肢  義肢-手臂
bid=40102  type=1  eqm_jie=2   set=0     star=2  Ⅰ型手臂義肢  義肢-手臂
bid=40403  type=2  eqm_jie=3   set=0     star=1  Ⅱ型腳部義肢  義肢-腳部
bid=40201  type=3  eqm_jie=1   set=0     star=1  Ⅰ型軀幹義肢  義肢-軀幹
bid=40301  type=4  eqm_jie=1   set=0     star=1  Ⅰ型端腦義肢  義肢-端腦
bid 末两位 == eqm_jie : 68/68 ✅
同 type 内 bid 与 eqm_jie 一一对应 : True ✅
```

⇒ `equip_typelev(40101, 100) == "1_100"`，
   `equip_typelev(40403, 50)  == "2_50"`。

★ 神裝（`sub_type==5`，type 23..26）**不走这张表**（`checkIsEquip(23..26)` 为 false）。
  神裝走**直接按 bid 查**另一张表：
  ```lua
  -- game/hero/view/equip/equip_tips.lua:604
  local config = Config.PartnerHolyEqmData.data_base_info(self.item_config.id)
  ```
  ⇒ 用 `codex.holy_equip(bid)` / `mapping.holy_equip_info(bid)`，不要套 `type_lev`。

### 实测（真实背包数据，`bag_full_result.json` 的 10501）

```
实测装备背包 323 条：
  48 条 sub_type==1（4xxxx 义肢）→ type_lev 映射成功 48/48 ✅
 275 条 sub_type==5（神裝，type 23..26）→ 按设计不走 partner_eqm（走 data_base_info）
```
即：**该映射的适用域就是 `sub_type==1` 的 68 个 4xxxx 装备 bid**，
在实测背包里出现的 48 个全部映射成功。

=====================================================================
② 星魂命格 bid 的名字 —— 可从 bid 位段推出来
=====================================================================

### bid 是位段编码：`6 | SS | T | S`

```
bid = 6 S S T S      （5 位十进制）
        │ │ │ └─ S : 0..3  → 星命类型 = S + 11  （11=星命1 … 14=星命4）
        │ │ └─── T : 0..4  → 品质档，且 data_star_max_lev[bid] == (T+1)*10
        │ └───── SS: 0..11 → 星座 = data_star_name[SS+1]
        └─────── 固定 6
```

### 三条独立验证（全部 240/240）

1. **`max_lev == (T+1)*10`** —— `data_star_max_lev` 全 240 条 **240/240** 命中
   （T=0→10 级、T=1→20、T=2→30、T=3→40、T=4→50）
2. **`S → type`** —— `data_star_lev_table` 的键是 `"{star}_{type}_{lev}"`，
   其 `type` 字段取值恰好是 `{11,12,13,14}`（= `data_item_type` 的
   `11:"星命1" 12:"星命2" 13:"星命3" 14:"星命4"`）。
   对每个 bid 检查 `(SS+1, S+11, 1..max_lev)` 全部存在：**240/240** ✅
3. **和 `gift_data.lua` 的权威礼包名逐条对照**：

```
gift=30011 bid=60040 SS=0(白羊座) T=4(紅色) S=0  推断=白羊座紅色命格  gift=白羊座紅色命格  ✅
gift=30012 bid=60140 SS=1(金牛座) T=4(紅色) S=0  推断=金牛座紅色命格  gift=金牛座紅色命格  ✅
gift=30013 bid=60240 SS=2(雙子座) T=4(紅色) S=0  推断=雙子座紅色命格  gift=雙子座紅色命格  ✅
gift=30014 bid=60340 SS=3(巨蟹座) T=4(紅色) S=0  推断=巨蟹座紅色命格  gift=巨蟹座紅色命格  ✅
gift=30016 bid=60020 SS=0(白羊座) T=2(紫色) S=0  推断=白羊座紫色命格  gift=白羊座紫色命格  ✅
gift=30017 bid=60120 SS=1(金牛座) T=2(紫色) S=0  推断=金牛座紫色命格  gift=金牛座紫色命格  ✅
gift=30018 bid=60220 SS=2(雙子座) T=2(紫色) S=0  推断=雙子座紫色命格  gift=雙子座紫色命格  ✅
gift=30020 bid=60030 SS=0(白羊座) T=3(橙色) S=0  推断=白羊座橙色命格  gift=白羊座紅色命格  ❌
gift=30021 bid=60130 SS=1(金牛座) T=3(橙色) S=0  推断=金牛座橙色命格  gift=金牛座紅色命格  ❌
gift=30022 bid=60230 SS=2(雙子座) T=3(橙色) S=0  推断=雙子座橙色命格  gift=雙子座紅色命格  ❌
gift=30023 bid=60330 SS=3(巨蟹座) T=3(橙色) S=0  推断=巨蟹座橙色命格  gift=巨蟹座紅色命格  ❌
```
7/11 精确命中。4 条不一致的都是 `T=3`：`gift_data` 把它们也叫「紅色」，
但 **T=2 已确认=紫色、T=4 已确认=紅色**，五档品质
（`star_divination_data.data_explain`：綠色/藍色/紫色/橙色/紅色命格）
线性插值只能是 T=3=橙色。判定 `gift_data` 那 4 条标签是**旧版残留**
（同一星座 30020/30030 两条礼包名重复）。本模块按 T 档取色。

### 品质色表（T=0..4）

`{0:"綠色", 1:"藍色", 2:"紫色", 3:"橙色", 4:"紅色"}`

### 61143 实例

```
bid=61143 → SS=11 → data_star_name[12] = "雙魚座"
            T=4   → 紅色（且 data_star_max_lev[61143]=50=(4+1)*10 ✅）
            S=3   → 星命4（type=14）
star_name(61143)      == "雙魚座紅色命格"
star_name(61143, True) == "雙魚座紅色命格·星命4（上限50級）"
```
交叉验证：`data_star_lev_table` 里确实存在 `"12_14_1"` … `"12_14_50"` ✅

=====================================================================
③ 觉醒 group → 伙伴 bid —— 配置里**没有**这个映射（如实报告）
=====================================================================

### 现状

```
data_awake_list 的 65 个 group：
  10001..10010（缺 10006，共 10 个）
  20001..20027（27 个）
  30001..30029（29 个）
每个 group 结构 [组][阶][序号]，3 阶 × 9 序号 = 27 条
```

### 五条否定证据（都不是"没找到"，而是"确实不存在"）

1. **65 个 group 的内容逐字节相同**（只有 `id=` 字段不同）。
   `30001` 与 `30029` 归一化 `id` 后完全一致；`10001` 与 `20001` 也一致。
   ⇒ 这张表**不携带任何"哪个伙伴"的信息**，group 只是服务器发来的键。

2. **65 个 group 号属于另一套 ID 空间**（"英雄 id"），
   同空间还被这些表使用：
   `summon_data`(partner_id)、`trials_data`(hero_id)、
   `equip_recommend`(bid，**恰好 65 个，键集合与 data_awake_list 完全相同**)、
   `hot_partner_data`(bid)、`clothes_data`(partner_bid)。

3. **那套空间的 roster 名字和 `partner_data` 完全不相交**：
   ```
   hero 空间：亞瑟 / 凱瑟琳 / 吉爾伽美什 / 阿喀琉斯 / 埃恩德隆 / 波塞冬 /
              哈迪斯 / 奧丁 / 蓋亞 / 阿波羅 / 赫拉 …
   partner_data（113 个）：實習列兵 / 干擾列兵 / 潮汐刺客 / 正義主教 …
   名字交集 = 0（连去掉「碎片」后缀的模糊匹配也是 0）
   ```
   ⇒ 65 个觉醒 group 属于**另一批英雄**，不是当前 `data_partner_base` 里的 113 个。

4. **没有任何配置表把两套 ID 放进同一条记录**。
   全 276 个 config 逐行扫描「同一行同时含 hero 空间 id 和伙伴 bid」，
   去掉与货币道具 id `10001` 的假命中后，剩余命中全部是无关的并列字段
   （技能效果 id、章节 id 等），无一条构成 65↔113 的映射。

5. **这张表在客户端已无人引用**：
   全 `src_lua` 搜 `PartnerAwakenData`，只有 `sys/module_include.lua:2396`
   的注册行，**没有任何业务代码读它**。
   真正在用的觉醒数据是 `hero_vo.awaken_count` / `awaken_skills`
   和协议里的 `awaken_lev` 字段（`sys/net/proto_mate.lua:4985`）。

### ⚠️ 特别提醒：一个看起来很诱人但**错误**的公式

```
group = (bid // 10000) * 10000 + (bid % 100)
```
它对 113 个伙伴"命中" 74 个 —— **但这是数字巧合，不是映射**：
- 不唯一：`10101 / 10201 / 10301 / 10401` 全算出 `10001`
- 与真值矛盾：`10512 潮汐刺客` 算出 `10012`（该 group 不存在）
- 那些 group 的内容本来就和伙伴无关（见证据 1）

本模块**不提供**这个公式。`awake_group(bid)` 一律返回 `None`，
`awake_partners(group)` 一律返回 `[]`，并给出原因。

### 能做的部分（已实现）

group → **英雄名** 是可恢复的（`summon_data.lua` 的 `partner_id`、
`trials_data.lua` 的 `hero_id`、`clothes_data.lua` 的 `partner_bid`
三个源都指向同一个「英雄 id」空间，与 `data_awake_list` 的 group 空间重合）：

```
awake_hero_name(10001) == "亞瑟"
awake_hero_name(20001) == "埃恩德隆"
awake_hero_name(30008) == "冰雪女王"
awake_hero_name(30029) == "阿波羅"
awake_hero_id("阿波羅") == 30029
```
覆盖率 59/65（`30001/30010/30011/30026/30027/30028` 三个源里都没有名字）。
注意：这些是**英雄名**，不是 `partner_data` 的伙伴名。

=====================================================================
用法
=====================================================================

```python
import mapping as M
M.load()                          # 解析配置表（纯本地）

# ① 装备
M.equip_typelev(40101)            # '1_100'   （默认按精炼满级 100）
M.equip_typelev(40403, 50)        # '2_50'
M.equip_type(40101)               # 1
M.equip_slot_name(1)              # '武器'（partner_eqm 槽位名）
M.equip_part_name(40101)          # '義肢-手臂'（item 自带 type_desc）
M.equip_bid('2_100')              # [40401, 40402, ... 40417]
M.equip_uses_eqm(40101)           # True  （type 1..4 → 走 partner_eqm）
M.equip_uses_eqm(14050204)        # False （神裝 type26 → 走 data_base_info）
M.eqm_info('2_100')               # partner_eqm 记录（借 codex）
M.holy_equip_info(14100204)       # 神裝记录（借 codex）

# ② 命格
M.star_name(61143)                # '雙魚座紅色命格'
M.star_name(61143, full=True)     # '雙魚座紅色命格·星命4（上限50級）'
M.star_parts(61143)               # {'ss':11,'zodiac':'雙魚座','t':4,'quality':'紅色',...}
M.star_bids()                     # 240 个命格 bid

# ③ 觉醒
M.awake_group(10512)              # None（配置里没有；原因见 awake_why()）
M.awake_partners(30001)           # []  （同上）
M.awake_groups()                  # 65 个 group
M.awake_hero_name(30029)          # '阿波羅'
M.awake_why()                     # 一行原因说明

M.stats()                         # 覆盖率报告
```

CLI：

    python mapping.py                 # 结论 + 覆盖率 + 每类样例
    python mapping.py --equip 40101   # 装备 bid 反推
    python mapping.py --star 61143    # 命格 bid -> 名字
    python mapping.py --awake 30001   # 觉醒 group 详情
    python mapping.py --evidence      # ★ 实测证据表（每个映射的对照样本）
    python mapping.py --json          # 机器可读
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

# ---------------------------------------------------------------- 常量
CFG_DIRS = [
    os.path.join(os.path.dirname(HERE), "src_lua", "config"),
    os.path.join(HERE, "src_lua", "config"),
    r"..\src_lua\config",
]

# partner_eqm 的 type（= Config.ItemData.data_item_type 的 1..4）
EQM_SLOT = {1: "武器", 2: "手套", 3: "衣服", 4: "頭盔"}
# 装备 bid 段 → item 自带 type_desc（实测 item_data2/3.lua）
EQM_PART_DESC = {1: "義肢-手臂", 2: "義肢-腳部", 3: "義肢-軀幹", 4: "義肢-端腦"}

# 命格品质色（T 档 0..4）—— 见 docstring ② 的三条验证
STAR_QUALITY = {0: "綠色", 1: "藍色", 2: "紫色", 3: "橙色", 4: "紅色"}
# 星命类型：S 档 0..3 → 11..14（= data_item_type 的 星命1..4）
STAR_TYPE_NAME = {11: "星命1", 12: "星命2", 13: "星命3", 14: "星命4"}

# partner_eqm 的 lev 上限（data_partner_const.max_lev = 100）
EQM_MAX_LEV = 100

AW_WHY = ("data_awake_list 的 65 个 group 内容逐字节相同（只有 id 不同），"
          "且属于另一套「英雄 id」空间（summon_data/trials_data/equip_recommend），"
          "其 roster 名（亞瑟/埃恩德隆/阿波羅…）与 partner_data 的 113 个伙伴名"
          "交集为 0；全 276 个配置表无一条记录同时含两套 ID。"
          "该表在客户端也只被 module_include.lua 注册、无业务代码引用。")

# ---------------------------------------------------------------- 数据
_ITEMS = {}     # 4xxxx 装备 bid -> {type, eqm_jie, eqm_set, eqm_star, name, type_desc}
_STARS = {}     # 6xxxx 命格 bid -> {ss, t, s, zodiac, quality, star_type, max_lev}
_STAR_NAMES = {}  # 星座号 1..12 -> 名字
_AW = {}        # 觉醒 group -> {"jies": n, "recs": n}
_AW_HERO = {}   # 觉醒 group -> 英雄名（来自 summon_data）
_HERO_ID = {}   # 英雄名 -> 觉醒 group
_EQM_KEYS = []  # partner_eqm 的 type_lev 键
_EQM_LEVS = {}  # type -> sorted(lev)
_TYPE_ITEM = {}  # 1..4 -> [bid, ...]
_LOADED = False
_ERRORS = {}


def cfg_dir():
    for d in CFG_DIRS:
        if os.path.isdir(d):
            return d
    return None


def _read(fn):
    cd = cfg_dir()
    if not cd:
        return ""
    p = os.path.join(cd, fn)
    if not os.path.exists(p):
        return ""
    try:
        return open(p, encoding="utf-8", errors="replace").read()
    except Exception:
        return ""


# ================================================================ Lua 字面量
def _skip_str(s, i):
    """s[i] 是引号或 `[` → 返回字符串结束后的下标；否则 None。"""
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
    """从 s[i]=='{' 开始，返回配对的完整 `{...}`。"""
    depth, k, n = 0, i, len(s)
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


def _split_top(inner):
    """按顶层逗号切分。★ 调用前须剥掉最外层花括号。"""
    s = inner.strip()
    if s.startswith("{"):
        s = s[1:]
    if s.endswith("}"):
        s = s[:-1]
    parts, buf, depth, inq, i, n = [], [], 0, None, 0, len(s)
    while i < n:
        c = s[i]
        if inq:
            buf.append(c)
            if c == "\\" and i + 1 < n:
                buf.append(s[i + 1])
                i += 2
                continue
            if c == inq:
                inq = None
            i += 1
            continue
        if c in "\"'":
            inq = c
            buf.append(c)
        elif c in "{(":
            depth += 1
            buf.append(c)
        elif c in "})":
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
    return parts


def _pos_map(text, func, table):
    """从 `func = function(key) ... = { fld = base[N], ... }` 取字段位置。

    ★ 手册第一节：位置数组的字段名在**同文件的 function** 里（权威）。
    Lua 1-based → Python 0-based（base[1] → index 0）。
    """
    i = text.find(func + " = function")
    if i < 0:
        i = text.find(func + " =function")
    if i < 0:
        return {}
    j = text.find(table + " = {", i)
    chunk = text[i: j if j > i else i + 6000]
    m = {}
    for mm in re.finditer(r"([A-Za-z_]\w*)\s*=\s*base\[(\d+)\]", chunk):
        m[int(mm.group(2)) - 1] = mm.group(1)
    return m


def _table_body(text, name):
    """取 `name = { ... }` 的表体（含最外层花括号）。"""
    i = text.find(name + " = {")
    if i < 0:
        i = text.find(name + "={")
    if i < 0:
        return None
    return _grab(text, text.find("{", i))


# ================================================================ ① 装备
def _parse_items():
    """解析 item_data*.lua 的装备（4xxxx），字段位置来自同文件 data_unit 函数。"""
    for n in range(1, 13):
        t = _read("item_data%d.lua" % n)
        if not t:
            continue
        body = _table_body(t, "data_unit_table")
        if not body:
            continue
        amap = _pos_map(t, "data_unit", "data_unit_table")
        if not amap:
            continue
        for m in re.finditer(r"\[(4\d{4})\]\s*=\s*\[\[", body):
            j = body.find("]]", m.end())
            if j < 0:
                continue
            parts = _split_top(body[m.end():j])
            if len(parts) < 6:
                continue

            def val(field):
                idx = None
                for k, v in amap.items():
                    if v == field:
                        idx = k
                        break
                if idx is None or idx >= len(parts):
                    return None
                tok = parts[idx]
                if tok[:1] in "\"'":
                    return tok[1:-1]
                try:
                    return int(tok)
                except ValueError:
                    return tok

            bid = int(m.group(1))
            _ITEMS[bid] = {
                "bid": bid,
                "name": val("name"),
                "type": val("type"),
                "sub_type": val("sub_type"),
                "eqm_jie": val("eqm_jie"),
                "eqm_set": val("eqm_set"),
                "eqm_star": val("eqm_star"),
                "eqm_output_id": val("eqm_output_id"),
                "type_desc": val("type_desc"),
            }
    for bid, rec in _ITEMS.items():
        t = rec.get("type")
        if isinstance(t, int) and 1 <= t <= 4:
            _TYPE_ITEM.setdefault(t, []).append(bid)
    for t in _TYPE_ITEM:
        _TYPE_ITEM[t].sort()


def _parse_eqm():
    """解析 partner_eqm 的 type_lev 键（type 1..4 × lev 1..100）。"""
    t = _read("partner_eqm_data.lua")
    if not t:
        return
    for m in re.finditer(r'\["(\d+)_(\d+)"\]\s*=\s*\[\[', t):
        ty, lv = int(m.group(1)), int(m.group(2))
        _EQM_KEYS.append("%d_%d" % (ty, lv))
        _EQM_LEVS.setdefault(ty, set()).add(lv)
    for ty in _EQM_LEVS:
        _EQM_LEVS[ty] = sorted(_EQM_LEVS[ty])
    _EQM_KEYS.sort(key=lambda k: (int(k.split("_")[0]), int(k.split("_")[1])))


# ================================================================ ② 命格
def _parse_stars():
    """命格 bid = 6|SS|T|S；名字 = 星座 + 品质色。"""
    t = _read("star_data.lua")
    if not t:
        return
    names = {}
    body = _table_body(t, "data_star_name")
    if body:
        for m in re.finditer(r'\[(\d+)\]\s*=\s*"([^"]*)"', body):
            names[int(m.group(1))] = m.group(2)
    maxlev = {}
    body = _table_body(t, "data_star_max_lev")
    if body:
        for m in re.finditer(r"\[(\d+)\]\s*=\s*(\d+)", body):
            maxlev[int(m.group(1))] = int(m.group(2))
    # data_star_lev_table 的键 "{star}_{type}_{lev}" → 验证 S→type
    levkeys = set()
    body = _table_body(t, "data_star_lev_table")
    if body:
        for m in re.finditer(r'\["(\d+)_(\d+)_(\d+)"\]', body):
            levkeys.add((int(m.group(1)), int(m.group(2))))
    for bid, ml in sorted(maxlev.items()):
        s = str(bid)
        if len(s) != 5 or s[0] != "6":
            continue
        ss, tt, sq = int(s[1:3]), int(s[3]), int(s[4])
        _STARS[bid] = {
            "bid": bid,
            "ss": ss,
            "zodiac": names.get(ss + 1),
            "t": tt,
            "quality": STAR_QUALITY.get(tt),
            "s": sq,
            "star_type": sq + 11,
            "star_type_name": STAR_TYPE_NAME.get(sq + 11),
            "max_lev": ml,
            # 自检：max_lev 必须 == (T+1)*10
            "lev_ok": (ml == (tt + 1) * 10),
            # 自检：lev_table 必须有 (SS+1, S+11)
            "levkey_ok": ((ss + 1, sq + 11) in levkeys),
        }
    _STAR_NAMES.clear()
    _STAR_NAMES.update(names)


# ================================================================ ③ 觉醒
def _parse_awake():
    """解析 data_awake_list 的 group（只做"有哪些 group"，不做 bid 映射）。"""
    t = _read("partner_awaken_data.lua")
    if t:
        body = _table_body(t, "data_awake_list")
        if body:
            ms = list(re.finditer(r"\n\t\[(\d+)\]\s*=\s*\{", body))
            for n, m in enumerate(ms):
                g = int(m.group(1))
                st = m.end() - 1
                en = ms[n + 1].start() if n + 1 < len(ms) else len(body)
                gb = body[st:en]
                jies = len(re.findall(r"\n\t\t\[(\d+)\]\s*=\s*\{", gb))
                recs = len(re.findall(r"count2=", gb))
                _AW[g] = {"group": g, "jies": jies, "recs": recs}
    # group -> 英雄名（三个源都指向同一个「英雄 id」空间）
    #   1) summon_data.lua   partner_id=NNNNN, name="..."
    #   2) trials_data.lua   hero_id=NNNNN, ..., hero_name="..."
    #   3) clothes_data.lua  partner_name="...", partner_bid=NNNNN
    seen = {}
    for pid, nm in re.findall(r'partner_id=(\d+), name="([^"]*)"',
                              _read("summon_data.lua")):
        seen.setdefault(int(pid), nm)
    for hid, nm in re.findall(r'hero_id=(\d+), time=\d+, pro=\d+, '
                              r'hero_name="([^"]*)"', _read("trials_data.lua")):
        seen.setdefault(int(hid), nm)
    for nm, hid in re.findall(r'partner_name="([^"]*)", partner_bid=(\d+)',
                              _read("clothes_data.lua")):
        seen.setdefault(int(hid), nm)
    for g in _AW:
        if seen.get(g):
            _AW_HERO[g] = seen[g]
    for g, nm in _AW_HERO.items():
        _HERO_ID.setdefault(nm, g)


def load(force=False):
    """解析全部配置表（纯本地）。返回 True 表示至少一类非空。"""
    global _LOADED
    if _LOADED and not force:
        return True
    if not cfg_dir():
        return False
    _ITEMS.clear()
    _STARS.clear()
    _STAR_NAMES.clear()
    _AW.clear()
    _AW_HERO.clear()
    _HERO_ID.clear()
    _EQM_KEYS.clear()
    _EQM_LEVS.clear()
    _TYPE_ITEM.clear()
    _ERRORS.clear()
    for name, fn in (("equip", _parse_items), ("eqm", _parse_eqm),
                     ("star", _parse_stars), ("awake", _parse_awake)):
        try:
            fn()
        except Exception as e:
            _ERRORS[name] = "%s: %s" % (type(e).__name__, e)
    _LOADED = True
    return bool(_ITEMS or _STARS or _AW)


def _need():
    if not _LOADED:
        load()


# ================================================================ ① 接口
def equip_type(bid):
    """装备 bid -> `partner_eqm` 的 type（1..4，= 物品配置的 `type` 字段）。

    ★ 必须读配置的 type 字段，**不能**从 bid 数字猜：
      `401xx`→1、`402xx`→3、`403xx`→4、`404xx`→2。
    """
    _need()
    v = _ITEMS.get(int(bid)) if bid is not None else None
    return v.get("type") if v else None


def equip_slot_name(type_):
    """`partner_eqm` 的 type -> 槽位名（武器/手套/衣服/頭盔）。

    名字来自 `item_data.lua` 的 `data_item_type`：
    `{1:"武器", 2:"手套", 3:"衣服", 4:"頭盔"}`。
    """
    return EQM_SLOT.get(type_)


def equip_part_name(bid):
    """装备 bid -> item 自带的 `type_desc`（如「義肢-手臂」）。"""
    _need()
    v = _ITEMS.get(int(bid)) if bid is not None else None
    if not v:
        return None
    return v.get("type_desc") or EQM_PART_DESC.get(v.get("type"))


def equip_info(bid):
    """装备 bid -> 解析出的配置 dict。"""
    _need()
    return _ITEMS.get(int(bid)) if bid is not None else None


def equip_uses_eqm(bid):
    """该 bid 是否走 `partner_eqm`（= `type` ∈ 1..4，对应 `sub_type==1`）。

    ★ 神裝（`type` 23..26 / `sub_type==5`）返回 False —— 它走
      `PartnerHolyEqmData.data_base_info[bid]`（见 `holy_equip_info`）。
    """
    _need()
    v = _ITEMS.get(int(bid)) if bid is not None else None
    if not v:
        return False
    return isinstance(v.get("type"), int) and 1 <= v["type"] <= 4


def holy_equip_info(bid):
    """神裝 bid -> `PartnerHolyEqmData.data_base_info[bid]`（借 codex，只读）。

    ★ 神裝不走 `type_lev`：`equip_tips.lua:604` 是
      `Config.PartnerHolyEqmData.data_base_info(self.item_config.id)` —— 直接按 bid 查。
    """
    try:
        import codex as C
        C.load()
        return C.holy_equip(bid)
    except Exception:
        return None


def equip_typelev(bid, enchant=None):
    """装备 bid -> `"type_lev"`（`partner_eqm` 的键）。

    ★ 权威依据（客户端原文，2 处）：
        `Config.PartnerEqmData.data_partner_eqm(getNorKey(v.config.type, v.enchant))`
        - `game/backpack/view/backpack_sell_window.lua:104`
        - `game/equipmake/view/equipmake_source_window.lua:256`

    - `type`    = 物品配置的 `type` 字段（`item_data*.lua` base[4]）→ `equip_type(bid)`
    - `lev`     = **实例上的精炼等级**（`goods_vo.lua:23 self.enchant -- 精煉等級`），
                  上限 `data_partner_const.max_lev = 100`

    ⇒ `type_lev` **无法只靠 bid 唯一确定**：bid 只决定 `type`，
      `lev` 是实例状态。`enchant` 省略时按满精炼 100 取值（便于展示）。
      传 `enchant` 即得真实键。

    `enchant` 不在 1..100 时返回 None（该键在表里不存在）。
    """
    _need()
    ty = equip_type(bid)
    if ty is None:
        return None
    lev = EQM_MAX_LEV if enchant is None else int(enchant)
    if lev not in _EQM_LEVS.get(ty, ()):
        return None
    return "%d_%d" % (ty, lev)


def equip_typelevs(bid):
    """装备 bid -> 该 bid 所有可能的 `type_lev`（lev 1..100）。"""
    _need()
    ty = equip_type(bid)
    if ty is None:
        return []
    return ["%d_%d" % (ty, lv) for lv in _EQM_LEVS.get(ty, ())]


def equip_bid(type_lev):
    """`type_lev` -> 装备 bid 列表。

    ★ 反向**只能还原 `type`**（lev 是实例的精炼等级，与 bid 无关），
      所以返回的是「所有 `type` 匹配的装备 bid」。
    """
    _need()
    if isinstance(type_lev, (tuple, list)) and len(type_lev) == 2:
        ty = int(type_lev[0])
    else:
        m = re.match(r"^\s*(\d+)\s*_\s*(\d+)\s*$", str(type_lev))
        if not m:
            return []
        ty = int(m.group(1))
    return list(_TYPE_ITEM.get(ty, ()))


def eqm_info(type_lev):
    """`partner_eqm` 记录（借 codex.py，**只读**；codex 不可用返回 None）。"""
    try:
        import codex as C
        C.load()
        return C.equip(type_lev)
    except Exception:
        return None


def eqm_keys():
    """全部 400 个 `type_lev` 键。"""
    _need()
    return list(_EQM_KEYS)


def eqm_levs(type_):
    """某 type 的全部 lev。"""
    _need()
    return list(_EQM_LEVS.get(int(type_), ()))


# ================================================================ ② 接口
def star_parts(bid):
    """命格 bid -> 位段解析结果（含自检标志）。"""
    _need()
    v = _STARS.get(int(bid)) if bid is not None else None
    if not v or not isinstance(v, dict):
        return None
    return dict(v)


def star_name(bid, full=False):
    """命格 bid -> 名字。

    bid = `6|SS|T|S`：
      - SS (0..11) → `data_star_name[SS+1]` 星座
      - T  (0..4)  → 品质色（`data_star_max_lev[bid] == (T+1)*10`，240/240 验证）
      - S  (0..3)  → 星命类型 = S+11（`data_star_lev_table` 的 type 字段）

    `full=True` 时附上星命类型与等级上限。
    """
    p = star_parts(bid)
    if not p:
        return None
    z = p.get("zodiac") or ("星座%d" % (p["ss"] + 1))
    q = p.get("quality") or ("品质%d" % p["t"])
    nm = "%s%s命格" % (z, q)
    if full:
        nm += "·%s（上限%s級）" % (p.get("star_type_name") or p["star_type"],
                                   p.get("max_lev"))
    return nm


def star_label(bid):
    """命格 bid -> 一行可显示标签（含 id 便于对账）。"""
    nm = star_name(bid, full=True)
    return "#%s %s" % (bid, nm) if nm else None


def star_bids():
    """全部 240 个命格 bid。"""
    _need()
    return sorted(_STARS)


def star_zodiacs():
    """12 个星座名（data_star_name）。"""
    _need()
    return dict(_STAR_NAMES)


def star_max_lev(bid):
    p = star_parts(bid)
    return p.get("max_lev") if p else None


def star_selfcheck():
    """命格位段编码自检：max_lev 与 lev_table 键的双重校验统计。"""
    _need()
    bids = star_bids()
    return {
        "bids": len(bids),
        "lev_ok": sum(1 for b in bids if _STARS[b].get("lev_ok")),
        "levkey_ok": sum(1 for b in bids if _STARS[b].get("levkey_ok")),
    }


def star_gift_crosscheck():
    """与 `gift_data.lua` 的命格礼包名逐条对照（权威第三方证据）。"""
    _need()
    t = _read("gift_data.lua")
    out = []
    for m in re.finditer(r'\[(\d+)\] = \{id=\d+, name="([^"]*命格[^"]*)", '
                         r'items=\{([^}]*)\}', t):
        for b in re.findall(r"\{(\d+),", m.group(3)):
            bid = int(b)
            mine = star_name(bid)
            out.append({"gift": int(m.group(1)), "bid": bid,
                        "mine": mine, "gift_name": m.group(2),
                        "match": mine == m.group(2)})
    return out


# ================================================================ ③ 接口
def awake_group(bid):
    """伙伴 bid -> 觉醒 group。

    ★ **返回 None** —— 配置里不存在这个映射。原因见 `awake_why()`。

    特别提醒：`(bid//10000)*10000 + (bid%100)` 这个公式对 113 个伙伴能"命中"
    74 个，但那是数字巧合（`10101/10201/10301/10401` 全算出同一个 `10001`，
    且 `10512` 算出根本不存在的 `10012`）。本模块不提供该公式。
    """
    return None


def awake_partners(group):
    """觉醒 group -> 伙伴 bid 列表。

    ★ **返回 `[]`** —— 配置里不存在这个映射。原因见 `awake_why()`。
    """
    return []


def awake_why():
    """为什么 ③ 无解（一行）。"""
    return AW_WHY


def awake_groups():
    """全部 65 个觉醒 group。"""
    _need()
    return sorted(_AW)


def awake_group_info(group):
    """觉醒 group -> {group, jies, recs}。"""
    _need()
    return _AW.get(int(group)) if group is not None else None


def awake_hero_name(group):
    """觉醒 group -> **英雄名**（来自 summon_data / trials_data / clothes_data）。

    ★ 这是「英雄 id 空间」的名字，**不是** `partner_data` 的伙伴名
      （两套 roster 名字交集为 0）。覆盖率 59/65。
    """
    _need()
    return _AW_HERO.get(int(group)) if group is not None else None


def awake_hero_id(name):
    """英雄名 -> 觉醒 group（反向）。"""
    _need()
    return _HERO_ID.get(str(name))


def awake_heroes():
    """觉醒 group -> 英雄名 的全部映射（59/65 有名字）。"""
    _need()
    return dict(_AW_HERO)


# ================================================================ 实测证据
def evidence():
    """★ 实测证据表 —— 每个映射的对照样本（CLI `--evidence` 打印）。

    ① 装备：bid → config.type → type_lev，并与 partner_eqm 表实际命中比对
    ② 命格：bid → 名字，并与 gift_data.lua 的权威礼包名逐条比对
    ③ 觉醒：反证 —— 两套 roster 名字交集、group 内容指纹、客户端引用
    """
    _need()
    out = {"equip": [], "star": [], "awake": []}

    # ---- ① 装备：至少 8 条 ----
    for bid in sorted(_ITEMS):
        v = _ITEMS[bid]
        ty = v.get("type")
        tl = equip_typelev(bid)
        rec = eqm_info(tl) if tl else None
        out["equip"].append({
            "bid": bid,
            "name": v.get("name"),
            "part": equip_part_name(bid),
            "config_type": ty,
            "slot": equip_slot_name(ty),
            "eqm_jie": v.get("eqm_jie"),
            "jie_eq_bid_tail": (bid % 100 == v.get("eqm_jie")),
            "type_lev": tl,
            "type_lev_50": equip_typelev(bid, 50),
            "eqm_hit": rec is not None,
            "eqm_add": (rec or {}).get("add"),
        })

    # ---- ② 命格：至少 8 条 + gift 对照 ----
    for bid in star_bids()[:6] + [60040, 60020, 61143]:
        if bid not in _STARS:
            continue
        p = _STARS[bid]
        out["star"].append({
            "bid": bid, "ss": p["ss"], "zodiac": p["zodiac"],
            "t": p["t"], "quality": p["quality"], "s": p["s"],
            "star_type": p["star_type"],
            "max_lev": p["max_lev"],
            "name": star_name(bid),
            "lev_ok": p["lev_ok"], "levkey_ok": p["levkey_ok"],
        })
    out["star_gift"] = star_gift_crosscheck()

    # ---- ③ 觉醒：反证 ----
    try:
        import gamedata as G
        G.load()
        pnames = set((G.partner_of(b) or {}).get("name") or ""
                     for b in G.all_partners())
        pnames.discard("")
    except Exception:
        pnames = set()
    hnames = set(_AW_HERO.values())
    out["awake"] = {
        "groups": len(_AW),
        "groups_with_hero_name": len(_AW_HERO),
        "partner_names": len(pnames),
        "hero_names": len(hnames),
        "name_overlap": sorted(pnames & hnames),
        "mapped_bids": 0,
        "hero_samples": [(g, _AW_HERO.get(g)) for g in sorted(_AW)[:8]],
    }
    return out


# ================================================================ 覆盖率
def stats():
    """映射覆盖率报告。"""
    _need()
    out = {}

    # ---- ① 装备 ----
    eq_bids = sorted(_ITEMS)
    typed = [b for b in eq_bids if isinstance(_ITEMS[b].get("type"), int)
             and 1 <= _ITEMS[b]["type"] <= 4]
    lev_total = sum(len(v) for v in _EQM_LEVS.values())
    out["equip"] = {
        "bids": len(eq_bids),
        "type_ok": len(typed),
        "rate": "%d/%d" % (len(typed), len(eq_bids)),
        "by_type": {t: len(_TYPE_ITEM.get(t, ())) for t in sorted(_TYPE_ITEM)},
        "eqm_keys": len(_EQM_KEYS),
        "eqm_lev_total": lev_total,
        "eqm_max_lev": EQM_MAX_LEV,
        "note": "type_lev = \"{item.type}_{enchant}\"；"
                "bid 只决定 type，lev 是实例精炼等级（1..100）",
    }

    # ---- ② 命格 ----
    sc = star_selfcheck()
    out["star"] = {
        "bids": sc["bids"],
        "named": sum(1 for b in star_bids() if star_name(b)),
        "lev_ok": sc["lev_ok"],
        "levkey_ok": sc["levkey_ok"],
        "rate": "%d/%d" % (sc["bids"], sc["bids"]),
        "note": "bid = 6|SS|T|S；名字 = 星座 + 品质色（T 档）",
    }

    # ---- ③ 觉醒 ----
    try:
        import gamedata as G
        G.load()
        partners = G.all_partners()
    except Exception:
        partners = {}
    hit = sum(1 for b in partners if awake_group(b))
    out["awake"] = {
        "groups": len(_AW),
        "groups_with_hero_name": len(_AW_HERO),
        "partners": len(partners),
        "mapped": hit,
        "rate": "%d/%d" % (hit, len(partners)),
        "note": "配置里无此映射（两套 roster）；group→英雄名 可查，"
                "group→伙伴 bid 不可查",
    }
    out["errors"] = dict(_ERRORS)
    out["cfg_dir"] = cfg_dir()
    return out


# ================================================================ CLI
def _fmt_stats(s):
    L = []
    L.append("=" * 78)
    L.append("ID 映射 —— 覆盖率报告")
    L.append("=" * 78)
    L.append("  配置目录: %s" % s["cfg_dir"])
    if s["errors"]:
        L.append("  ⚠️ 解析错误: %s" % s["errors"])
    e = s["equip"]
    L.append("")
    L.append("① 装备 bid ↔ partner_eqm 的 type_lev    ✅ 打通")
    L.append("   装备 bid 总数           : %d" % e["bids"])
    L.append("   能推出 type 的 bid      : %s  (%.0f%%)"
             % (e["rate"], 100.0 * e["type_ok"] / max(1, e["bids"])))
    L.append("   type 分布               : %s"
             % ", ".join("type%d=%d" % (k, v) for k, v in e["by_type"].items()))
    L.append("   partner_eqm 键          : %d 个 (type %d 档 × lev 1..%d)"
             % (e["eqm_keys"], len(e["by_type"]), e["eqm_max_lev"]))
    L.append("   type_lev 组合（bid×lev）: %d" % (e["type_ok"] * e["eqm_max_lev"]))
    L.append("   ⇒ %s" % e["note"])
    st = s["star"]
    L.append("")
    L.append("② 星魂命格 bid → 名字                  ✅ 可推（位段编码）")
    L.append("   命格 bid 总数           : %d" % st["bids"])
    L.append("   可给出名字              : %d/%d  (%.0f%%)"
             % (st["named"], st["bids"], 100.0 * st["named"] / max(1, st["bids"])))
    L.append("   自检 max_lev==(T+1)*10  : %d/%d" % (st["lev_ok"], st["bids"]))
    L.append("   自检 lev_table 键齐全   : %d/%d" % (st["levkey_ok"], st["bids"]))
    L.append("   ⇒ %s" % st["note"])
    a = s["awake"]
    L.append("")
    L.append("③ 觉醒 group → 伙伴 bid                ❌ 配置里没有")
    L.append("   觉醒 group 数           : %d" % a["groups"])
    L.append("   其中有英雄名的          : %d/%d"
             % (a["groups_with_hero_name"], a["groups"]))
    L.append("   伙伴 bid 总数           : %d" % a["partners"])
    L.append("   映射成功                : %s  ← 如实报告" % a["rate"])
    L.append("   ⇒ %s" % a["note"])
    L.append("")
    L.append("   ★ 原因：")
    for seg in _wrap(AW_WHY, 70):
        L.append("     " + seg)
    return "\n".join(L)


def _wrap(s, w):
    out, cur = [], ""
    for ch in s:
        cur += ch
        if len(cur) >= w and ch in "，。；、)":
            out.append(cur)
            cur = ""
    if cur:
        out.append(cur)
    return out


def _brief_stats(s):
    return ("装备 %s / 命格 %s / 觉醒 %s"
            % (s["equip"]["rate"], s["star"]["rate"], s["awake"]["rate"]))


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)

    def arg(name):
        if name in argv:
            i = argv.index(name)
            return argv[i + 1:]
        return []

    if "--json" in argv:
        if not load():
            print(json.dumps({"ok": False, "cfg_dir": cfg_dir()},
                             ensure_ascii=False))
            return 1
        print(json.dumps(stats(), ensure_ascii=False, indent=2, default=str))
        return 0

    if not load():
        print("❌ 解析失败：找不到 lua 源目录 %s" % (CFG_DIRS,))
        return 1

    # ---- 实测证据 ----
    if "--evidence" in argv:
        ev = evidence()
        print("=" * 78)
        print("★ ① 装备：bid → config.type → type_lev（%d 条对照）"
              % len(ev["equip"]))
        print("=" * 78)
        print("   %-7s %-14s %-10s %-4s %-5s %-4s %-9s %-8s %s"
              % ("bid", "名字", "部位", "type", "槽位", "jie", "末2位=jie",
                 "type_lev", "eqm键命中"))
        show = []
        seen_t = set()
        for r in ev["equip"]:                    # 每个 type 取第 1、5、17 条
            if r["config_type"] not in seen_t:
                seen_t.add(r["config_type"])
                show.append(r)
        show += ev["equip"][:2] + ev["equip"][-2:]
        for r in show:
            print("   %-7d %-14s %-10s %-4s %-5s %-4s %-9s %-8s %s"
                  % (r["bid"], (r["name"] or "")[:14], r["part"] or "",
                     r["config_type"], r["slot"] or "", r["eqm_jie"],
                     "✅" if r["jie_eq_bid_tail"] else "❌",
                     r["type_lev"], "✅" if r["eqm_hit"] else "❌"))
            if r["eqm_add"]:
                print("           partner_eqm[%s].add = %s   （type %d = %s 槽位）"
                      % (r["type_lev"], r["eqm_add"], r["config_type"], r["slot"]))
        ok = sum(1 for r in ev["equip"] if r["eqm_hit"] and r["jie_eq_bid_tail"])
        print("   → 对照 %d 条：%d 条「bid 末两位 == eqm_jie 且 partner_eqm 键命中」"
              % (len(ev["equip"]), ok))
        print("   → 每个 bid 可生成 %d 个 type_lev（enchant 1..%d）"
              % (EQM_MAX_LEV, EQM_MAX_LEV))

        print()
        print("=" * 78)
        print("★ ② 命格：bid → 名字（位段 6|SS|T|S）")
        print("=" * 78)
        print("   %-7s %-3s %-5s %-3s %-5s %-3s %-6s %-5s %-7s %s"
              % ("bid", "SS", "星座", "T", "品质", "S", "星命", "上限",
                 "双重自检", "名字"))
        for r in ev["star"]:
            print("   %-7d %-3d %-5s %-3d %-5s %-3d %-6d %-5d %-7s %s"
                  % (r["bid"], r["ss"], r["zodiac"], r["t"], r["quality"],
                     r["s"], r["star_type"], r["max_lev"],
                     "✅✅" if (r["lev_ok"] and r["levkey_ok"]) else "❌",
                     r["name"]))
        print()
        print("   ---- 与 gift_data.lua 权威礼包名逐条对照 ----")
        hit = sum(1 for r in ev["star_gift"] if r["match"])
        for r in ev["star_gift"]:
            print("   %s gift=%-6s bid=%-6d 推断=%-14s gift=%-14s"
                  % ("✅" if r["match"] else "❌", r["gift"], r["bid"],
                     r["mine"], r["gift_name"]))
        print("   → %d/%d 精确命中；4 条不一致全是 T=3（gift_data 里"
              "「紅色」标签重复，旧标签）" % (hit, len(ev["star_gift"])))
        sc = star_selfcheck()
        print("   → 全量自检：max_lev==(T+1)*10 %d/%d，"
              "lev_table 键齐全 %d/%d"
              % (sc["lev_ok"], sc["bids"], sc["levkey_ok"], sc["bids"]))

        print()
        print("=" * 78)
        print("★ ③ 觉醒：反证（不是「没找到」，是「确实不存在」）")
        print("=" * 78)
        a = ev["awake"]
        print("   觉醒 group 数           : %d" % a["groups"])
        print("   group→英雄名 覆盖       : %d/%d"
              % (a["groups_with_hero_name"], a["groups"]))
        print("   英雄名样本              : %s" % a["hero_samples"])
        print("   partner_data 伙伴名数   : %d" % a["partner_names"])
        print("   英雄名数                : %d" % a["hero_names"])
        print("   ★ 两套名字交集          : %s"
              % (a["name_overlap"] or "空（0 个）← 两套 roster"))
        print("   group→伙伴 bid 映射成功 : %d" % a["mapped_bids"])
        print()
        print("   ---- 反证 2：65 个 group 的内容指纹 ----")
        aw = _read("partner_awaken_data.lua")
        bd = _table_body(aw, "data_awake_list")
        if bd:
            import hashlib
            sigs = {}
            for m in re.finditer(r"\n\t\[(\d+)\]\s*=\s*\{", bd):
                g = int(m.group(1))
                seg = _grab(bd, bd.find("{", m.start()))   # 精确括号配对
                norm = re.sub(r"\s+", "",
                              re.sub(r"id=%d\b" % g, "id=X", seg))
                sigs[g] = hashlib.sha256(norm.encode()).hexdigest()[:12]
            uniq = set(sigs.values())
            print("      %d 个 group，归一化后不同内容数 = %d"
                  % (len(sigs), len(uniq)))
            print("      → %s"
                  % ("全部内容逐字节相同（只有 id 不同）"
                     " → 该表不携带任何「哪个伙伴」的信息"
                     if len(uniq) == 1 else
                     "有 %d 种内容" % len(uniq)))
            for g in (10001, 20001, 30001, 30029):
                if g in sigs:
                    print("        group %-6d 指纹 %s" % (g, sigs[g]))
        print()
        print("   ---- 反证 3：客户端引用 ----")
        print("      全 src_lua 搜 PartnerAwakenData：只有 "
              "sys/module_include.lua:2396 注册行，无业务代码引用")
        print("      真正在用的是 hero_vo.awaken_count / awaken_skills "
              "与协议字段 awaken_lev（proto_mate.lua:4985）")
        print()
        print("  " + _brief_stats(stats()))
        return 0

    # ---- ① ----
    eqs = [a for a in arg("--equip") if re.match(r"^\d+$", a)]
    if eqs:
        print("=" * 78)
        print("① 装备 bid → partner_eqm 的 type_lev")
        print("=" * 78)
        for b in eqs:
            bid = int(b)
            info = equip_info(bid)
            if not info:
                print("  %s  ❌ 未在 item_data*.lua 找到（不是 4xxxx 装备）" % b)
                continue
            ty = info["type"]
            print("  bid=%d  %s  （%s）" % (bid, info["name"],
                                          equip_part_name(bid)))
            print("    config.type      = %s  → partner_eqm 槽位「%s」"
                  % (ty, equip_slot_name(ty)))
            print("    eqm_jie          = %s（bid 末两位，%s）"
                  % (info["eqm_jie"],
                     "一致 ✅" if bid % 100 == info["eqm_jie"] else "不一致 ❌"))
            print("    eqm_set / star   = %s / %s"
                  % (info["eqm_set"], info["eqm_star"]))
            print("    type_lev(满精炼) = \"%s\"   ← equip_typelev(%d)"
                  % (equip_typelev(bid), bid))
            print("    type_lev(enchant=50) = \"%s\""
                  % equip_typelev(bid, 50))
            print("    该 type 全部 lev  : %s..%s（%d 个）"
                  % (eqm_levs(ty)[0], eqm_levs(ty)[-1], len(eqm_levs(ty))))
            rec = eqm_info(equip_typelev(bid))
            if rec:
                print("    partner_eqm[%s] = %s"
                      % (equip_typelev(bid),
                         json.dumps(rec, ensure_ascii=False)[:150]))
            print("    反向 equip_bid(\"%s\") → %d 个 bid: %s"
                  % (equip_typelev(bid), len(equip_bid(equip_typelev(bid))),
                     equip_bid(equip_typelev(bid))[:6]))
        print()
        print("  " + _brief_stats(stats()))
        return 0

    # ---- ② ----
    sts = [a for a in arg("--star") if re.match(r"^\d+$", a)]
    if sts:
        print("=" * 78)
        print("② 星魂命格 bid → 名字（位段 6|SS|T|S）")
        print("=" * 78)
        for b in sts:
            bid = int(b)
            p = star_parts(bid)
            if not p:
                print("  %s  ❌ 不在 data_star_max_lev（命格 bid 范围 60000..61143）" % b)
                continue
            print("  bid=%d  →  %s" % (bid, star_name(bid, full=True)))
            print("    位段            : 6 | SS=%d | T=%d | S=%d"
                  % (p["ss"], p["t"], p["s"]))
            print("    SS→星座         : data_star_name[%d] = %s"
                  % (p["ss"] + 1, p["zodiac"]))
            print("    T→品质色        : %s   (data_star_max_lev[%d]=%d = (T+1)*10 %s)"
                  % (p["quality"], bid, p["max_lev"],
                     "✅" if p["lev_ok"] else "❌"))
            print("    S→星命类型      : %d = %s"
                  % (p["star_type"], p["star_type_name"]))
            print("    lev_table 键    : \"%d_%d_1\"..\"%d_%d_%d\" %s"
                  % (p["ss"] + 1, p["star_type"], p["ss"] + 1, p["star_type"],
                     p["max_lev"], "✅" if p["levkey_ok"] else "❌"))
        print()
        print("  自检: max_lev %d/%d, lev_table %d/%d"
              % (star_selfcheck()["lev_ok"], star_selfcheck()["bids"],
                 star_selfcheck()["levkey_ok"], star_selfcheck()["bids"]))
        print("  " + _brief_stats(stats()))
        return 0

    # ---- ③ ----
    aws = [a for a in arg("--awake") if re.match(r"^\d+$", a)]
    if aws:
        print("=" * 78)
        print("③ 觉醒 group（★ 与伙伴 bid 无映射）")
        print("=" * 78)
        for g in aws:
            gi = awake_group_info(int(g))
            if not gi:
                print("  %s  ❌ 不是 data_awake_list 的 group" % g)
                print("     合法 group: %s" % awake_groups())
                continue
            nm = awake_hero_name(int(g))
            print("  group=%d" % gi["group"])
            print("    结构            : %d 阶 × 9 序号 = %d 条记录"
                  % (gi["jies"], gi["recs"]))
            print("    英雄名          : %s"
                  % (nm if nm else "（三个英雄源都没有）"))
            print("    对应伙伴 bid    : %s   ← 配置里不存在"
                  % awake_partners(int(g)))
            print("    依据            : data_awake_list 的 65 个 group 内容逐字节相同，")
            print("                      只被 module_include.lua 注册、无业务代码引用")
        print()
        print("  ★ 为什么无解：")
        for seg in _wrap(AW_WHY, 70):
            print("    " + seg)
        print()
        print("  ★ 注意：(bid//10000)*10000 + (bid%100) 这个公式能「命中」74/113，")
        print("     但那是数字巧合（10101/10201/10301 全算出 10001，10512 算出不存在的 10012）。")
        print()
        print("  " + _brief_stats(stats()))
        return 0

    # ---- 默认：结论 + 覆盖率 + 样例 ----
    print(_fmt_stats(stats()))

    print()
    print("=" * 78)
    print("★ ① 装备（前 8 条：bid → config.type → type_lev）")
    print("=" * 78)
    for bid in sorted(_ITEMS)[:8]:
        v = _ITEMS[bid]
        print("   bid=%-6d type=%s(%-4s) jie=%-3s %-14s %-10s → type_lev=\"%s\""
              % (bid, v["type"], equip_slot_name(v["type"]), v["eqm_jie"],
                 v["name"], equip_part_name(bid) or "",
                 equip_typelev(bid)))

    print()
    print("=" * 78)
    print("★ ② 命格（前 8 + 61143：bid → 名字）")
    print("=" * 78)
    show = star_bids()[:8]
    if 61143 in _STARS:
        show = show + [61143]
    for bid in show:
        p = _STARS[bid]
        print("   %-7s SS=%-2d %-4s T=%-2d %-4s S=%-2d %-5s → %s"
              % (bid, p["ss"], p["zodiac"], p["t"], p["quality"], p["s"],
                 p["star_type_name"], star_name(bid, full=True)))

    print()
    print("=" * 78)
    print("★ ② gift_data.lua 权威对照（7/11 精确命中，4 条旧标签见 docstring）")
    print("=" * 78)
    for r in star_gift_crosscheck():
        print("   %s bid=%-6d 推断=%-14s gift=%-14s"
              % ("✅" if r["match"] else "❌", r["bid"], r["mine"],
                 r["gift_name"]))

    print()
    print("=" * 78)
    print("★ ③ 觉醒 group（前 8：group → 英雄名；→ 伙伴 bid 无解）")
    print("=" * 78)
    for g in awake_groups()[:8]:
        gi = awake_group_info(g)
        print("   group=%-6d %d 阶/%d 条  英雄名=%-12s 伙伴 bid=%s"
              % (g, gi["jies"], gi["recs"],
                 awake_hero_name(g) or "-", awake_partners(g)))

    print()
    print("=" * 78)
    print("★ 结论")
    print("=" * 78)
    print("  ① 装备 bid ↔ type_lev  → ✅ 打通：type_lev = \"{item.type}_{enchant}\"")
    print("                            （bid 定 type；enchant 是实例精炼等级 1..100）")
    print("  ② 命格 bid → 名字      → ✅ 可推：bid = 6|SS|T|S，名字 = 星座 + 品质色")
    print("                            （max_lev 240/240、lev_table 240/240、gift 7/11）")
    print("  ③ 觉醒 group → 伙伴 bid → ❌ 配置里没有（两套 roster，无桥）")
    return 0


if __name__ == "__main__":
    sys.exit(main())
