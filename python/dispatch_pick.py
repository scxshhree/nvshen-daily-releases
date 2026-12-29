"""★ 派遣：订单选择 + 自动刷新引擎。


> 「派遣里面的自动接任务，改成用户可选项，让用户自定义接什么任务，
>   什么接什么不接，再加一个自动刷新的按钮，和指定任务联动一下，
>   自动刷新至派遣的体力值清空（或需要花费钻石）就不刷新了」

## 实现三件事

① **用户可选项**：列出全部 86 种订单，用户勾选「接哪些 / 不接哪些」
② **自动刷新**：刷到「出现用户要的订单」为止，但**两个停止条件**：
     · 情报（体力）不足以再派一单（每单 2000）
     · 下一次刷新要**花钻石**（免费次数用完 + 道具用完）
③ **指定任务联动**：刷新是为了「刷出用户勾的那些订单」

## 刷新花费规则（`voyage_main_window.lua:refreshBtnStatus`）

```
① free_times < refresh_config.free_times   → 免费（★ 免费 2 次）
② 背包有道具 10002（★ 刷新券）              → 消耗道具，免费刷
③ coin_times < refresh_config.all_times     → 花元宝（30 钻）★ 停止点
④ 都超了                                     → 不能刷新
```

## ★★ 用户指出的两点（我原来搞错/漏了）

用户原话：
> 「派遣里面有个**刷新券**，有那个道具就可以免费刷新，
>   如果是**黑市**刷新的话，刷完 **5 次免费**就要花钻石了」

⇒ ① **派遣**：有「刷新券」（道具 10002）就**免费刷** ——
      不是只有 2 次免费！有券就能一直刷（已实现在 `refresh_decision`）
  ② **黑市**：免费 **5 次**，第 6 次才花钻石（★ 见 `probe_blackshop.auto_buy`）
"""
import json
import os
import sys
import time

sys.stdout.reconfigure(encoding="utf-8") if sys.stdout else None

# 每单消耗的情报（`ORDER[bid].expend = [[7, 2000]]`，物品 7 = 情报）
ENERGY_PER_ORDER = 2000

# 刷新消耗的道具 bid（`shipping_data.data_const.refresh_cost = {{10002,1}}`）
REFRESH_ITEM_BID = 10002

# 品质名
QUALITY_NAME = {0: "普通", 1: "精良", 2: "稀有", 3: "史诗",
                4: "传说", 5: "不朽"}


def order_table():
    """拿全部订单配置（86 种）。"""
    try:
        import probe_dispatch as PD
        return PD.ORDER or {}
    except Exception:
        return {}


def order_rows():
    """给 GUI 用的订单清单：按品质→id 排序。"""
    o = order_table()
    rows = []
    for bid, v in o.items():
        if not isinstance(v, dict):
            continue
        rows.append({
            "bid": bid,
            "name": v.get("name") or f"订单{bid}",
            "quality": v.get("quality", 0),
            "need_time": v.get("need_time", 0),
            "award": v.get("award") or [],
            "expend": v.get("expend") or [],
            "condition": v.get("condition") or [],
            "limit_num": v.get("limit_num", 0),
        })
    rows.sort(key=lambda x: (-x["quality"], x["bid"]))
    return rows


def hours_of(sec):
    try:
        return int(sec) / 3600.0
    except Exception:
        return 0.0


