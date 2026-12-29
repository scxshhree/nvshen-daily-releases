#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★ 重置周期目录 —— 游戏里「哪些东西什么时候刷新」的统一查询。

## 为什么

用户要求：
> 「框架肯定是要你在框架的基础上搭建啊……可以给这里面抓的东西专门开一个，
>   比如叫什么**每周活动**，还有一些东西是**每14天刷新一次**的」

⇒ 框架（`activity_hub`）只抓**活动**（`16601` 那 39 个）。
但游戏里还有**大量非活动系统**也有刷新周期（天梯/跨服/公会战/战令/星命塔…）。
这个模块把它们统一成一张**周期目录**。

## 数据来源

`reset_cycles.json`（`reset_activity` agent 普查产出，含证据链）：
```
daily 18 / weekly 16 / biweekly 7 / season 4 / two_day 2 / three_day 1 / permanent 3
```


`blastia_activity_order_data.lua:12`
```lua
period_duration = {val=14, desc="循环周期的天数"}
```
**全配置唯一显式写 14 的周期字段**。
实测 `29620.end_time` 是**倒计时**（两次采样归零一致）
→ 归零 2026-10-14 23:59:58 周三 ⇒ 本周期 = 09-30 ~ 10-14。

> 「双周」概念全配置只有 1 处：`cross_show_data.lua:12`
> 「跨服組…**每 2 周的週一 0:00** 進行跨服重組」。
> 其余「14 天」都是**有效期**（回归特权、头像框 `expire_time=20160` 分），
> **不是刷新周期** —— 别混。

## ★★ 重置时刻（用户实测纠正 + 我的实测复核，2026-10-12）

**用户原话**：
> 「不是，都是0点刷新，然后每周活动是到周4的0点，
>   除了招募的免费次数是5点刷，其他没有5点刷新的东西了，基本上都是0点的」

**⇒ 结论**：
| 时刻 | 内容 |
|---|---|
| **00:00** | **几乎全部**（每日重置 + 周重置）|
| **05:00** | **只有「招募免费次数」**（用户确认）；公会副本周结算（我实测）|
| 20:00 | 公会战战斗时段（不是重置）|

**★ 我为什么之前写错了**：照抄了配置里的**描述文本**。
实测反例：
```
guild_dun_data.lua reward_desc02 写「每週一 00:00 根據最高通關數結算獎勵」
但服务端 21300.ref_time 反算 = 2026-10-19 05:00（周一）
⇒ 配置文本与真实行为不符
```

**★ 我的实测**（`now + 倒计时` 反算，归一化采样延迟）：
```
无尽挑战  23900.next_time  → 00:00 周三
精英赛    24900.end_time   → 00:00
阎浮战令  29620.end_time   → 00:00 周四
段位战令  24952.end_time   → 00:00 周一
花火      27000.end_time   → 00:00
公会副本  21300.ref_time   → 05:00 周一   ← 唯一的 5 点（周结算）
公会战    24204.end_time   → 20:00（战斗时段）
```

**★ 每周活动结束时刻 = 周四 00:00**（与用户说的「周4的0点」一致）
```
16605 实测：主批 end_time = 1791993599
         = 2026-10-14 23:59:59（周三）≡ 2026-10-15 00:00（周四）
```

## 三层判定（agent 的建议，已落实）

```
① 最可靠：直接读服务端回包字段
    24312.code==1            → 天梯开启
    24900.state_time         → 精英赛阶段倒计时
    now ∈ [25600.start,end]  → 跨服竞技开放
    24204.status==4          → 公会战开战中
    25000.list[].endtime!=0  → 今天开哪个秘境（比查周几稳）
    29620.end_time / 21300.ref_time / 23900.next_time  → 都是倒计时秒
② 其次：查配置表（本模块的 CATALOG，周几一律 1=周一…7=周日）
③ 兜底：本地时钟（必须按 UTC+8）
```

## ★ 两个必须分开的惯例

| 时刻 | 系统 |
|---|---|
| **00:00** | **几乎全部** —— 天梯 / 精英赛 / 竞技场 / 无尽 / 公会副本次数 /
天界 / 远征 / 探宝 / 每日任务 / 通天塔 / 许愿 / 剧情挂机 |
| **05:00** | **只有**「招募免费次数」（用户确认）+ 公会副本周结算（实测）|

⇒ 用户实测纠正：**之前把「通天塔挑战次数 / 许愿 / 剧情挂机收益」列成 5 点，
   那是我照抄配置文本；用户说这些也是 0 点。**
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")
except Exception:
    pass

from paths import res_path
RESET_FILE = res_path("reset_cycles.json")

