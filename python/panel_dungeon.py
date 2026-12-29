#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★★ 副本进度面板（只读）—— 日常副本 6 类 + 剧情副本章节进度。

## 设计原则（用户要求）
> 「只读面板，不要消耗次数」

**本文件只发查询命令，绝不发任何写命令**：

| 命令 | 用途 | 本面板 |
|---|---|---|
| `13030` | 日常副本 6 类次数/已通关 | ✅ 只发这个查进度 |
| `13000` | 剧情副本全量（章节/关卡/状态） | ✅ 只发这个查进度 |
| `13006` | 剧情副本常规信息（快速作战/连战） | ✅ 只读补充 |
| `13017` | 累积挂机时间 | ✅ 只读补充 |
| `13031` | 日常副本 **挑战** | ❌ 不发（消耗次数） |
| `13032` | 日常副本 **扫荡** | ❌ 不发（消耗次数） |
| `13002/13003/13004/13005/13009/13018` | 制作/挑战/快战/扫荡/领奖 | ❌ 不发（写操作） |
| `20643` | 矿脉挑战 | ❌ 不发（写操作） |

## 协议依据（`protos.json` + 真服实测）

```
13030 {id}       -> {list:[{type, day_num}], pass_list:[{id}]}
                    day_num = **今日已用次数**（不是剩余！）
13000 {}         -> {mode, chapter_id, dun_id, status, max_dun_id,
                     auto_num, auto_num_max,
                     mode_list:[{mode, chapter_list:[
                        {chapter_id, status, dun_list:[
                           {dun_id, status, cool_time, auto_num}]}]}]}
13006 {}         -> 快速作战次数 / 连战
13017 {}         -> {hook_time, list:[{bid,num}]}
20640 {floor,is_notice} -> 礦脈基礎協議（客户端注释掉，可能无回包 —— 本面板不依赖）
20643 {floor,room_id,is_skip} -> 礦脈挑戰（**写**，不发）
20644 {}         -> {log_list:[...]} 礦脈日誌
```

★ `day_num` 语义铁证（`stone_dungeon_model.lua:35-51`）：
```lua
function Stone_dungeonModel:setChangeSweepCount(data)
    self.change_count[v.type] = v.day_num     -- 今天已挑戰/掃蕩次數
end
-- stone_dungeon_window.lua:146-155
今日免費次數 = free_num(2) - change_count
```

## ★ 配置表出处（权威，本面板的关卡列表全部来自这里）

### ① 日常副本 → `src_lua/config/dungeon_stone_data.lua`
```lua
Config.DungeonStoneData.data_award_list = {
    [1] = {                                   -- 外层 key = dun_type
        [101] = {id=101, name="金幣日常", dun_type=1, difficulty=1,
                 lev_limit=1, power=1000, title_name="簡單", ...},
        ...
    },
    [4] = {...}, [2] = {...}, [3] = {...}, [5] = {...}, [6] = {...},
}
Config.DungeonStoneData.data_const = {
    ["free_num"]  = {val=2, desc="每天免費次數"},
    ["hook_cost"] = {val=30, desc="掃蕩消耗"},
    ["dungeon_type"] = {val={1,4,2,3,5,6}},
}
Config.DungeonStoneData.data_type_open = {
    [1] = {id=1, name="金幣日常", activate={{'lev',15}}},
    ...
}
```
★ 文件查找顺序（`hotfix_lua` 优先 —— 热更新才有 `type=6` 星神副本）：
```
<bot>/hotfix_lua/config/dungeon_stone_data.lua
<bot>/src_lua/config/dungeon_stone_data.lua        ← 安装包
<bot>/../hotfix_lua/config/dungeon_stone_data.lua
<bot>/../src_lua/config/dungeon_stone_data.lua
```

### ② 剧情副本 → `src_lua/config/dungeon_data.lua`
```lua
Config.DungeonData.data_drama_info[mode][chapter_id] = {{id=dun_id, is_big=0}, ...}
Config.DungeonData.data_drama_dungeon_info_table[dun_id] = [[ 位置数组 ]]
    base[1]=name  base[2]=mode  base[3]=chapter_id  base[4]=land_id
    base[5]=id    base[6]=next_id  base[7]=show_items  base[8]=is_big
    ...  base[14]=power  base[19]=lev_limit  base[20]=floor
Config.DungeonData.data_drama_world_info[mode][chapter_id] =
    {chapter_id=1, mode=1, name="風起中心城！", map_id=10008, map_tips="中心城雲梯出口"}
Config.DungeonData.data_drama_const["profit_time_max"] = {val=43200, ...}
```
★ 该表在 `bot/src_lua/config/` 里**不存在**，只在 `_lab_nvshen/src_lua/config/`
与 `_lab_nvshen/hotfix_lua/config/` 下 ⇒ 见 `DRAMA_CFG_CANDS`。

## 用法

```bash
python -X utf8 panel_dungeon.py              # 开面板（无 bot ⇒ 只显示配置表关卡列表）
python -X utf8 panel_dungeon.py --headless   # 不开窗，打印文本表格（自检）
python -X utf8 panel_dungeon.py --selftest   # 只解析配置表，验证关卡数
```