def refresh_state(info, vip_lev=None):
    """根据 23800 回包判断「下一次刷新要不要花钱」。

    ★★ 真实配置（`config/shipping_data.lua data_refresh`，16 个 VIP 档位
       **完全相同**）：
    ```
        [n] = {vip_lev=n, all_times=9999, expend={{3,30}}, free_times=2}
    ```
    ⇒ 免费刷新 **2** 次；之后每次花 **30 钻石**（物品 3 = 鑽石）。

    ★★★ 实测确认（花了 30 钻做的对照实验）：
        `23800.free_times` 是「**今天已用**的免费次数」，**不是剩余**！

        **决定性证据**（`game/voyage/voyage_model.lua:21-22` 的字段注释）：
        ```lua
        self.free_times = 0   -- 今日已經免費刷新次數      ← 「已经」= 已用
        self.coin_times = 0   -- 今日已經元寶刷新次數
        ```
        客户端判定（`voyage_main_window.lua:221`）：
        ```lua
        local free_count = refresh_config.free_times      -- 配置上限 = 2
        if free_times < free_count then  -- 免費刷新
        ```
        ⇒ `free_times=2` 时 `2 < 2` 为假 ⇒ 不免费。

        实测印证：`free_times=2` 时发 23804 → `coin_times 11→12`（付费了）。

        ⇒ 判定必须写 `free_used < free_max`。
          ★ 我中途一度改成 `free_left > 0`（理解反了），
            结果连刷 10 次，`coin_times` 涨到 12（约 360 钻）。已改回。

    返回 dict:
        free_used    今日**已用**免费次数（服务端值）
        free_left    剩余免费次数（= free_max - free_used，仅供显示）
        free_max     免费上限（2）
        coin_used    已用钻石刷新次数
        can_free     还能免费刷（free_used < free_max）
        can_item     有道具可刷（由调用方填 bag 里的 10002 数量）
        cost_coin    下次要花钻石
        cost_num     每次花多少钻（30）
        stop         是否该停止刷新
        why          停止原因
    """
    info = info or {}
    free_used = int(info.get("free_times") or 0)     # ★ 已用，不是剩余
    coin_used = int(info.get("coin_times") or 0)

    free_max = 2
    coin_max = 9999
    cost_num = 30          # expend = {{3, 30}}，物品 3 = gold（鑽石）
    try:
        import probe_dispatch as PD
        cfg = getattr(PD, "REFRESH_CFG", None)
        if isinstance(cfg, dict):
            free_max = int(cfg.get("free_times") or free_max)
            coin_max = int(cfg.get("all_times") or coin_max)
            exp = cfg.get("expend") or []
            if exp and isinstance(exp[0], (list, tuple)) and len(exp[0]) >= 2:
                cost_num = int(exp[0][1])
    except Exception:
        pass

    can_free = free_used < free_max
    cost_coin = (not can_free) and (coin_used < coin_max)
    stop = not can_free and cost_coin      # ★ 要花钻石 ⇒ 停

    why = ""
    if stop:
        why = (f"下次刷新要花 {cost_num} 鑽石"
               f"（免费 {free_used}/{free_max} 已用）")
    elif not can_free and not cost_coin:
        why = "刷新次数已用尽"

    return {
        "free_used": free_used, "free_left": max(0, free_max - free_used),
        "free_max": free_max,
        "coin_used": coin_used, "coin_max": coin_max,
        "can_free": can_free, "cost_coin": cost_coin,
        "cost_num": cost_num,
        "stop": stop, "why": why,
    }


def item_count(r, bid=REFRESH_ITEM_BID):
    """★ 查背包里有多少个刷新道具（10002）。

    ★ 为什么需要：刷新有三条路（免费 → **道具** → 钻石）。
      如果背包有道具，服务端会**优先消耗道具**，不花钻石 ⇒
      这时**不该停**（用户没损失钻石）。

    ⇒ 有道具时 `stop_on_coin` 不生效（可以继续刷）。
    """
    try:
        for cmd in (10500, 10501, 10502, 10503):
            d = r.send(cmd, {}, secs=6)
            for it in ((d or {}).get("item_list") or []):
                if isinstance(it, dict) and int(it.get("base_id") or 0) == bid:
                    return int(it.get("quantity") or 0)
    except Exception:
        pass
    return 0