# 周期分类（顺序即界面顺序）
KINDS = [
    ("daily",     "每日", 1),
    ("two_day",   "每2天", 2),
    ("three_day", "每3天", 3),
    ("weekly",    "每周", 7),
    ("biweekly",  "★ 每14天", 14),
    ("season",    "赛季", -1),
    ("permanent", "常驻", 0),
]
KIND_CN = {k: cn for k, cn, _ in KINDS}
KIND_DAYS = {k: d for k, _, d in KINDS}

# ★★ 重置时刻 —— 用户实测纠正 + 我的实测复核（2026-10-12）
#

#   「不是，都是0点刷新，然后每周活动是到周4的0点，
#     除了招募的免费次数是5点刷，其他没有5点刷新的东西了，基本上都是0点的」
#
# ★★★ 决定性证据：全配置**唯一**一处「每天几点重置」的定义
#     `config/guild_dun_data.lua:17`
#     ```lua
#     ["resetting_time"] = {key="resetting_time", val={0,0,0},
#                           desc="每天幾點重置副本"}
#     ```

#     而全配置**没有任何** `resetting_time = {5,0,0}` 之类的定义。
#
# ★ 我为什么之前写错了：照抄了配置的**描述文本**。
#   三个「5 点」候选全被证伪：
#
#   ① 通天塔 `star_tower_data.lua:15` `reset={val=5,desc="5點重置次數"}`
#      ⇒ **死配置**！`startower_controller.lua` 只读 `free_times` / `open_floor`，
#        **从不读 `reset`**。同文件 `rule_desc` 还明写
#        「免費掃蕩次數每天**00:00**刷新」⇒ 通天塔是 **0 点**。
#
#   ② 占卜 `augury_alert_window.lua:104`「每日**05:00**刷新免費單抽次數」
#      ⇒ **死模块**！`11330/11331/11332` 实测全 `no_reply`
#        （`module_include.lua:285` 标「已弃用」）⇒ 不影响任何东西。
#
#   ③ 剧情挂机 `dungeon_data.lua:1446`「每天**5點**重置收益次數」
#      ⇒ 只有配置文本，服务端不回倒计时字段，**无法实证**；
#        按用户实测归入 0 点。
#
# ★ 我的实测反证（`now + 倒计时` 反算，归一化采样延迟）：
#     无尽挑战  23900.next_time  → **00:00 周三**
#     精英赛    24900.end_time   → **00:00**
#     阎浮战令  29620.end_time   → **00:00 周四**
#     段位战令  24952.end_time   → **00:00 周一**
#     花火      27000.end_time   → **00:00**
#     公会副本  21300.ref_time   → **05:00 周一**  ← 唯一实证的 5 点（周结算）
#     公会战    24204.end_time   → 20:00（战斗时段，不是重置）
#
# ⇒ **结论：每日重置一律 00:00**；只有「招募免费次数」是 5 点（用户确认）。
RESET_AT_0000 = [
    "天梯·挑战次数", "精英赛·每日匹配次数", "竞技场·免费挑战次数",
    "无尽挑战·起点关/日常奖励", "公会副本·挑战次数", "天界·挑战次数",
    "远征", "幸运探宝·转盘奖励", "见闻录/秘典·每日任务",
    "通天塔·免费扫荡次数", "通天塔·挑战次数", "许愿·次数",
    "剧情挂机收益·次数", "快速作战·次数", "公会捐献", "公会红包",
    "狂暴魂兽·次数", "五大秘境·挑战次数",
]
# ★ 5 点（只有这些）
RESET_AT_0500 = [
    "招募·免费次数",          # ★ 用户确认：唯一每日 5 点刷新的
    "公会副本·周期",           # ★ 我实测 21300.ref_time → 05:00 周一（周结算）
]
# ★ 不是「重置」但会被误认的时刻
NOT_RESET = [
    ("公会战", "20:00", "战斗时段开始/结束，不是每日重置"),
    ("攻城战", "周日", "每周日开启（时段玩法）"),
    ("元宝争霸", "周六", "每周六开启（时段玩法）"),
]


def load():
    """读 `reset_cycles.json`（缺了返回空壳）。"""
    if not os.path.exists(RESET_FILE):
        return {"_missing": True}
    try:
        with open(RESET_FILE, encoding="utf-8") as stream:
            return json.load(stream)
    except Exception as e:
        return {"_error": str(e)}


def all_systems():
    """返回 `[(kind, cn, 系统条目), ...]`。"""
    d = load()
    out = []
    for k, cn, _pd in KINDS:
        for x in (d.get(k) or []):
            if isinstance(x, dict):
                out.append((k, cn, x))
    return out


def by_kind(kind):
    """按周期取系统列表。"""
    return [x for k, _cn, x in all_systems() if k == kind]