```python
# 集成到主界面
from panel_dungeon import DungeonPanel
panel = DungeonPanel(bot_getter=lambda: self.bot)   # bot_getter 返回当前 bot 或 None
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
    sys.stdout.reconfigure(encoding="utf-8")
except Exception:
    pass

# ---------------------------------------------------------------- 协议号
CMD_STONE_INFO = 13030      # 日常副本次数/已通关（只读）
CMD_STONE_CHALLENGE = 13031  # ★ 写：挑战（本面板不发）
CMD_STONE_SWEEP = 13032     # ★ 写：扫荡（本面板不发）
CMD_DRAMA_DATA = 13000      # 剧情副本全量（只读）
CMD_DRAMA_FAST = 13006      # 剧情副本常规信息（只读）
CMD_DRAMA_HOOK = 13017      # 累积挂机时间（只读）
CMD_DRAMA_REWARD_SHOW = 13008  # 通关奖励显示（只读）
CMD_MINE_BASE = 20640       # 礦脈基礎協議（客户端注释掉，可能无回包 —— 不依赖）
CMD_MINE_LOG = 20644        # 礦脈日誌

# ★★★ 只读白名单：本面板**只允许**发这几条，其余一律拒绝
READ_ONLY_CMDS = frozenset({
    CMD_STONE_INFO, CMD_DRAMA_DATA, CMD_DRAMA_FAST,
    CMD_DRAMA_HOOK, CMD_DRAMA_REWARD_SHOW,
})

# 每类日常副本每日免费次数（dungeon_stone_data.lua data_const.free_num = 2）
FREE_PER_TYPE = 2

# ★ C 端显示名（`helper_panel.lua:145-151` + 用户确认 type6）
#   配置表里 `name` 字段是「金幣日常」这种，游戏 UI 用「金幣副本」。
TYPE_NAME_UI = {
    1: "金幣副本", 4: "經驗副本", 2: "夥伴副本",
    3: "星艦副本", 5: "芯片副本", 6: "星神副本",
}

STATUS_NAME = {0: "未开放", 1: "冷却中", 2: "可挑战", 3: "已通关"}
CHAPTER_STATUS_NAME = {0: "未全通", 1: "已全通"}

# ---------------------------------------------------------------- 配置路径
# 日常副本：热更新优先（安装包里没有 type=6）
STONE_CFG_CANDS = [
    os.path.join(HERE, "hotfix_lua", "config", "dungeon_stone_data.lua"),
    os.path.join(HERE, "src_lua", "config", "dungeon_stone_data.lua"),
    os.path.join(os.path.dirname(HERE), "hotfix_lua", "config",
                 "dungeon_stone_data.lua"),
    os.path.join(os.path.dirname(HERE), "src_lua", "config",
                 "dungeon_stone_data.lua"),
]

# 剧情副本：bot/src_lua/config/ 里没有这张表，必须往上一级找
DRAMA_CFG_CANDS = [
    os.path.join(HERE, "src_lua", "config", "dungeon_data.lua"),
    os.path.join(os.path.dirname(HERE), "hotfix_lua", "config",
                 "dungeon_data.lua"),
    os.path.join(os.path.dirname(HERE), "src_lua", "config",
                 "dungeon_data.lua"),
    r"..\hotfix_lua\config\dungeon_data.lua",
    r"..\src_lua\config\dungeon_data.lua",
]

# 剧情副本难度 mode 名（配置里只有 mode=1，预留）
DRAMA_MODE_NAME = {1: "普通", 2: "困难", 3: "噩梦"}


def _first_existing(cands):
    """★ 按顺序返回第一个存在的路径；都不存在返回 ""。"""
    for p in cands:
        try:
            if p and os.path.isfile(p):
                return p
        except Exception:
            continue
    return ""


def cfg_dir():
    """★ 配置目录（优先复用 `game_data.GD.cfg_dir()`，失败退回本地探测）。

    Returns:
        str: 绝对目录路径；找不到返回 ""。
    """
    try:
        import game_data as GD
        d = GD.cfg_dir()
        if d:
            return d
    except Exception:
        pass
    d = os.path.join(HERE, "src_lua", "config")
    return d if os.path.isdir(d) else ""


# ======================================================================
# 一、日常副本配置（dungeon_stone_data.lua）
# ======================================================================
def parse_stone_cfg(path=None):
    """解析 `dungeon_stone_data.lua` → `{types, const, type_open, path}`。

    配置出处：`src_lua/config/dungeon_stone_data.lua`（或 `hotfix_lua` 同名文件）
    ```lua
    Config.DungeonStoneData.data_award_list = {
        [1] = { [101] = {id=101, name="金幣日常", dun_type=1, difficulty=1,
                         pre_id=0, lev_limit=1, power=1000, unit_id=86001,
                         title_name="簡單", class_type=1, ...}, ... },
        ...
    }
    Config.DungeonStoneData.data_const = {
        ["free_num"] = {val=2, desc="每天免費次數"}, ... }
    Config.DungeonStoneData.data_type_open = {
        [1] = {id=1, activate={{'lev',15}}, desc="等級15級開啟", name="金幣日常"} }
    ```

    ★★★ 解析要点（踩过的坑，`task_feature._load_stages` 同样处理）：
        外层 `[type] = {` 与内层 `[lid] = {` **格式完全相同**，
        直接 finditer 会跨段错配（type=2 拿到 301）。必须先按外层分段，
        再在段内匹配，并用 `dun_type=` 二次校验归属。

    Args:
        path: 配置路径；None 则按 `STONE_CFG_CANDS` 顺序查找。

    Returns:
        dict: `{"path": str, "types": {type: [stage, ...]},
                "const": {key: val}, "type_open": {type: {...}}}`
        其中 stage = `{"id", "name", "title_name", "lev_limit", "power",
                        "difficulty", "dun_type", "unit_id", "pre_id"}`。
    """
    path = path or _first_existing(STONE_CFG_CANDS)
    out = {"path": path or "", "types": {}, "const": {}, "type_open": {}}
    if not path:
        return out
    try:
        t = open(path, encoding="utf-8", errors="replace").read()
    except Exception:
        return out

    # ---------- ① data_const（free_num / hook_cost / dungeon_type） ----------
    # ★ 值有三种形态，别只吃第一种：
    #     ["free_num"]     = {val=2, desc="每天免費次數"}
    #     ["hook_cost"]    = {val=30, ...}
    #     ["dungeon_type"] = {val={1,4,2,3,5,6}, desc="副本類型常量..."}
    #     ["desc_rule"]    = {val=1, desc="...\n..."}   ← desc 里有 \n 转义
    for m in re.finditer(
            r'\["(\w+)"\]\s*=\s*\{val=(?P<v>\{[^}]*\}|[^,}]+),\s*'
            r'desc="(?P<d>(?:[^"\\]|\\.)*)"', t):
        key, val, desc = m.group(1), m.group("v").strip(), m.group("d")
        if val.startswith("{"):
            iv = [int(x) for x in re.findall(r"\d+", val)]
        else:
            try:
                iv = int(val)
            except ValueError:
                iv = val
        out["const"][key] = {"val": iv, "desc": desc}

    # ---------- ② data_type_open（等级门 + 配置里的中文名） ----------
    i = t.find("data_type_open = {")
    if i >= 0:
        j = t.find("data_type_open_fun", i)
        seg = t[i: j if j > i else i + 8000]
        for m in re.finditer(
                r"\[(\d+)\]\s*=\s*\{id=(\d+),\s*activate=\{\{([^}]*)\}\},"
                r'\s*desc="([^"]*)",\s*name="([^"]*)"', seg):
            tp = int(m.group(1))
            act = m.group(3)
            lev = 0
            mm = re.search(r"'lev'\s*,\s*(\d+)", act)
            if mm:
                lev = int(mm.group(1))
            out["type_open"][tp] = {"lev": lev, "desc": m.group(4),
                                    "name": m.group(5)}

    # ---------- ③ data_award_list（外层 type → 内层关卡） ----------
    i = t.find("data_award_list = {")
    if i < 0:
        return out
    seg = t[i:]
    heads = list(re.finditer(r"\n\t\[(\d+)\]\s*=\s*\{", seg))
    for k, m in enumerate(heads):
        tp = int(m.group(1))
        if not (1 <= tp <= 20):
            continue
        end = heads[k + 1].start() if k + 1 < len(heads) else len(seg)
        body = seg[m.end():end]
        stages = []
        # ★ 每条关卡是**单行**（配置生成器输出），逐行抠字段最稳
        for line in body.splitlines():
            mm = re.match(
                r"\s*\[(\d+)\]\s*=\s*\{id=(\d+),\s*name=\"([^\"]*)\",\s*"
                r"dun_type=(\d+),\s*difficulty=(\d+),\s*pre_id=(\d+),\s*"
                r"lev_limit=(\d+),\s*power=(\d+),\s*unit_id=(\d+)", line)
            if not mm:
                continue
            lid = int(mm.group(2))
            if int(mm.group(4)) != tp:      # ★ 二次校验归属，防跨段错配
                continue
            tm = re.search(r'title_name="([^"]*)"', line)
            stages.append({
                "id": lid,
                "name": mm.group(3),
                "title_name": tm.group(1) if tm else "",
                "lev_limit": int(mm.group(7)),
                "power": int(mm.group(8)),
                "difficulty": int(mm.group(5)),
                "dun_type": tp,
                "unit_id": int(mm.group(9)),
                "pre_id": int(mm.group(6)),
            })
        if stages:
            stages.sort(key=lambda x: x["id"])
            out["types"][tp] = stages
    return out


def load_stone_stages(path=None):
    """读 `dungeon_stone_data.lua` → `{type: [{id, name, title_name,
    lev_limit, power}, ...]}`。

    配置出处：`src_lua/config/dungeon_stone_data.lua`
        `Config.DungeonStoneData.data_award_list[type][lid]`

    Args:
        path: 可选，配置路径覆盖。

    Returns:
        dict: `{1: [{id:101, name:"金幣日常", title_name:"簡單",
                      lev_limit:1, power:1000, difficulty:1, ...}, ...],
                4: [...], 2: [...], 3: [...], 5: [...], 6: [...]}`
        读不到返回 `{}`。
    """
    return parse_stone_cfg(path)["types"]


# ======================================================================
# 二、剧情副本配置（dungeon_data.lua）
# ======================================================================
def parse_drama_cfg(path=None):
    """解析 `dungeon_data.lua` → `{chapters, dungeons, world, const, path}`。

    配置出处：`src_lua/config/dungeon_data.lua`（或 `hotfix_lua` 同名文件）

    ```lua
    Config.DungeonData.data_drama_info = {
        [1] = { [1] = {{id=10010,is_big=0},{id=10020,is_big=0},...}, ... } }
    Config.DungeonData.data_drama_dungeon_info_table = {
        [10010] = [[ "1-1", 1, 1, 10008, 10010, 10020, {{...}}, 0, ... ]] }
    Config.DungeonData.data_drama_world_info = {
        [1] = { [1] = {chapter_id=1, mode=1, name="風起中心城！",
                       map_id=10008, map_tips="中心城雲梯出口"}, ... } }
    ```

    ★ 解析直接复用 `probe_dungeon.parse_dungeon_cfg`（同项目已验证的实现），
      再补一张 `data_drama_world_info`（章节标题，probe_dungeon 没收）。

    Args:
        path: 配置路径；None 则按 `DRAMA_CFG_CANDS` 顺序查找。

    Returns:
        dict: `{"path", "chapters": {mode: {chapter_id: [{dun_id,is_big}]}},
                "dungeons": {dun_id: {name,mode,chapter_id,power,lev_limit,...}},
                "world": {mode: {chapter_id: {name,map_tips,map_id}}},
                "const": {key: {val, desc}}, "rewards": [...]}`
        读不到返回空结构。
    """
    path = path or _first_existing(DRAMA_CFG_CANDS)
    out = {"path": path or "", "chapters": {}, "dungeons": {}, "world": {},
           "const": {}, "rewards": []}
    if not path:
        return out
    try:
        import probe_dungeon as PD
        base = PD.parse_dungeon_cfg(path)
        for k in ("chapters", "dungeons", "const", "rewards"):
            out[k] = base.get(k) or out[k]
    except Exception:
        pass

    # ★ 补 data_drama_world_info（章节标题 / 地图名）
    try:
        t = open(path, encoding="utf-8", errors="replace").read()
    except Exception:
        return out
    i = t.find("data_drama_world_info = {")
    if i < 0:
        return out
    m_end = re.search(r"\ndata_drama_world_info_length", t[i:])
    seg = t[i: i + (m_end.start() if m_end else 200000)]
    for mm in re.finditer(
            r"\{chapter_id=(\d+),\s*mode=(\d+),\s*name=\"([^\"]*)\",\s*"
            r"map_id=(\d+),\s*map_tips=\"([^\"]*)\"", seg):
        mode, ch = int(mm.group(2)), int(mm.group(1))
        out["world"].setdefault(mode, {})[ch] = {
            "name": mm.group(3), "map_id": int(mm.group(4)),
            "map_tips": mm.group(5),
        }
    return out


# ======================================================================
# 三、只读拉取
# ======================================================================
def _ro_send(r, cmd, vals=None, secs=10):
    """★ 只读发包：命令不在 `READ_ONLY_CMDS` 里直接拒绝，返回 `{}`。

    这是本面板的**安全闸**——即使上层误调用，也不会发出 13031/13032/20643
    这类会消耗次数的写命令。

    Args:
        r: `task_feature.make_r(bot, log)` 返回的 r，或任何有 `.send` 的对象。
        cmd: 命令号。
        vals: 请求字段 dict。
        secs: 超时秒数。

    Returns:
        dict: 回包；无回包 / 被拒 / 异常一律 `{}`。
    """
    if int(cmd) not in READ_ONLY_CMDS:
        return {}
    try:
        d = r.send(cmd, vals or {}, secs=secs)
        return d if isinstance(d, dict) else {}
    except Exception:
        return {}


def _stone_raw(r, dun_id=1):
    """★ 发**一次** `13030`，返回原始回包（进度 + 已通关同包下发）。

    协议（`protos.json` recv 字段表）：
        13030 send `{id:uint32}`
        13030 recv `{list:[{type:uint32, day_num:uint8}],
                     pass_list:[{id:uint32}]}`

    ★ 为什么单独抽一个：`fetch_stone_progress` 与 `fetch_stone_passed`
      读的是**同一条回包**，面板刷新时若各发一次会白多一个包。

    Args:
        r: 有 `.send(cmd, vals, secs=)` 的对象。
        dun_id: 13030 的 `id` 字段。

    Returns:
        dict: 原始回包；无回包 / 异常返回 `{}`。
    """
    return _ro_send(r, CMD_STONE_INFO, {"id": int(dun_id or 1)}, secs=10)


def fetch_stone_progress(r, dun_id=1):
    """13030 查日常副本 6 类进度 → `{type: day_num}`。

    协议（`protos.json` recv 字段表）：
        13030 send `{id:uint32}`
        13030 recv `{list:[{type:uint32, day_num:uint8}],
                     pass_list:[{id:uint32}]}`

    ★★★ `day_num` = **今日已用次数**，不是剩余次数。出处：
        `stone_dungeon_model.lua:35-51`
            `change_count[v.type] = v.day_num`   -- 今天已挑戰/掃蕩次數
        `stone_dungeon_window.lua:146-155`
            `今日免費次數 = free_num(2) - change_count`

    Args:
        r: 有 `.send(cmd, vals, secs=)` 的对象。
        dun_id: 13030 的 `id` 字段；配置 `data_const["dungeon_type"]={
                 1,4,2,3,5,6}` 且实测传 1 即返回全部 6 类。
                 本参数只为兼容调用方，默认 1。

    Returns:
        dict: `{1: 0, 4: 2, 2: 1, ...}`（值 = 今日已用次数）；
              无回包返回 `{}`（调用方据此显示「未下发」）。
    """
    d = _stone_raw(r, dun_id)
    out = {}
    for it in (d.get("list") or []):
        if not isinstance(it, dict):
            continue
        try:
            out[int(it.get("type") or 0)] = int(it.get("day_num") or 0)
        except Exception:
            continue
    return out


def fetch_stone_passed(r, dun_id=1):
    """13030 顺带取「已通关关卡 id 列表」（`pass_list`）。

    协议：13030 recv 的 `pass_list:[{id:uint32}]`。

    ★ 单发一次会多一个包；面板内部走 `_stone_raw()` 一次取全，
      本函数只为单独调用的场景保留。

    Args:
        r: 有 `.send` 的对象。
        dun_id: 同 `fetch_stone_progress`。

    Returns:
        list: 已通关关卡 id（升序）；无回包返回 `[]`。
    """
    d = _stone_raw(r, dun_id)
    out = []
    for it in (d.get("pass_list") or []):
        try:
            out.append(int(it.get("id") if isinstance(it, dict) else it))
        except Exception:
            continue
    return sorted(set(out))


def fetch_drama_info(r):
    """剧情副本进度 —— 主用 `13000`，补充 `13006`；失败返回 `{}`。

    ★ 关于 `20644` / `20640`：
        `20644` 是「礦脈日誌記錄」、`20640` 是「礦脈基礎協議」，
        **不是剧情副本**（`probe_systems.py` 命令表 + `protos.json` 字段表
        都写的是礦脈/矿脉，字段是 `floor/room_id/mine_id/replay_id`）。
        ⇒ 剧情副本的权威读法是 **13000**（`battle_drama_controller.lua:31`），
          这里仍按任务要求「尝试 20644 / 20640」，但**只在 13000 完全失败时**
          兜底试一次，且两条都是 `{}` 入参，不会误触写操作。

    Args:
        r: 有 `.send` 的对象。

    Returns:
        dict: `{"src": "13000", "mode", "chapter_id", "dun_id", "max_dun_id",
                "status", "auto_num", "auto_num_max",
                "chapters": [{mode, chapter_id, total, passed, progress,
                              status, status_name, is_current,
                              first_dun, last_dun, duns:[...]}],
                "raw": {...}}`；全部失败返回 `{}`。
    """
    d = _ro_send(r, CMD_DRAMA_DATA, {}, secs=12)
    src = "13000"
    if not d:
        # ★ 兜底（任务要求尝试 20644/20640；字段表里都无请求字段，发空 dict）
        for cmd, nm in ((CMD_MINE_LOG, "20644"), (CMD_MINE_BASE, "20640")):
            dd = _ro_send(r, cmd, {}, secs=6)
            if dd:
                d, src = dd, nm
                break
    if not d:
        return {}

    out = {
        "src": src,
        "mode": d.get("mode"),
        "chapter_id": d.get("chapter_id"),
        "dun_id": d.get("dun_id"),
        "status": d.get("status"),
        "max_dun_id": d.get("max_dun_id"),
        "auto_num": d.get("auto_num"),
        "auto_num_max": d.get("auto_num_max"),
        "chapters": [],
        "raw": d,
    }
    if src != "13000":
        return out      # 兜底命令结构不同，只透传 raw

    for ml in (d.get("mode_list") or []):
        mode = ml.get("mode")
        for ch in (ml.get("chapter_list") or []):
            cid = ch.get("chapter_id")
            dl = ch.get("dun_list") or []
            passed = sum(1 for x in dl if x.get("status") == 3)
            out["chapters"].append({
                "mode": mode,
                "chapter_id": cid,
                "total": len(dl),
                "passed": passed,
                "progress": "%d/%d" % (passed, len(dl)),
                "status": ch.get("status"),
                "status_name": CHAPTER_STATUS_NAME.get(ch.get("status"), "?"),
                "is_current": (mode == d.get("mode")
                               and cid == d.get("chapter_id")),
                "first_dun": min((x.get("dun_id") for x in dl), default=None),
                "last_dun": max((x.get("dun_id") for x in dl), default=None),
                "duns": dl,
            })
    out["chapters"].sort(key=lambda x: (x["mode"] or 0, x["chapter_id"] or 0))
    return out


def fetch_drama_extra(r):
    """剧情副本补充信息（快速作战 `13006` + 挂机 `13017`），全只读。

    Args:
        r: 有 `.send` 的对象。

    Returns:
        dict: `{"fast": {...}, "hook": {...}}`；取不到的键为 `{}`。
    """
    fast = _ro_send(r, CMD_DRAMA_FAST, {}, secs=10)
    hook = _ro_send(r, CMD_DRAMA_HOOK, {}, secs=10)
    return {"fast": fast or {}, "hook": hook or {}}


# ======================================================================
# 四、行数据组装（GUI 与 headless 共用）
# ======================================================================
def build_stone_rows(stages=None, progress=None):
    """组装日常副本表格行。

    列（用户指定）：`类型 | 关卡id | 名称 | 难度 | 等级门 | 战力 |
                    今日已用 | 剩余`

    Args:
        stages: `load_stone_stages()` 的结果；None 则现读配置。
        progress: `fetch_stone_progress()` 的结果 `{type: day_num}`；
                  None 表示**无 bot / 未联网** ⇒ 今日已用/剩余显示「-」。

    Returns:
        list: 每行 dict，键 = 上述 8 列的小写英文名
              (`type`, `stage_id`, `name`, `difficulty`, `lev_limit`,
               `power`, `used`, `left`) + `type_name` / `title_name` / `passed`。
    """
    if stages is None:
        stages = load_stone_stages()
    known = progress is not None
    rows = []
    for tp in sorted(stages):
        tname = TYPE_NAME_UI.get(tp) or (stages[tp][0].get("name") if stages[tp]
                                         else "type%d" % tp)
        used = (progress or {}).get(tp)
        for st in stages[tp]:
            if known and used is not None:
                left = max(0, FREE_PER_TYPE - int(used))
                used_s, left_s = str(int(used)), str(left)
            else:
                used_s, left_s = "-", "-"
            rows.append({
                "type": tp,
                "type_name": tname,
                "stage_id": st["id"],
                "name": st.get("name") or "",
                "title_name": st.get("title_name") or "",
                "difficulty": st.get("difficulty"),
                "lev_limit": st.get("lev_limit"),
                "power": st.get("power"),
                "used": used_s,
                "left": left_s,
            })
    return rows


STONE_COLUMNS = ["类型", "关卡id", "名称", "难度", "等级门", "战力",
                 "今日已用", "剩余"]


# ======================================================================
# 五、Qt 面板
# ======================================================================
try:
    from PyQt5 import QtCore, QtGui, QtWidgets  # noqa: E402
    _HAS_QT = True
except Exception:                                   # pragma: no cover
    QtCore = QtGui = QtWidgets = None
    _HAS_QT = False


if _HAS_QT:

    class _FetchWorker(QtCore.QThread):
        """★ 后台刷新（不卡 UI）：只发只读命令。"""

        line = QtCore.pyqtSignal(str)
        done = QtCore.pyqtSignal(dict)

        def __init__(self, r, parent=None):
            super(_FetchWorker, self).__init__(parent)
            self._r = r

        def run(self):
            res = {"stone": {}, "stone_pass": [], "drama": {}, "extra": {},
                   "err": ""}
            try:
                self.line.emit("→ 13030 日常副本进度")
                # ★ 一次 13030 取全（list + pass_list 同包下发）
                raw = _stone_raw(self._r)
                res["stone"] = {}
                for it in (raw.get("list") or []):
                    try:
                        res["stone"][int(it.get("type") or 0)] = \
                            int(it.get("day_num") or 0)
                    except Exception:
                        continue
                res["stone_pass"] = sorted({
                    int(it.get("id") if isinstance(it, dict) else it)
                    for it in (raw.get("pass_list") or [])})
                self.line.emit("→ 13000 剧情副本进度")
                res["drama"] = fetch_drama_info(self._r)
                self.line.emit("→ 13006 / 13017 剧情副本补充信息")
                res["extra"] = fetch_drama_extra(self._r)
            except Exception as e:                  # noqa: BLE001
                res["err"] = "%s: %s" % (type(e).__name__, e)
            self.done.emit(res)


    class DungeonPanel(QtWidgets.QWidget):
        """副本进度面板（只读）。

        Tab1 日常副本：6 类 × 2 次免费，显示「今日已用 / 剩余」+ 关卡列表。
        Tab2 剧情副本：章节进度（13000 服务端只下发已开启章节，
                       未开启的章节来自 `dungeon_data.lua` 配置表提示）。

        构造：
            DungeonPanel(bot_getter=None, parent=None, log=None)
            bot_getter —— 无参函数，返回当前 bot（可能 None）。
                          不传 ⇒ 无法联网，只显示配置表关卡列表。
            log        —— 外部日志回调（可选）。

        ★ 只读保证：所有网络请求都过 `_ro_send()` 白名单，
          即使本面板代码被改写，13031/13032/20643 也发不出去。
        """

        def __init__(self, bot_getter=None, parent=None, log=None):
            super(DungeonPanel, self).__init__(parent)
            self._bot_getter = bot_getter
            self._log = log or (lambda s: None)
            self._worker = None
            self._stone_cfg = parse_stone_cfg()
            self._drama_cfg = parse_drama_cfg()
            self._stone_rows = []
            self._drama_rows = []
            self._build()
            self.refresh()

        # ---------------- UI ----------------
        def _build(self):
            """建界面（两个 Tab + 刷新按钮 + 统计条 + 日志）。"""
            v = QtWidgets.QVBoxLayout(self)

            title = QtWidgets.QLabel(
                "副本进度面板（只读）\n"
                "日常副本：6 类 × 每日免费 2 次（配置 free_num=2）"
                " —— 只查 13030，不挑战不扫荡\n"
                "剧情副本：只查 13000 / 13006 / 13017，不制作不领奖")
            title.setWordWrap(True)
            title.setStyleSheet("font-weight:bold; color:#1a73e8; padding:4px;")
            v.addWidget(title)

            h = QtWidgets.QHBoxLayout()
            self.btn_refresh = QtWidgets.QPushButton("🔄 刷新（只读）")
            self.btn_refresh.clicked.connect(self.refresh)
            h.addWidget(self.btn_refresh)
            self.chk_cfg_only = QtWidgets.QCheckBox("只看配置表（不联网）")
            h.addWidget(self.chk_cfg_only)
            h.addStretch(1)
            self.lb_stat = QtWidgets.QLabel("")
            self.lb_stat.setStyleSheet("color:#666;")
            h.addWidget(self.lb_stat)
            v.addLayout(h)

            self.tabs = QtWidgets.QTabWidget()
            v.addWidget(self.tabs, 1)

            # ---- Tab1 日常副本 ----
            w1 = QtWidgets.QWidget()
            v1 = QtWidgets.QVBoxLayout(w1)
            self.lb_stone = QtWidgets.QLabel("")
            self.lb_stone.setWordWrap(True)
            self.lb_stone.setStyleSheet("padding:2px; color:#333;")
            v1.addWidget(self.lb_stone)
            self.tbl_stone = QtWidgets.QTableWidget(0, len(STONE_COLUMNS))
            self.tbl_stone.setHorizontalHeaderLabels(STONE_COLUMNS)
            self.tbl_stone.setEditTriggers(
                QtWidgets.QTableWidget.NoEditTriggers)
            self.tbl_stone.setSelectionBehavior(
                QtWidgets.QTableWidget.SelectRows)
            self.tbl_stone.setSortingEnabled(True)
            self.tbl_stone.horizontalHeader().setStretchLastSection(True)
            v1.addWidget(self.tbl_stone, 1)
            self.tabs.addTab(w1, "日常副本（6 类）")

            # ---- Tab2 剧情副本 ----
            w2 = QtWidgets.QWidget()
            v2 = QtWidgets.QVBoxLayout(w2)
            self.lb_drama = QtWidgets.QLabel("")
            self.lb_drama.setWordWrap(True)
            self.lb_drama.setStyleSheet("padding:2px; color:#333;")
            v2.addWidget(self.lb_drama)
            self.tbl_drama = QtWidgets.QTableWidget(0, 7)
            self.tbl_drama.setHorizontalHeaderLabels(
                ["难度", "章节", "标题", "进度", "章状态", "首关", "末关"])
            self.tbl_drama.setEditTriggers(
                QtWidgets.QTableWidget.NoEditTriggers)
            self.tbl_drama.setSelectionBehavior(
                QtWidgets.QTableWidget.SelectRows)
            self.tbl_drama.setSortingEnabled(True)
            self.tbl_drama.horizontalHeader().setStretchLastSection(True)
            v2.addWidget(self.tbl_drama, 1)
            self.tabs.addTab(w2, "剧情副本（章节）")

            self.txt = QtWidgets.QPlainTextEdit()
            self.txt.setReadOnly(True)
            self.txt.setMaximumHeight(120)
            self.txt.setStyleSheet(
                "font-family:Consolas,monospace; font-size:12px;")
            v.addWidget(self.txt)

        # ---------------- 日志 ----------------
        def log(self, s):
            """写面板日志 + 转发外部回调。"""
            try:
                self.txt.appendPlainText(str(s))
            except Exception:
                pass
            try:
                self._log(s)
            except Exception:
                pass

        # ---------------- 刷新 ----------------
        def refresh(self):
            """刷新面板数据。

            - 无 bot_getter / 取不到 bot / 勾了「只看配置表」 ⇒ 只显示配置表关卡
              （今日已用 / 剩余 显示 `-`）
            - 有 bot ⇒ 后台线程发 13030 / 13000 / 13006 / 13017（**全只读**）

            Returns:
                dict: `{"stone": {type: day_num}, "drama": {...}}`；
                      纯配置模式返回 `{}`。
            """
            # ① 先把配置表关卡铺上（无网也有内容）
            self._stone_rows = build_stone_rows(self._stone_cfg["types"], None)
            self._fill_stone()
            self._fill_drama_cfg()

            bot = None
            if self._bot_getter is not None and not self.chk_cfg_only.isChecked():
                try:
                    bot = self._bot_getter()
                except Exception as e:              # noqa: BLE001
                    self.log("取 bot 失败：%s" % e)
            if bot is None:
                self.lb_stat.setText("离线模式：仅显示配置表关卡（联网需登录 bot）")
                self.log("离线：日常副本 %d 关 / 剧情副本 %d 关（配置表）"
                         % (len(self._stone_rows), len(self._drama_rows)))
                return {}

            # ② 联网刷新（后台线程）
            try:
                import task_feature as TF
                r = TF.make_r(bot, self.log)
            except Exception as e:                  # noqa: BLE001
                self.log("make_r 失败：%s" % e)
                return {}
            if self._worker is not None and self._worker.isRunning():
                self.log("刷新中，请稍候…")
                return {}
            self.btn_refresh.setEnabled(False)
            w = _FetchWorker(r, parent=self)
            w.line.connect(self.log)
            w.done.connect(self._on_done)
            self._worker = w
            w.start()
            return {}

        def _on_done(self, res):
            """后台刷新完成 → 填表。"""
            self.btn_refresh.setEnabled(True)
            if res.get("err"):
                self.log("刷新异常：%s" % res["err"])
            stone = res.get("stone") or {}
            passed = set(res.get("stone_pass") or [])
            if stone:
                self._stone_rows = build_stone_rows(self._stone_cfg["types"],
                                                    stone)
                for row in self._stone_rows:
                    row["passed"] = row["stage_id"] in passed
                self._fill_stone()
                left_all = sum(max(0, FREE_PER_TYPE - int(v)) for v in
                               stone.values())
                self.lb_stat.setText(
                    "已联网：日常副本 %d 类 / 今日剩余免费 %d 次"
                    % (len(stone), left_all))
                self.log("13030 → %s（day_num=今日已用）"
                         % {TYPE_NAME_UI.get(k, k): v
                            for k, v in sorted(stone.items())})
                self.log("13030 pass_list → 已通关 %d 关" % len(passed))
            else:
                self.log("13030 无回包（该功能今天可能未开放）")

            drama = res.get("drama") or {}
            if drama and drama.get("chapters"):
                self._drama_rows = drama["chapters"]
                self._fill_drama()
                extra = res.get("extra") or {}
                fast = extra.get("fast") or {}
                hook = extra.get("hook") or {}
                hooked = int(hook.get("hook_time") or 0)
                self.lb_drama.setText(
                    "13000：当前 第%s章 / 关卡 %s / 已通关最高 %s"
                    "　快速作战 %s/%s　挂机 %dh%dm"
                    % (drama.get("chapter_id"), drama.get("dun_id"),
                       drama.get("max_dun_id"),
                       fast.get("fast_combat_num"),
                       fast.get("fast_combat_max"),
                       hooked // 3600, hooked % 3600 // 60))
                self.log("13000 → %d 章" % len(self._drama_rows))
            else:
                self.log("13000 无回包（服务端只下发已开启章节）")

        # ---------------- 填表 ----------------
        def _fill_stone(self):
            """填日常副本表（8 列）。"""
            self.tbl_stone.setSortingEnabled(False)
            self.tbl_stone.setRowCount(0)
            for row in self._stone_rows:
                i = self.tbl_stone.rowCount()
                self.tbl_stone.insertRow(i)
                cells = [
                    "%s(%d)" % (row["type_name"], row["type"]),
                    str(row["stage_id"]),
                    row["name"],
                    row["title_name"] or str(row["difficulty"] or ""),
                    str(row["lev_limit"]),
                    str(row["power"]),
                    row["used"],
                    row["left"],
                ]
                for c, s in enumerate(cells):
                    it = QtWidgets.QTableWidgetItem(s)
                    it.setTextAlignment(QtCore.Qt.AlignCenter)
                    if c == 7 and s not in ("-", "") and int(s) > 0:
                        it.setForeground(QtGui.QBrush(QtGui.QColor("#188038")))
                    elif c == 7 and s == "0":
                        it.setForeground(QtGui.QBrush(QtGui.QColor("#d93025")))
                    if row.get("passed") and c == 1:
                        it.setForeground(QtGui.QBrush(QtGui.QColor("#1a73e8")))
                    self.tbl_stone.setItem(i, c, it)
            self.tbl_stone.setSortingEnabled(True)
            # ★ 默认按「关卡id」升序 = 配置原序（101..109, 201.., 601..）；
            #   不这么做 Qt 会沿用上一次的排序指示器，把 601 排到最前面。
            self.tbl_stone.sortItems(1, QtCore.Qt.AscendingOrder)
            types = len(self._stone_cfg["types"])
            self.lb_stone.setText(
                "配置：%s\n6 类共 %d 关；★『今日已用』= day_num（服务端下发），"
                "『剩余』= %d - 已用；关卡id 蓝色 = 已通关"
                % (self._stone_cfg["path"] or "（未找到配置）",
                   len(self._stone_rows), FREE_PER_TYPE))

        def _fill_drama_cfg(self):
            """无 bot 时用配置表铺剧情副本章节列表。"""
            cfg = self._drama_cfg
            rows = []
            for mode, chs in sorted((cfg.get("chapters") or {}).items()):
                for cid in sorted(chs):
                    lst = chs[cid]
                    world = ((cfg.get("world") or {}).get(mode) or {}).get(cid) or {}
                    rows.append({
                        "mode": mode, "chapter_id": cid,
                        "title": world.get("name") or "",
                        "progress": "-/%d" % len(lst),
                        "status_name": "未下发",
                        "first_dun": lst[0]["dun_id"] if lst else None,
                        "last_dun": lst[-1]["dun_id"] if lst else None,
                        "is_current": False,
                    })
            if rows:
                self._drama_rows = rows
                self._fill_drama()
            self.lb_drama.setText(
                "配置：%s\n共 %d 关（%d 章）；★ 服务端只下发已开启章节，"
                "未开启的在下面显示『未下发』"
                % (cfg.get("path") or "（未找到配置，bot/src_lua/config 里没有 "
                   "dungeon_data.lua，需用上一级 src_lua/config）",
                   len(cfg.get("dungeons") or {}),
                   sum(len(v) for v in (cfg.get("chapters") or {}).values())))

        def _fill_drama(self):
            """填剧情副本章节表（7 列）。"""
            self.tbl_drama.setSortingEnabled(False)
            self.tbl_drama.setRowCount(0)
            for row in self._drama_rows:
                i = self.tbl_drama.rowCount()
                self.tbl_drama.insertRow(i)
                mode = row.get("mode")
                cells = [
                    DRAMA_MODE_NAME.get(mode, str(mode)),
                    "第%s章" % row.get("chapter_id"),
                    row.get("title") or "",
                    row.get("progress") or "",
                    row.get("status_name") or "",
                    str(row.get("first_dun") or ""),
                    str(row.get("last_dun") or ""),
                ]
                for c, s in enumerate(cells):
                    it = QtWidgets.QTableWidgetItem(s)
                    it.setTextAlignment(QtCore.Qt.AlignCenter)
                    if row.get("is_current"):
                        it.setBackground(QtGui.QBrush(QtGui.QColor("#fff3cd")))
                    self.tbl_drama.setItem(i, c, it)
            self.tbl_drama.setSortingEnabled(True)


# ======================================================================
# 六、headless / 自检 / 独立运行
# ======================================================================
def print_headless(drama_limit=20):
    """不开窗，把两张表打到 stdout（自检 / CI 用）。"""
    st = parse_stone_cfg()
    rows = build_stone_rows(st["types"], None)
    print("=" * 92)
    print("★ 日常副本配置：%s" % (st["path"] or "（未找到）"))
    print("  data_const: %s" % {k: v["val"] for k, v in st["const"].items()})
    print("  type_open : %s" % {k: (v["lev"], v["name"])
                                for k, v in sorted(st["type_open"].items())})
    print("  关卡合计  : %d（%d 类）" % (len(rows), len(st["types"])))
    print("=" * 92)
    print("%-12s %-7s %-10s %-8s %-6s %-9s %-6s %-4s"
          % tuple(STONE_COLUMNS))
    print("-" * 92)
    for x in rows:
        print("%-12s %-7d %-10s %-8s %-6s %-9s %-6s %-4s"
              % ("%s(%d)" % (x["type_name"], x["type"]), x["stage_id"],
                 x["name"], x["title_name"], x["lev_limit"], x["power"],
                 x["used"], x["left"]))
    print("-" * 92)
    for tp in sorted(st["types"]):
        print("  type=%d %-10s %2d 关  %s"
              % (tp, TYPE_NAME_UI.get(tp, "?"), len(st["types"][tp]),
                 [s["id"] for s in st["types"][tp]]))

    cfg = parse_drama_cfg()
    print()
    print("=" * 92)
    print("★ 剧情副本配置：%s" % (cfg["path"] or "（未找到）"))
    print("  章节 %d / 关卡 %d"
          % (sum(len(v) for v in cfg["chapters"].values()),
             len(cfg["dungeons"])))
    print("=" * 92)
    print("%-4s %-8s %-16s %-10s %-8s %-9s %-9s"
          % ("难度", "章节", "标题", "进度", "章状态", "首关", "末关"))
    print("-" * 92)
    n = 0
    for mode, chs in sorted(cfg["chapters"].items()):
        for cid in sorted(chs):
            if n >= max(1, int(drama_limit)):
                break
            lst = chs[cid]
            world = ((cfg.get("world") or {}).get(mode) or {}).get(cid) or {}
            print("%-4s %-8s %-16s %-10s %-8s %-9s %-9s"
                  % (DRAMA_MODE_NAME.get(mode, mode), "第%s章" % cid,
                     world.get("name") or "", "-/%d" % len(lst),
                     "未下发", lst[0]["dun_id"], lst[-1]["dun_id"]))
            n += 1
        if n >= max(1, int(drama_limit)):
            break
    print("-" * 92)
    print("  （只列前 %d 章；配置共 %d 章）"
          % (n, sum(len(v) for v in cfg["chapters"].values())))
    return {"stone": rows, "drama": cfg}


def self_test():
    """离线自检：验证两张配置表解析出预期关卡数。

    Returns:
        bool: 全部通过 True。
    """
    st = load_stone_stages()
    ok = True
    tot = sum(len(v) for v in st.values())
    print("① 日常副本 dungeon_stone_data.lua")
    print("   类型数 %d -> %s（期望 6 类 1/2/3/4/5/6）"
          % (len(st), sorted(st)))
    ok &= sorted(st) == [1, 2, 3, 4, 5, 6]
    print("   关卡数 %d（期望 54 = 6 类 × 9 关）" % tot)
    ok &= tot == 54
    for tp in sorted(st):
        print("   type=%d %-8s %2d 关  %s..%s"
              % (tp, TYPE_NAME_UI.get(tp, "?"), len(st[tp]),
                 st[tp][0]["id"], st[tp][-1]["id"]))
    s101 = (st.get(1) or [{}])[0]
    print("   101 样例 = %s" % s101)
    ok &= s101.get("id") == 101 and s101.get("title_name") == "簡單"
    ok &= s101.get("lev_limit") == 1 and s101.get("power") == 1000

    cfg = parse_drama_cfg()
    print("\n② 剧情副本 dungeon_data.lua")
    nch = sum(len(v) for v in cfg["chapters"].values())
    print("   路径 %s" % (cfg["path"] or "（未找到）"))
    print("   章节 %d / 关卡 %d / 世界信息 %d"
          % (nch, len(cfg["dungeons"]),
             sum(len(v) for v in cfg["world"].values())))
    if cfg["path"]:
        ok &= len(cfg["dungeons"]) > 0
        d = cfg["dungeons"].get(10010) or {}
        print("   10010 = name=%r mode=%s ch=%s power=%s lev=%s"
              % (d.get("name"), d.get("mode"), d.get("chapter_id"),
                 d.get("power"), d.get("lev_limit")))
        ok &= d.get("name") == "1-1"
    print("\n自检：%s" % ("✅ 通过" if ok else "❌ 失败"))
    return ok


def main(argv=None):
    """命令行入口：默认开 Qt 面板；`--headless` / `--selftest` 不开窗。"""
    ap = argparse.ArgumentParser(description="副本进度面板（只读）")
    ap.add_argument("--headless", action="store_true",
                    help="不开窗，打印文本表格")
    ap.add_argument("--selftest", action="store_true", help="只跑配置表自检")
    ap.add_argument("--limit", type=int, default=20,
                    help="headless 模式剧情副本章节打印条数")
    a = ap.parse_args(argv)

    if a.selftest:
        return 0 if self_test() else 1
    if a.headless:
        print_headless(a.limit)
        return 0
    if not _HAS_QT:
        print("未安装 PyQt5，改用 headless 输出")
        print_headless(a.limit)
        return 1
    app = QtWidgets.QApplication(sys.argv)
    w = DungeonPanel()
    w.resize(1180, 720)
    w.setWindowTitle("★ 副本进度面板（只读）")
    w.show()
    return app.exec_()


if __name__ == "__main__":
    sys.exit(main())