def refresh_decision(info, r=None, stop_on_coin=True, check_item=True):
    """★ 综合判定「还能不能免费/不花钱地刷新」。

    ## ★★★ 三条路（权威：客户端原文，**有道具这条路**）
        `game/voyage/view/voyage_main_window.lua:214-250` 的
        `refreshBtnStatus()` 就是这个顺序：
        ```lua
        if free_times < free_count then ... "免費刷新" ... return  -- ① 免费
        local count = ...:getItemNumByBid(self.cost_item_bid)
        if count >= self.cost_item_num then ... "N 刷新" ... return -- ② ★ 道具
        local coin_times = model:getCoinTimes()
        if coin_times < coin_count then ... "<num> 刷新" ... return -- ③ 元宝
        ```

        道具消耗（`config/shipping_data.lua` 原文）：
        ```lua
        ["refresh_cost"] = {key="refresh_cost", val={{10002,1}},
                            desc="道具刷新消耗"},   -- ★ 情報收集器 × 1
        ["refresh_free_count"] = {val=2, desc="免費刷新次數"},
        ```

        `item_data1.lua`：`[10002] = "情報收集器"`（C 端名）

    ## ★ 纠正我上轮的错误
        上轮我看到 `data_refresh` 只有 `expend={{3,30}}`，
        就断定「没有道具这条路」，把默认改成 `check_item=False`。**错了。**
        真服「花了 120 钻」的原因是：**我一次性连发很多次 23804，
        把 758 个情報收集器刷完后**才落到元宝档 ⇒ 扣了元宝。

        用户指正原文：
        > 「花120钻石那个道具也有的，你没找对，你去找找映射啥的，
        >   C端道具名叫"情报收集器"用这个拿来刷新的」

    ⇒ 默认恢复 `check_item=True`（有道具就用道具，不花元宝）。

    返回 refresh_state 的 dict，另加 `can_item` / `item_num`。
    """
    st = refresh_state(info)
    st["can_item"] = False
    st["item_num"] = None
    if not st["can_free"] and check_item and r is not None:
        n = item_count(r)
        st["item_num"] = n
        if n > 0:
            st["can_item"] = True
            st["stop"] = False          # ★ 有道具 ⇒ 不花钻石 ⇒ 不用停
            st["why"] = f"消耗道具 {REFRESH_ITEM_BID} x1（还有 {n} 个）"
    return st


def energy_state(assets, need=ENERGY_PER_ORDER):
    """情报够不够再派一单。"""
    a = assets or {}
    e = a.get("energy")
    if e is None:
        return {"energy": None, "enough": True, "why": ""}
    enough = int(e) >= need
    return {"energy": int(e), "need": need, "enough": enough,
            "why": "" if enough else f"情报不足（{e}/{need}）"}


def fresh_energy(r, log=None, tag=""):
    """★★ 取**最新的**情报值（不是缓存）。

    ★ 为什么需要（实测踩坑）：
        `r.assets()` 读的是**帧缓存**里的 10302。
        派单会扣情报，但服务端不一定主动推 10302 ⇒
        `assets()` 还是旧值 ⇒ 循环误判「情报还够」而多跑几轮。
        实测：派了 6 单（应扣 12000），但 `assets().energy` 一点没变。

    ⇒ 先发 `10300` 强制服务端回一帧 10302，再读。
    """
    try:
        r.send(10300, {}, secs=6)
        time.sleep(0.6)
    except Exception:
        pass
    a = r.assets() or {}
    e = a.get("energy")
    if log and tag:
        log(f"      {tag} 情报 = {e}")
    return a



# ================================================================
# ★★★ 稀有度（权威：`game/voyage/voyage_const.lua` 原文）
#
# ```lua
# VoyageConst.Order_Rarity = {
#   Normal = 0, Excellent = 1, Uncommon = 2,
#   Epic = 3, Legend = 4, Eternity = 5,
# }
# VoyageConst.Order_Rarity_Color = {
#   [0] = cc.c3b(66,75,84)     -- 灰
#   [1] = cc.c3b(35,119,1)     -- ★ 绿
#   [2] = cc.c3b(6,79,147)     -- 蓝
#   [3] = cc.c3b(126,6,147)    -- 紫
#   [4] = cc.c3b(147,86,6)     -- ★ 金
#   [5] = cc.c3b(161,1,1)      -- ★ 红
# }
# ```
RARITY = {
    0: ("普通", "灰"),
    1: ("精良", "★绿"),
    2: ("稀有", "蓝"),
    3: ("史诗", "紫"),
    4: ("传说", "★金"),
    5: ("不朽", "★红"),
}
RARITY_NORMAL = 0
RARITY_GREEN = 1        # ★ 绿
RARITY_BLUE = 2         # ★ 蓝（用户要求：蓝色以上才接）
RARITY_PURPLE = 3       # ★ 紫
RARITY_GOLD = 4         # ★ 金
RARITY_RED = 5          # ★ 红

# ★ 钻石的物品 id（`item_data1.lua`：[3] = "鑽石"）
ITEM_DIAMOND = 3


