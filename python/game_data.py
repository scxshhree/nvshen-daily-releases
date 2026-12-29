#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★★ 游戏数据查询层 —— 面板共用的解析 + 拉取。

## 设计目标（用户要求）
> 「能用自己的界面完美复刻游戏所有功能了没，
>   这样的话也不怎么吃资源吧应该，
>   毕竟又不加载美术啥的，就是发发包返回文字」

**只读查询层**：不发任何写协议，只 `send` 查询命令 + 解析 recv。
零美术资源，内存占用极小。

## 为什么单独一个文件
5 个面板都要「道具 ID → 名字」「伙伴 bid → 名字/阵营」，
如果各自解析 `item_data*.lua`（700KB+）会重复读盘、重复占内存。
⇒ 这里做**进程级缓存**，第一次解析后全局共享。

## 权威数据源
```
item_data1.lua / item_data3.lua / item_data6.lua / item_data9.lua
    -> [bid] = {bid=3, name="鑽石", ...}          道具名
partner_data.lua
    -> data_partner_base: [bid] = {bid=40501, name="懲戒天使",
                                   camp_type=4, init_star=5, ...}   伙伴
```
★ 已用热更新版（`src_lua/config/` 2026-10-19 更新，244 个文件来自线上）。

## 用法
```python
import game_data as GD
GD.item_name(3)            # -> "鑽石"
GD.partner_base(40501)     # -> {"name": "懲戒天使", "camp": 4, ...}
GD.camp_name(4)            # -> "光"
GD.assets(r)               # 10302 资产 dict
GD.bag(r)                  # 10500 背包 list
GD.partners(r)             # 11000 伙伴 list（已合并名字/阵营）
GD.ladder(r)               # 24309 天梯榜
```
"""
import os
import json
import re
import sys

sys.stdout.reconfigure(encoding="utf-8")

HERE = os.path.dirname(os.path.abspath(__file__))

# ★ 配置目录搜索顺序（打包内优先 → 项目内 → 父级）
CFG_CANDS = [
    os.path.join(HERE, "src_lua", "config"),
    os.path.join(os.path.dirname(HERE), "src_lua", "config"),
    os.path.join(os.path.dirname(os.path.dirname(HERE)), "src_lua", "config"),
]


def cfg_dir():
    for p in CFG_CANDS:
        if os.path.isdir(p):
            return p
    return ""


# ---------------- 缓存 ----------------
_C = {"items": None, "partners": None, "camps": None}


# ---------------- 道具名 ----------------
# ★★★ 兜底表（仅在配置表读不到时用）
#
#   2026-10-19 修正（panel_bag 子代理核对 `item_data*.lua` 客户端原文）：
#   ```
#   bid=15   -> "藍（紅）鑽（棄用）"    （不是「藍鑽」）
#   bid=22   -> **"夥伴經驗"**         （不是「金币」！金币是 bid=1 / 10302.coin）
#   bid=10401-> **"基礎芯核"**         （不是「普招券」）
#   bid=10403-> **"高級芯核"**         （不是「高招券」）
#   ```
#   ⇒ 兜底表**只放确定无误的**，其余交给 `load_items()` 从配置表覆盖。
#     之前兜底写了错名且优先级高于配置表 ⇒ 真名被挡掉（已修：
#     `load_items()` 现在**允许配置表覆盖兜底值**）。
ITEM_FALLBACK = {
    1: "金幣", 3: "鑽石", 9: "活躍度", 14: "友情點",
    30: "勇者印記",
    46: "星神經驗", 47: "星神材料",
    10001: "鑽石(綁)", 10002: "情報收集器", 10003: "掃蕩券",
    10004: "快速戰鬥道具", 10103: "跨服競技挑戰券",
}


def load_items(force=False):
    """★ 解析 `item_data*.lua` 得到 `{bid: name}`（进程级缓存）。"""
    if _C["items"] is not None and not force:
        return _C["items"]
    out = dict(ITEM_FALLBACK)
    # Frozen releases contain the native name caches, not every Lua item shard.
    for filename in ("bag_itemdb_cache.json", "gamedata_cache.json"):
        try:
            with open(os.path.join(HERE, filename), encoding="utf-8") as stream:
                cached = json.load(stream).get("items", {})
            for identity, row in cached.items():
                if isinstance(row, dict) and isinstance(row.get("name"), str) and row["name"]:
                    out[int(identity)] = row["name"]
        except (OSError, ValueError, TypeError, AttributeError):
            continue
    d = cfg_dir()
    if not d:
        _C["items"] = out
        return out
    # ★ 主表 + 分表
    names = ["item_data.lua"] + [
        "item_data%d.lua" % i for i in range(1, 15)]
    for fn in names:
        p = os.path.join(d, fn)
        if not os.path.exists(p):
            continue
        try:
            with open(p, encoding="utf-8", errors="replace") as stream:
                t = stream.read()
        except Exception:
            continue
        # ★★★ 2026-10-19 修：`item_data*.lua` 的 `data_unit_table` 是
        #   **Lua 字符串数组**，不是 table：
        #   ```lua
        #   data_unit_table = {
        #       [703810] = [[{703810, "能量源晶", 700007, 9, 2, 4, ...}]],
        #       [10101]  = [[{10101, "實習列兵", ...}]],
        #   }
        #   ```
        #   第二个元素是 name（`name = base[2]`，见配置里的
        #   `Config.ItemData1.data_unit` 函数体）。
        #   ⇒ 用 `[bid] = [[{bid, "name"` 精确匹配。
        for m in re.finditer(
                r"\[(\d+)\]\s*=\s*\[\[\{?\1\s*,\s*\"([^\"]+)\"", t):
            try:
                bid = int(m.group(1))
            except Exception:
                continue
            # ★ 配置表权威 ⇒ 覆盖兜底值（之前是 `if bid not in out`，
            #   导致兜底写错名时真名进不来）
            out[bid] = m.group(2)
    _C["items"] = out
    return out


def item_name(bid, default=None):
    """★ 道具 ID -> 中文名。"""
    d = load_items()
    try:
        b = int(bid)
    except Exception:
        return default or str(bid)
    return d.get(b) or (default or f"道具{b}")


# ---------------- 伙伴 ----------------
CAMP_NAME = {1: "冰海軍", 2: "熔岩團", 3: "暴風隊", 4: "光", 5: "暗", 0: "?"}


def camp_name(c):
    try:
        return CAMP_NAME.get(int(c), str(c))
    except Exception:
        return str(c)


def load_partners(force=False):
    """★ 解析 `partner_data.lua` 的 `data_partner_base`（进程级缓存）。

    Returns:
        `{bid: {"name", "camp", "init_star", "hero_pos", "type", "pos_type"}}`
    """
    if _C["partners"] is not None and not force:
        return _C["partners"]
    out = {}
    d = cfg_dir()
    p = os.path.join(d, "partner_data.lua") if d else ""
    if not p or not os.path.exists(p):
        _C["partners"] = out
        return out
    try:
        t = open(p, encoding="utf-8", errors="replace").read()
    except Exception:
        _C["partners"] = out
        return out
    i = t.find("data_partner_base = {")
    if i < 0:
        _C["partners"] = out
        return out
    # ★ 只扫 base 段（后面还有 attr/lev 等大段）
    j = t.find("data_partner_attr", i)
    seg = t[i: j if j > i else i + 800000]
    for m in re.finditer(
            r"\[(\d+)\]\s*=\s*\{bid=(\d+),\s*name=\"([^\"]+)\",\s*"
            r"type=(\d+),\s*pos_type=(\d+),\s*camp_type=(\d+),\s*"
            r"break_id=(\d+)[^}]*?(?:init_star=(\d+))?[^}]*?"
            r"(?:hero_pos=\"([^\"]*)\")?", seg):
        try:
            bid = int(m.group(2) or m.group(1))
        except Exception:
            continue
        out[bid] = {
            "name": m.group(3),
            "type": int(m.group(4) or 0),
            "pos_type": int(m.group(5) or 0),
            "camp": int(m.group(6) or 0),
            "break_id": int(m.group(7) or 0),
            "init_star": int(m.group(8) or 0),
            "hero_pos": m.group(9) or "",
        }
    _C["partners"] = out
    return out


def partner_base(bid, default=None):
    """★ 伙伴 bid -> {name, camp, ...}。"""
    d = load_partners()
    try:
        b = int(bid)
    except Exception:
        return default or {}
    return d.get(b) or (default or {})


def partner_name(bid, default=None):
    b = partner_base(bid)
    return b.get("name") or (default or f"夥伴{bid}")


def pokedex():
    """★ 全伙伴图鉴（按 bid 升序）。"""
    d = load_partners()
    return [dict(bid=k, **v) for k, v in sorted(d.items())]


# ---------------- 只读拉取 ----------------
def _frame_latest(r, cmd):
    """★ 从 `cli.frames`（`[(cmd, body), ...]` 元组列表）取指定命令**最新**一份。

    权威依据：`task_feature.RShim.assets` 原文
    ```python
    for c, d in self.cli.frames:
        if c == 10302:
            latest = d      # 取最新，不是第一个
    ```
    ★ `frames` 里 body 可能是 bytes，需要 `cli.codec.decode(cmd, body)`。
    ★ 这也是 `10301`/`10302`/`10306` 的**唯一正确读法** ——
      这三个都是进服时服务端主动推送，`r.send()` 会返回 None。
    """
    cli = getattr(r, "cli", None)
    if cli is None:
        return {}
    try:
        frames = getattr(cli, "frames", None) or []
        latest = None
        for item in frames:
            try:
                c, d = item[0], item[1]
            except Exception:
                continue
            if c == cmd:
                latest = d
        if latest is None:
            return {}
        if isinstance(latest, dict):
            return latest
        try:
            return cli.codec.decode(cmd, latest) or {}
        except Exception:
            return {}
    except Exception:
        return {}


def assets(r):
    """10302 资产/资源。

    ★★★ 关键（踩过）：`10302` 是**进服时服务端主动推送**的，
       `r.send(10302, {})` 会返回 **None**（实测 3 次全 None）。
       必须用 `r.assets()` —— 它扫 `cli.frames` 里最新那份 10302。

       权威注释（`task_feature.RShim.assets`）：
       > · `10300` **不会**让服务端重推 `10302`（实测发 3 次 0 推送）
       > · 所以必须扫 `cli.frames` 取**最新**那份 10302（权威值）
    """
    try:
        return (r.assets(refresh=True) or {})
    except Exception:
        try:
            return (r.assets() or {})
        except Exception:
            return {}


def role_info(r):
    """10301 角色基础信息。

    ★ 同 `10302`：也是进服推送，用 frames 缓存读。
    """
    # ★★★ `cli.frames` 是 **[(cmd, body), ...] 元组列表**（不是 dict）
    #   权威读法见 `task_feature.RShim.assets`：
    #     for c, d in self.cli.frames: if c == 10302: latest = d
    d = _frame_latest(r, 10301)
    if d:
        return d
    try:
        return (r.send(10301, {}, secs=8) or {})
    except Exception:
        return {}


def power(r):
    """战力。

    ★★★ 2026-10-19 实测：
      `10306` 纯推送 ⇒ `r.send` 恒 None（frames 里也没有）
      **`20281`（竞技场排行榜）会带自己的 `power`**，实测 25,076,423
      `26214` 也带同一值 ⇒ 两个都试，取到就用

    Returns:
        `{"power": int, "max_power": int|None, "src": "20281"|...}`
    """
    for cmd in (20281, 26214, 10306):
        try:
            d = r.send(cmd, {}, secs=9) or {}
        except Exception:
            continue
        if isinstance(d, dict) and d.get("power"):
            return {"power": d.get("power"),
                    "max_power": d.get("max_power"),
                    "src": str(cmd)}
    d = _frame_latest(r, 10306)
    if d:
        return {"power": d.get("power"), "max_power": d.get("max_power"),
                "src": "frames10306"}
    return {"power": None, "max_power": None, "src": ""}


def bag(r, which="bag"):
    """10500 背包 / 10501 仓库1 / 10502 仓库2。"""
    cmd = {"bag": 10500, "store1": 10501, "store2": 10502}.get(which, 10500)
    d = r.send(cmd, {}, secs=11) or {}
    lst = d.get("item_list") or []
    out = []
    for it in lst:
        if not isinstance(it, dict):
            continue
        bid = it.get("base_id") or it.get("bid")
        out.append({
            "base_id": bid,
            "name": item_name(bid),
            "quantity": it.get("quantity") or it.get("num") or 0,
            "raw": it,
        })
    out.sort(key=lambda x: -(x.get("quantity") or 0))
    return {"volume": d.get("volume"), "open_times": d.get("open_times"),
            "items": out, "raw": d}


def partners(r, merge=True):
    """11000 伙伴列表（合并配置表名字/阵营）。"""
    d = r.send(11000, {}, secs=11) or {}
    lst = d.get("partners") or []
    out = []
    for p in lst:
        if not isinstance(p, dict):
            continue
        row = dict(p)
        if merge:
            b = partner_base(p.get("bid"))
            row["name"] = b.get("name") or p.get("name") or ""
            row["camp"] = b.get("camp") or p.get("camp") or 0
            row["camp_name"] = camp_name(row["camp"])
            row["hero_pos"] = b.get("hero_pos") or ""
        else:
            row["camp_name"] = camp_name(p.get("camp"))
        out.append(row)
    out.sort(key=lambda x: -(x.get("power") or 0))
    return {"num": d.get("num"), "buy_num": d.get("buy_num"),
            "partners": out, "raw": d}


def ladder(r):
    """24309 跨服天梯榜。"""
    d = r.send(24309, {}, secs=12) or {}
    p = r.send(24300, {}, secs=10) or {}
    return {"rank": d.get("rank") or p.get("rank"),
            "best_rank": d.get("best_rank") or p.get("best_rank"),
            "can": p.get("can_combat_num"),
            "list": d.get("rank_list") or [], "raw": d}


def cross_arena(r):
    """25601 跨服竞技对手。"""
    d = r.send(25601, {}, secs=11) or {}
    return {"list": d.get("f_list") or [], "raw": d}


def player_info(r, rid, srv_id):
    """10315 玩家详情。"""
    return (r.send(10315, {"rid": int(rid), "srv_id": str(srv_id)},
                   secs=11) or {})


def summary(bot, log=None):
    """★ 一次拉全套概览（给主窗口顶部用）。"""
    import task_feature as TF
    r = TF.make_r(bot, log or (lambda s: None))
    a = assets(r)
    ri = role_info(r)
    pw = power(r)
    # ★★★ 2026-10-19 修正（用户指正「energy 我记得是可以超过最大值的吧」）
    #
    #   核实结果：
    #     `dungeon_data.lua` 配置写死 `["energy_max"] = {val=10000}`

    #     ⇒ `energy_max` 是**服务端按等级/VIP/道具动态算的**，
    #        且 `energy` **可以超过** `energy_max`（吃体力药/邮件奖励会溢出）
    #     ⇒ 面板显示时要：
    #        ① `>=` 上限时标「满」
    #        ② `>` 上限时标「★超上限（不回复，快用）」
    _e = a.get("energy")
    _em = a.get("energy_max")
    _over = bool(_e is not None and _em is not None and _e > _em)
    _full = bool(_e is not None and _em is not None and _e >= _em)
    return {
        "name": ri.get("name"), "lev": ri.get("lev") or a.get("lev"),
        "vip": ri.get("vip_lev"), "power": pw.get("power"),
        "gold": a.get("gold"), "coin": a.get("coin"),
        "energy": _e, "energy_max": _em,
        "energy_over": _over,       # ★ 超上限
        "energy_full": _full,       # ★ 已满（不自然回复）
        "activity": a.get("activity"),
    }


if __name__ == "__main__":
    print("=" * 68)
    print("★ game_data 自检")
    print("=" * 68)
    print(f"  配置目录: {cfg_dir() or '（未找到）'}")
    it = load_items()
    print(f"  道具名表: {len(it)} 条")
    print(f"    3 -> {item_name(3)} / 1 -> {item_name(1)} / "
          f"10004 -> {item_name(10004)}")
    pd = load_partners()
    print(f"  伙伴图鉴: {len(pd)} 条")
    import collections
    c = collections.Counter(v.get("camp") for v in pd.values())
    print(f"    阵营分布: { {camp_name(k): v for k, v in sorted(c.items())} }")
    for bid in sorted(pd)[:5]:
        v = pd[bid]
        print(f"    {bid} {v['name']:<12} {camp_name(v['camp'])} "
              f"{v['init_star']}★ {v.get('hero_pos') or ''}")