def find(keyword):
    """按关键词搜系统（匹配 system / cmds / evidence）。"""
    kw = str(keyword).lower()
    out = []
    for k, cn, x in all_systems():
        blob = json.dumps(x, ensure_ascii=False).lower()
        if kw in blob:
            out.append((k, cn, x))
    return out


def reset_moment(system_name):
    """★ 查某系统是 00:00 还是 05:00 重置（agent 实测的两套惯例）。

    返回 `"00:00"` / `"05:00"` / `None`（未知）。
    """
    nm = str(system_name)
    for s in RESET_AT_0500:
        if s in nm or nm in s:
            return "05:00"
    for s in RESET_AT_0000:
        if s in nm or nm in s:
            return "00:00"
    return None


def guidance():
    """★ 三层判定指引（agent 的 `framework_guidance`）。"""
    return load().get("framework_guidance") or {}


def server_field_rules():
    """★ 第 1 层：直接读服务端回包字段的规则表。"""
    g = guidance()
    return g.get("layer1_server_reply") or []


def schedule_rules():
    """调度规则（什么时刻该跑什么）。

    ★★ 注意：agent JSON 里的 `schedule_rules` **含一条错规则**
        （「每日 05:00 后：通天塔挑战次数/许愿次数/剧情挂机收益次数」）。
        按用户实测纠正：那三条也是 **00:00**。
        ⇒ 这里用**修正版**覆盖，并保留 agent 原文供对照。
    """
    WRONG = "每日 05:00 后：通天塔挑战次数/许愿次数/剧情挂机收益次数"
    g = guidance()
    raw = g.get("schedule_rules") or []
    out = []
    for s in raw:
        if str(s).startswith("每日 05:00 后"):
            # ★ 用修正版替换
            out.append(
                "每日 00:00 后（★ 已纠正）：**全部每日系统**都在这时刷新 —— "
                "含通天塔挑战次数 / 许愿次数 / 剧情挂机收益次数"
                "（agent 原文误标 05:00，用户实测纠正）")
        else:
            out.append(s)
    if not any("招募" in str(x) for x in out):
        out.append("每日 05:00：★ **只有招募免费次数**（用户确认）")
    if not any("公会副本周期" in str(x) for x in out):
        out.append("每周一 05:00：公会副本周期重置（我实测 21300.ref_time）")
    return out


def open_questions():
    """agent 如实列出的未解项。"""
    return load().get("open_questions") or []


def command_corrections():
    """★ 命令号修正（agent 发现的错误）。"""
    return load().get("command_number_corrections") or {}


def summary():
    """摘要：每类几个系统。"""
    d = load()
    return {cn: len(d.get(k) or []) for k, cn, _ in KINDS}


def print_catalog():
    """打印周期目录（CLI 用）。"""
    d = load()
    if d.get("_missing"):
        print(f"缺 {RESET_FILE}（等 reset_cycles agent 交付）")
        return
    print("=" * 78)
    print("★ 重置周期目录（非活动系统）")
    print("=" * 78)
    for k, cn, pd in KINDS:
        lst = d.get(k) or []
        if not lst:
            continue
        print(f"\n【{cn}】{len(lst)} 个")
        for x in lst:
            nm = x.get("system") or x.get("name") or "?"
            cmds = x.get("cmds") or x.get("cmd") or []
            ev = str(x.get("evidence") or "")[:56]
            rm = reset_moment(nm)
            tag = f"  [{rm}重置]" if rm else ""
            print(f"  {str(nm)[:24]:<26} {str(cmds)[:18]:<20}{tag}")
            if ev:
                print(f"      {ev}")

    print("\n" + "=" * 78)
    print("★ 三层判定（优先服务端回包）")
    print("=" * 78)
    for r in server_field_rules():
        print(f"  {str(r.get('goal'))[:22]:<24} "
              f"{str(r.get('field'))[:26]:<28} {str(r.get('rule'))[:40]}")

    print("\n★ 调度规则")
    for s in schedule_rules():
        print(f"  · {s}")

    c = command_corrections()
    if c:
        print("\n★ 命令号修正")
        print(" ", json.dumps(c, ensure_ascii=False)[:400])

    oq = open_questions()
    if oq:
        print(f"\n★ 未解 {len(oq)} 条")
        for q in oq[:6]:
            print(f"  · {str(q)[:120]}")


if __name__ == "__main__":
    if "--json" in sys.argv:
        print(json.dumps(load(), ensure_ascii=False, indent=1)[:4000])
    elif "--find" in sys.argv:
        i = sys.argv.index("--find")
        kw = sys.argv[i + 1] if i + 1 < len(sys.argv) else ""
        for k, cn, x in find(kw):
            print(f"  [{cn}] {json.dumps(x, ensure_ascii=False)[:200]}")
    else:
        print_catalog()