def is_diamond(row):
    """★ 该订单的奖励里有没有**钻石**（item 3）。"""
    for a in (row.get("award") or []):
        if isinstance(a, (list, tuple)) and a and a[0] == ITEM_DIAMOND:
            return True
    return False


def diamond_amount(row):
    """★ 该订单给多少钻石（没有则 0）。"""
    for a in (row.get("award") or []):
        if isinstance(a, (list, tuple)) and len(a) >= 2 \
                and a[0] == ITEM_DIAMOND:
            return int(a[1] or 0)
    return 0


def default_want_ids(cfg_dir=None):
    """★★★ **默认选单**（按用户要求）。

    > 「特化一下，派遣拿钻石刷钻石，只要蓝色以上的钻石，
    >   其他任何东西都不要，除了刷到红色任务，
    >   金色的非钻石任务也不要了」

    ## 新规则（实测命中 17 条 / 全池 86 条）
    ```
    ① 品质 >= **稀有（蓝，2）** 且含**钻石** ⇒ 接
       蓝 40~60 / 紫 120 / 金 300 / 红 600
    ② 品质 == **不朽（红，5）** ⇒ **不限奖励全接**
    ③ 品质 == 传说（金，4） **且不含钻石** ⇒ **不接**（新增）
    ④ 品质 0/（灰）/１（绿） ⇒ 不接（绿钻也不要）
    ```

    ## 为什么去掉绿钻 + 金非钻
    用户明确说「只要蓝色以上的钻石」、「金色的非钻石不要」。
    绿钻只有 20/30 钻，占用派遣位不划算；
    金非钻虽然品质高，但给的是材料而非钻石，不符合「刷钻石」目标。

    Returns:
        `(want_ids, info)` —— `want_ids` 是 `set(bid)`，
        `info` 是 `{diamond: [...], gold: [...], red: [...]}`
    """
    rows = order_rows()
    want = set()
    info = {"diamond": [], "gold": [], "red": []}
    for r in rows:
        bid = r.get("bid")
        q = r.get("quality") or 0
        d = diamond_amount(r)
        # ② 红（5）不限奖励全接（比①优先，先判）
        if q == RARITY_RED:
            want.add(bid)
            info["red"].append((bid, q, d, r.get("name")))
            continue
        # ① 蓝色（2）及以上 + 钻石
        if d > 0 and q >= RARITY_BLUE:
            want.add(bid)
            info["diamond"].append((bid, q, d, r.get("name")))
            continue
        # ③ 金（4）非钻石 ⇒ 不接（记录供排查）
        if q == RARITY_GOLD and d == 0:
            info.setdefault("gold_skip", []).append(
                (bid, q, d, r.get("name")))
    return want, info


def default_block_ids():
    """★ 默认**不接**的（普通品质的钻石订单 —— 收益太低）。

    用户说「剩下的就是绿色及以上的钻石」⇒ 普通(0) 的 10/15 钻**不接**。
    """
    rows = order_rows()
    out = set()
    for r in rows:
        q = r.get("quality") or 0
        if q == RARITY_NORMAL and diamond_amount(r) > 0:
            out.add(r.get("bid"))
    return out

def match_orders(order_list, want_ids, block_ids=None, quality_min=0):
    """按用户的「接/不接」清单过滤可接订单。

    want_ids 空 = 不限制（只要品质够就接）
    block_ids = 明确不接的
    """
    want = set(int(x) for x in (want_ids or []) if str(x).strip())
    block = set(int(x) for x in (block_ids or []) if str(x).strip())
    out = []
    for o in (order_list or []):
        if not isinstance(o, dict):
            continue
        if o.get("status") != 1:            # 1 = 未接取
            continue
        bid = o.get("order_bid")
        if bid in block:
            continue
        if want and bid not in want:
            continue
        q = (order_table().get(bid) or {}).get("quality", -1)
        if q < quality_min:
            continue
        out.append(o)
    out.sort(key=lambda o: -(order_table().get(o.get("order_bid"))
                             or {}).get("quality", 0))
    return out


def auto_refresh_until(r, log, want_ids, block_ids=None, quality_min=0,
                       assets=None, max_rounds=20, stop_on_coin=True,
                       dry=False, do_dispatch=None):
    """★★ 自动刷新到「出现用户要的订单」为止（**只刷，不派**）。

    ★ 两个停止条件（用户要求）：
        ① 情报（体力）不足以再派一单
        ② 下一次刷新要花钻石

    返回 {refreshes, orders, stopped_by, info}
    """
    out = {"refreshes": 0, "orders": [], "stopped_by": "", "info": None}
    if dry:
        out["stopped_by"] = "dry_run"
        return out

    for i in range(max(0, max_rounds)):
        # ---- 查当前列表 ----
        info = r.send(23800, {}, secs=8)
        if not info:
            out["stopped_by"] = "23800 无回包"
            return out
        out["info"] = info
        orders = info.get("order_list") or []

        # ---- 有符合的就不用刷了 ----
        hit = match_orders(orders, want_ids, block_ids, quality_min)
        if hit:
            out["orders"] = hit
            out["stopped_by"] = f"刷到 {len(hit)} 个符合条件的订单"
            return out

        # ---- 停止条件①：情报不够 ----
        es = energy_state(assets if assets is not None else (r.assets() or {}))
        if not es["enough"]:
            out["stopped_by"] = es["why"]
            return out

        # ---- 停止条件②：下次刷新要花钻石 ----
        rs = refresh_state(info)
        if stop_on_coin and rs["stop"]:
            out["stopped_by"] = rs["why"]
            return out
        if not rs["can_free"] and not rs["cost_coin"]:
            out["stopped_by"] = rs["why"] or "刷新次数用尽"
            return out

        # ---- 刷新 ----
        log(f"    [刷新 #{i+1}] 剩余免费 {rs['free_left']}/{rs['free_max']}"
            + ("（★ 下次要花钻石）" if rs["cost_coin"] else ""))
        d = r.send(23804, {}, secs=8)
        out["refreshes"] += 1
        if not d:
            out["stopped_by"] = "23804 无回包"
            return out
        time.sleep(1.2)

    out["stopped_by"] = f"刷了 {max_rounds} 次仍未出现符合条件的订单"
    return out


def refresh_and_dispatch_loop(r, log, want_ids, block_ids=None,
                              quality_min=0, max_orders=3, max_rounds=30,
                              stop_on_coin=True, dry=False,
                              dispatch_fn=None, sleep=1.2):
    """★★★ 边刷边派：循环「刷新 → 筛选 → 派单」，直到**情报清空**或**要花钻石**。


    > 「再加一个自动刷新的按钮，和指定任务联动一下，
    >   **自动刷新至派遣的体力值清空（或需要花费钻石）就不刷新了**」

    ⇒ 语义是「**一直刷+一直派，直到体力用光**」，
      而不是「刷到一个好订单就停」。

    ## 循环

    ```
    while True:
        ① 情报 < 2000        → 停（体力清空）
        ② 下次刷新要花钻石    → 停（免费 2 次用完）
        ③ 查列表 → 筛出「用户要的」→ 能派的都派掉
        ④ 派完还有情报 & 还能免费刷 → 刷新一次，回到 ③
    ```

    dispatch_fn(r, order) 应返回 True/False（派单成功与否）。
    不传就用内置的（调 probe_dispatch 的 pick_partners + 23802）。

    返回 {dispatched, refreshes, stopped_by, rounds}
    """
    out = {"dispatched": [], "refreshes": 0, "stopped_by": "", "rounds": 0}
    if dry:
        out["stopped_by"] = "dry_run"
        return out

    used_partners = set()
    for i in range(max(0, max_rounds)):
        out["rounds"] = i + 1

        # ---- 停止条件①：情报（体力）不够再派一单 ----
        # ★ 用 fresh_energy（发 10300 强制刷新），否则读到的是缓存旧值
        es = energy_state(fresh_energy(r, log, f"[轮{i+1}]"))
        if not es["enough"]:
            out["stopped_by"] = es["why"] + "（体力已清空）"
            return out

        # ---- 查列表 ----
        info = r.send(23800, {}, secs=8)
        if not info:
            out["stopped_by"] = "23800 无回包"
            return out
        orders = info.get("order_list") or []

        # ---- 筛出「用户要的」并派掉 ----
        hit = match_orders(orders, want_ids, block_ids, quality_min)
        # 已在其它订单里的伙伴不能重复用
        for o in orders:
            for a in (o.get("assign_ids") or []):
                if isinstance(a, dict) and a.get("partner_id"):
                    used_partners.add(a["partner_id"])

        # 情报够派几单（每单 2000）
        e_now = es.get("energy")
        room = max_orders
        if e_now is not None:
            room = min(room, int(e_now) // ENERGY_PER_ORDER)
        todo = hit[:max(0, room)]
        if not todo:
            log(f"    [轮{i+1}] 没有符合「你要的」订单"
                f"（列表 {len(orders)} 个）")

        for o in todo:
            oid, bid = o.get("order_id"), o.get("order_bid")
            try:
                if dispatch_fn is not None:
                    ok = bool(dispatch_fn(r, o))
                else:
                    ok = _default_dispatch(r, o, used_partners, log)
            except Exception as e:
                log(f"    ✗ 派 {oid} 异常 {type(e).__name__}: {e}")
                ok = False
            if ok:
                out["dispatched"].append({"order_id": oid,
                                          "order_bid": bid})
                log(f"    ✔ 派出 order_id={oid} bid={bid}")
            time.sleep(sleep)

        # ---- 派完再看：情报还够吗（同样要取新值）----
        es2 = energy_state(fresh_energy(r, log))
        if not es2["enough"]:
            out["stopped_by"] = es2["why"] + "（体力已清空）"
            return out

        # ---- 停止条件②：下次刷新要花钻石（除非有道具）----
        # ★ 用 refresh_decision：它会检查背包里的道具 10002，
        #   有道具就能继续刷（不花钻石）⇒ 不该停。
        # ★★★ 三条路：免费 → **道具 10002（情報收集器）** → 元宝
        #   （权威：`voyage_main_window.lua:214-250` refreshBtnStatus）
        #   有道具就用道具（不花元宝）；都没了才停（stop_on_coin）
        rs = refresh_decision(info, r, stop_on_coin=stop_on_coin,
                              check_item=True)
        if stop_on_coin and rs["stop"]:
            out["stopped_by"] = rs["why"]
            return out
        # ★★★ 允许花钻时（`stop_on_coin=False`）**继续刷**（用户要求）
        #

        #   > 「不是说默认就花一丢丢钻石，拿到活跃度先吗」
        #   ⇒ 免费 + 道具都用完时，**花 30 钻刷一次**，把活跃度拿到手。
        #   ⇒ 只有 `stop_on_coin=True`（默认保守）才停。
        if not rs["can_free"] and not rs.get("can_item"):
            if stop_on_coin:
                out["stopped_by"] = rs["why"] or "刷新次数用尽"
                return out
            # ★ 花钻继续（日志里明确标出来，用户能看到花了多少）
            log(f"    [轮{i+1}] ⚠️ 花钻刷新（{rs.get('cost_num') or 30} 钻）"
                f"—— stop_on_coin=False 已授权")

        # ---- 刷新，进入下一轮 ----
        tag = ("免费" if rs["can_free"]
               else (f"道具×1" if rs.get("can_item") else "★花钻"))
        log(f"    [轮{i+1}] 刷新（{tag}，剩余免费 {rs['free_left']}/"
            f"{rs['free_max']}）")
        if not r.send(23804, {}, secs=8):
            out["stopped_by"] = "23804 无回包"
            return out
        out["refreshes"] += 1
        time.sleep(sleep)

    out["stopped_by"] = f"跑满 {max_rounds} 轮"
    return out


def _default_dispatch(r, order, used, log):
    """默认派单：自动挑伙伴 → 23802。"""
    try:
        import probe_dispatch as PD
    except Exception:
        return False
    oid, bid = order.get("order_id"), order.get("order_bid")
    try:
        partners = PD.Dispatch(r, log).partners()
    except Exception:
        partners = []
    pids, why = PD.pick_partners(bid, partners, used, "power_asc")
    if not pids:
        log(f"    ✗ {bid} 选伙伴失败: {why}")
        return False
    d = r.send(23802, {"order_id": oid,
                       "assign_ids": [{"partner_id": p} for p in pids]},
               secs=8)
    ok = bool(d) and d.get("flag") in (1, 256)
    if ok:
        used.update(pids)
    else:
        log(f"    ✗ 23802 失败: {d}")
    return ok
