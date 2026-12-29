#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★★★★ 派遣（自動刷鑽石）—— 完整自動化，可進 GUI 一鍵日常。

## 用户要求（2026-10-22）
> 「那你不把补工会boos和派遣自动拿钻石加到我的gui的日常流程里吗，
>   这样以后就不用你调用了，完善到我以后开脱机，
>   勾选一键日常就可以做到完美的样子吧」

以及更早：
> 「派遣拿钻石刷钻石，只要蓝色以上的钻石，其他任何东西都不要，
>   除了刷到红色任务，金色的非钻石任务也不要了」
> 「没钻石了，记得领一下挂机的收益，做一下日常，然后特化一下」

## ★★★★★ 协议（`protos.json` 原文）

```
23800 {}                      -> {order_list:[{order_id, order_bid, status,
                                               end_time, assign_ids}],
                                  free_times, coin_times}
23801 {}                      -> 单条订单刷新推送
23802 {order_id, assign_ids}  -> {flag, msg}    ★★★ 派遣（assign_ids 是 [{partner_id}]）
23803 {order_id, type}        -> {flag, msg, order_id}   刷新单条
23804 {}                      -> {flag, msg}   刷新列表
23805 {}                      -> {flag}
23806 {}                      -> {flag, msg, order_list}   ★ 领奖（不带 order_id！）
```

## ★★★★ 我踩的 4 个坑

```
坑 1：23802 的 assign_ids 是 `[{partner_id}]` 数组，不是裸 id 列表
      ❌ {"assign_ids": [704, 2843, 4034]}
      ✅ {"assign_ids": [{"partner_id": 704}, ...]}

坑 2：派遣夥伴數必須等於 `limit_num`（不是随便几个）
      ❌ 派 3 个到 limit_num=2 的单 -> 「派遣夥伴數超出上限」
      ✅ 按 shipping_data 的 limit_num 精确派

坑 3：23806 领奖**不带参数**
      ❌ {"order_id": 8311} -> 「目前沒有可以領取的獎勵」
      ✅ {}

坑 4：free_times=0 / coin_times=0 时 23802 返回 None（无次数）
      ⇒ 不是协议错，是次数用完
```

## ★★★★★ 配置（`shipping_data.lua` 原文）

```lua
[10002] = {id=10002, name="貴族的家庭清潔", quality=0, limit_num=2,
           need_time=7200, award={{10401,2}}, condition={101,201},
           expend={{7,2000}}}
[10209] = {id=10209, name="污染源的研究", quality=2, limit_num=3,
           need_time=21600, award={{10401,6}}, condition={102,201,202},
           expend={{7,2000}}}
```

**⇒ `quality` = 品质（0普通 1绿 2蓝 3紫 4金 5红）**
**⇒ `limit_num` = 需要几个伙伴**
**⇒ `expend={{7,2000}}` = 花 2000 情报（`bid=7` = 派遣情报 = `10302.energy`）**
**⇒ `award={{item_id, num}}` = 奖励**

## ★ 用户的筛选规则（`dispatch_pick` 已实现）

```
quality >= 2（蓝/紫/金/红）且 award 包含钻石（bid 3）
红单(5) 不限奖励全接（稀缺）
金单(4) 非钻石不接
```

## ★ 完整流程

```
① hangji 领挂机奖励（bid=7 = 情报 2000+）  ← 必须有情报才能派
② 23806 先领一遍已完成订单的奖励
③ 23800 拿订单列表
④ 按 quality + 钻石筛单
⑤ 每单按 limit_num 派伙伴 → 23802
⑥ 次数不够 23804 刷新（用刷新券，不花钻）
```
"""
import os
import sys
import time

sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)

try:
    from paths import APP_DIR as HERE
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)

CMD_DISP_LIST = 23800
CMD_DISP_ONE = 23801
CMD_DISP_SEND = 23802       # ★ {order_id, assign_ids:[{partner_id}]}
CMD_DISP_REFRESH_ONE = 23803
CMD_DISP_REFRESH = 23804
CMD_DISP_ = 23805
CMD_DISP_CLAIM = 23806      # ★ 领奖（不带参数）

# ★ 品质（shipping_data.lua 的 quality）
Q_NORMAL = 0
Q_GREEN = 1
Q_BLUE = 2
Q_PURPLE = 3
Q_GOLD = 4
Q_RED = 5

Q_NAME = {0: "普通", 1: "綠", 2: "藍", 3: "紫", 4: "金", 5: "紅"}

# ★ 钻石类物品 id（award 里出现就是钻石单）
DIAMOND_IDS = {3}

# ★ 派遣情报（expend 里的 bid=7）
ITEM_ENERGY = 7
ENERGY_PER_ORDER = 2000


def _send(r, cmd, body=None, secs=10.0):
    try:
        return r.send(cmd, body or {}, secs=secs) or {}
    except Exception:
        return {}


def _legacy_load_orders_cfg():
    """★ 读 `shipping_data.lua` 的订单配置。

    Returns:
        `{order_bid: {"name":, "quality":, "limit_num":, "need_time":,
                      "award": [(id, num)], "expend": [(id, num)]}}`
    """
    import re as _re
    out = {}
    try:
        base = os.path.dirname(os.path.abspath(__file__))
        for cand in (os.path.join(base, "src_lua", "config", "shipping_data.lua"),
                     os.path.join(os.path.dirname(base), "src_lua", "config",
                                  "shipping_data.lua")):
            if not os.path.isfile(cand):
                continue
            txt = open(cand, encoding="utf-8", errors="replace").read()
            c = _re.sub(r"\s+", " ", txt)
            for m in _re.finditer(
                    r"\[(\d+)\] = \{id=(\d+), name=\"([^\"]*)\", quality=(\d+), "
                    r"limit_num=(\d+), need_time=(\d+), award=\{(\{[^}]*\})\}, "
                    r"condition=\{([^}]*)\}, expend=\{(\{[^}]*\})\}", c):
                bid = int(m.group(1))
                awards = [(int(a), int(b)) for a, b in
                          _re.findall(r"\{(\d+),(\d+)\}", m.group(7))]
                spends = [(int(a), int(b)) for a, b in
                          _re.findall(r"\{(\d+),(\d+)\}", m.group(9))]
                conds = [int(x) for x in
                         _re.findall(r"\d+", m.group(8)) if x]
                out[bid] = {"name": m.group(3), "quality": int(m.group(4)),
                            "limit_num": int(m.group(5)),
                            "need_time": int(m.group(6)),
                            "award": awards, "expend": spends,
                            "condition": conds}
            break
    except Exception:
        pass
    return out


# ★★★ 派遣條件（`shipping_data.lua` 的 `data_condition` 原文）
#   ```
#   100~109: partner_star    1~10 星
#   200: partner_camp_type=1  冰海軍
#   201: partner_camp_type=2  熔岩團
#   202: partner_camp_type=3  暴風隊
#   203: partner_camp_type=4  光
#   204: partner_camp_type=5  暗
#   ```
COND_STAR_BASE = 100
COND_CAMP_BASE = 200
COND_CAMP_OFFSET = 200      # 200 -> camp 1


def match_condition(cond_id, partner, pmap=None):
    """★ 單個條件匹配。"""
    star = int(partner.get("star") or 0)
    if COND_STAR_BASE <= cond_id < COND_STAR_BASE + 10:
        need = cond_id - COND_STAR_BASE + 1
        return star >= need
    if cond_id >= COND_CAMP_BASE:
        need_camp = cond_id - COND_CAMP_OFFSET + 1
        camp = 0
        if pmap:
            info = pmap.get(partner.get("bid")) or {}
            camp = int(info.get("camp") or 0)
        return camp == need_camp
    return True


def _legacy_pick_by_condition(partners, conds, need, used=None, pmap=None):
    """★★★ 按條件挑夥伴（滿足全部 `conds` + 數量 `need`）。

    策略：
      1. 先為每個條件找一個滿足的夥伴（戰力升序，省強力）
      2. 不足 `need` 就用任意夥伴補滿
    """
    used = used if used is not None else set()
    pmap = pmap or {}
    picked = []
    for cid in (conds or []):
        for p in partners:
            pid = p.get("partner_id")
            if not pid or pid in used or pid in picked:
                continue
            if match_condition(cid, p, pmap):
                picked.append(pid)
                break
    for p in partners:
        if len(picked) >= need:
            break
        pid = p.get("partner_id")
        if not pid or pid in used or pid in picked:
            continue
        picked.append(pid)
    return picked[:need]


def is_diamond_order(cfg):
    """★ 判断该单是不是钻石单。"""
    for aid, _num in (cfg.get("award") or []):
        if aid in DIAMOND_IDS:
            return True
    return False


def disp_info(r, log=None):
    """★ 23800 订单列表。"""
    d = _send(r, CMD_DISP_LIST, secs=10)
    if not d:
        return {"ok": False, "msg": "23800 无回包", "orders": []}
    out = {"ok": True, "orders": d.get("order_list") or [],
           "free": int(d.get("free_times") or 0),
           "coin": int(d.get("coin_times") or 0)}
    if log:
        log(f"  23800 订单 {len(out['orders'])} 个 "
            f"免费刷新 {out['free']} 金币刷新 {out['coin']}")
    return out


def disp_claim(r, log=None, dry=False):
    """Shared typed claim plus fresh order-disappearance confirmation."""
    log = log or (lambda s: None)
    from guildbox_runtime import run_dispatch_claim
    result = run_dispatch_claim(r, log, dry)
    log("  " + result.detail)
    return {"ok": result.ok, "msg": result.detail, "claimed": result.done,
            "replies": result.replies}


def disp_energy(r, log=None):
    """★ 读派遣情报（`10302.energy`）。"""
    try:
        a = r.assets(refresh=True) or {}
        e = int(a.get("energy") or 0)
        if log:
            log(f"  派遣情报 {e}/{ENERGY_PER_ORDER}")
        return e
    except Exception:
        return 0


def disp_partners(r, log=None):
    """★ 拿伙伴（战力升序，省强力伙伴）。"""
    d = {}
    for _ in range(3):
        d = _send(r, 11000, secs=14)
        if d.get("partners"):
            break
        time.sleep(1.0)
    ps = d.get("partners") or []
    ps.sort(key=lambda x: int(x.get("power") or 0))
    if log:
        log(f"  伙伴 {len(ps)} 个")
    return ps


def _legacy_disp_send(r, order, partners, used=None, log=None, dry=False):
    """★★★ 23802 派遣单。

    ## ★★★ 关键
    ```
    assign_ids = [{"partner_id": p}, ...]     ← 必须是 [{partner_id}] 数组
    数量必须 == limit_num                      ← 不能多也不能少
    ```
    """
    log = log or (lambda s: None)
    used = used if used is not None else set()
    oid = order.get("order_id")
    bid = order.get("order_bid")
    cfg = order.get("_cfg") or {}
    need = int(cfg.get("limit_num") or 0)
    if not need:
        return {"ok": False, "msg": "limit_num=0"}
    # ★★★ 2026-10-22：必須按 `condition` 挑夥伴
    #   實測：隨便派 3 人到 condition={102,201,202} 的單
    #        -> 「派遣條件未達成」
    #   condition 譯：102=1個3星以上，201=熔岩團(camp=2)，202=暴風隊(camp=3)
    conds = cfg.get("condition") or []
    pmap = {}
    try:
        import game_data as GD
        pmap = GD.load_partners()
    except Exception:
        pass
    picked = pick_by_condition(partners, conds, need, used=used, pmap=pmap)
    if len(picked) < need:
        return {"ok": False, "msg": f"夥伴不足（{len(picked)}/{need}）條件={conds}"}
    if dry:
        log(f"    (dry) 派 {bid} 用 {picked}")
        return {"ok": True, "msg": "(dry)", "pids": picked}
    d = _send(r, CMD_DISP_SEND,
              {"order_id": oid,
               "assign_ids": [{"partner_id": p} for p in picked]}, secs=12)
    ok = (d or {}).get("flag") in (1, 256)
    # ★★★ 2026-10-22：不管成功失敗都要加入 used
    #   實測：失敗後重試會一直用同一批人
    #        -> 「警戒士兵正在其它派遣隊伍中進行護送」
    used.update(picked)
    log(f"    23802 派 {bid}({Q_NAME.get(cfg.get('quality'), '?')}) "
        f"用{len(picked)}人 -> {'★' if ok else str((d or {}).get('msg'))[:18]}")
    return {"ok": ok, "msg": str((d or {}).get("msg") or ""), "pids": picked}


def _legacy_disp_refresh(r, log=None, dry=False):
    """★ 23804 刷新订单列表（用刷新券，不花钻）。"""
    log = log or (lambda s: None)
    if dry:
        return {"ok": True, "msg": "(dry)"}
    d = _send(r, CMD_DISP_REFRESH, {}, secs=10)
    ok = (d or {}).get("flag") in (1, 256)
    log(f"  23804 刷新 -> {'★' if ok else str((d or {}).get('msg'))[:18]}")
    return {"ok": ok, "msg": str((d or {}).get("msg") or "")}


def _legacy_dispatch_run(r, log=None, dry=False, quality_min=Q_BLUE,
                 max_orders=3, max_rounds=8, allow_refresh=True,
                 want_ids=None, only_diamond=True):
    """★★★★★ 派遣一条龙（自动刷钻石）。

    ## 用户规则
    ```
    只要蓝色以上（quality >= 2）的钻石单
    红单(5) 不限奖励全接
    金单(4) 非钻石不接
    ```

    Args:
        quality_min: 最低品质（默认 2 = 蓝）
        max_orders: 最多派几单（默认 3，对应 90020 的 target）
        max_rounds: 最多刷新几轮
        only_diamond: 只要钻石单（红单例外）
    """
    log = log or (lambda s: None)
    out = {"ok": False, "sent": 0, "refreshed": 0, "claimed": 0,
           "gold": 0, "msg": ""}
    # ① 先领奖（已完成订单）
    c = disp_claim(r, log=log, dry=dry)
    out["claimed"] = c.get("claimed", 0)
    if not c.get("ok"):
        out["msg"] = c.get("msg", "派遣领奖未确认")
        return out
    # ② 情报检查
    e = disp_energy(r, log=log)
    if e < ENERGY_PER_ORDER and not dry:
        log(f"  ⚠️ 情报 {e} < {ENERGY_PER_ORDER} ⇒ 派遣会失败，先去领挂机奖励")
    # ③ 配置
    cfg = load_orders_cfg()
    if not cfg:
        log("  ⚠️ 读不到 shipping_data 配置")
    # ④ 伙伴
    partners = disp_partners(r, log=log)
    if not partners:
        out["msg"] = "无伙伴"
        log("  " + out["msg"])
        return out
    used = set()
    sent_oids = set()      # ★ 已派過的單（不重複派）
    # ★★★★ 2026-10-22：**必須先把已派出去的夥伴加進 used**
    #
    #   實測：
    #     order=27001 bid=10310 status=已派 assign=[28374, 28272, 28202]
    #     order=27006 bid=10205 status=可派 assign=[]
    #   ⇒ 派 10205 時挑到 28272/28202（已在 27001 隊伍）
    #   ⇒ 「警戒士兵正在其它派遣隊伍中進行護送」
    _init = disp_info(r, log=None)
    for _o in (_init.get("orders") or []):
        for _a in (_o.get("assign_ids") or []):
            _pid = _a.get("partner_id") if isinstance(_a, dict) else _a
            if _pid:
                used.add(_pid)
    if used:
        log(f"  已被占用的夥伴 {len(used)} 個（不重複用）")
    for rnd in range(max(1, int(max_rounds))):
        if out["sent"] >= max_orders:
            break
        info = disp_info(r, log=None)
        orders = info.get("orders") or []
        if not orders:
            log("  无订单")
            break
        # ★ 筛单
        picked = []
        for o in orders:
            if int(o.get("status") or 0) != 1:
                continue
            bid = int(o.get("order_bid") or 0)
            oc = cfg.get(bid) or {}
            o2 = dict(o)
            o2["_cfg"] = oc
            q = int(oc.get("quality") or 0)
            dia = is_diamond_order(oc)
            # 规则：红单全接；quality >= quality_min 且是钻石单
            if q >= Q_RED:
                picked.append((q, dia, o2))
            elif q >= quality_min and (dia or not only_diamond):
                picked.append((q, dia, o2))
        # 高优先：钻石 > 品质高
        picked.sort(key=lambda x: (-x[1], -x[0]))
        if not picked:
            if allow_refresh and out["refreshed"] < max_rounds:
                rr = disp_refresh(r, log=log, dry=dry)
                if rr.get("ok"):
                    out["refreshed"] += 1
                    time.sleep(1.2)
                    continue
            log(f"  没有 quality>={quality_min} 的钻石单 ⇒ 停")
            break
        # 派
        for _q, _dia, o2 in picked:
            if out["sent"] >= max_orders:
                break
            _oid = o2.get("order_id")
            if _oid in sent_oids:
                continue        # ★ 已派過這單
            sv = disp_send(r, o2, partners, used=used, log=log, dry=dry)
            if sv.get("ok"):
                out["sent"] += 1
                sent_oids.add(_oid)
            else:
                # ★ 失敗也記入，避免重試同一單
                _m = str(sv.get("msg") or "")
                if "條件未達成" in _m or "不足" in _m:
                    sent_oids.add(_oid)
                if "次數" in _m or "次数" in _m:
                    log("    次數用完 ⇒ 停")
                    out["exhausted"] = True
                    break
            time.sleep(1.0)
        if out["sent"] >= max_orders or out.get("exhausted"):
            break
    out["ok"] = out["sent"] > 0
    out["msg"] = (f"派遣 {out['sent']} 单（刷新 {out['refreshed']} 次"
                  f"{'，领奖' if out['claimed'] else ''}）")
    log("  ⇒ " + out["msg"])
    return out


def load_orders_cfg():
    from dispatch_runtime import load_rules
    return {int(key): value for key, value in load_rules()["orders"].items()}


def pick_by_condition(partners, conds, need, used=None, pmap=None):
    from dispatch_runtime import pick_team
    return pick_team(partners, conds, need, used or (), pmap)


def dispatch_run(r, log=None, dry=False, quality_min=Q_BLUE,
                 max_orders=3, max_rounds=8, allow_refresh=True,
                 want_ids=None, only_diamond=True, **options):
    from dispatch_runtime import run_dispatch
    return run_dispatch(r, log, dry, quality_min, max_orders, max_rounds,
                        allow_refresh, want_ids, only_diamond, **options)


def _mk_dispatch2():
    """注册成任务（替换旧的 dispatch）。"""
    try:
        from task_registry import Task, TaskResult
    except Exception:
        from task_registry import Task, TaskResult

    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("dispatch")
        ps = {} if ps is None else ps
        if not isinstance(ps, dict):
            return TaskResult(False, 0, "派遣设置必须为对象，未领取或派单")
        if "maintenance" in ps:
            if ps["maintenance"] is not True:
                return TaskResult(False, 0, "派遣托管设置无效")
            import task_feature as TF
            from unattended_runtime import run_maintenance
            result = run_maintenance(TF.make_r(bot, log), log, ctx.get("stop"),
                                     ps.get("gold_budget", 120), ps.get("diamond_refresh", True),
                                     ps.get("options"))
            return TaskResult(result["ok"], result["sent"], result["msg"], [result],
                              idle=result["ok"] and result["sent"] == 0)
        dry = ps.get("dry_run", False)
        qmin = ps.get("quality_min", Q_BLUE)
        maxo = ps.get("max_orders", 3)
        only_dia = ps.get("only_diamond", True)
        for key in ("dry_run", "only_diamond", "auto_refresh", "claim_first",
                    "refresh_first", "stop_on_coin", "auto_speedup", "claim_only", "unlimited"):
            if key in ps and type(ps[key]) is not bool:
                return TaskResult(False, 0, "派遣设置开关无效，未领取或派单")
        if type(maxo) is not int or not 0 <= maxo <= 100:
            return TaskResult(False, 0, "派遣预算无效，未领取或派单")
        if ps.get("claim_only", False):
            import task_feature as TF
            from guildbox_runtime import run_dispatch_claim
            return run_dispatch_claim(TF.make_r(bot, log), log, dry, ctx.get("stop"))
        try:
            from dispatch_runtime import load_rules, id_set, _integer
            _integer(qmin, 0, 5)
            _integer(ps.get("refresh_max", 8), 0, 1000)
            id_set(ps.get("want_ids") or ps.get("task_ids"))
            id_set(ps.get("block_ids"))
            load_rules()
            mode = ps.get("pick_mode", "default")
            if mode not in ("default", "auto", "all", "white", "black"):
                raise ValueError("派遣筛选模式无效，未操作")
            want = ps.get("want_ids") if mode in ("white", "default", "auto") else None
            want = want or ps.get("task_ids")
            if mode == "white" and not id_set(want):
                raise ValueError("派遣白名单为空，未自动放宽筛选")
            if ps.get("prefer", "power_asc") not in ("power_asc", "power_desc", "star_asc"):
                raise ValueError("派遣伙伴偏好无效")
            if ps.get("auto_speedup", False):
                raise ValueError("自动加速的独立确认尚未实现，未操作")
        except (ValueError, OSError) as error:
            return TaskResult(False, 0, str(error))
        import task_feature as TF
        r = TF.make_r(bot, log)
        # ★ 先领挂机奖励（拿派遣情报 bid=7）
        preparation = None
        if maxo > 0:
            import daily_fixes as DF
            preparation = DF.claim_idle(r, log=log, dry=dry, stop=ctx.get("stop"),
                                        headroom=ps.get("idle_headroom", 2000))
            if not preparation["ok"]:
                return TaskResult(False, 0, preparation["msg"],
                                  [{"idlePreparation": preparation}])
        res = dispatch_run(r, log=log, dry=dry, quality_min=qmin,
                           max_orders=maxo, only_diamond=only_dia,
                           max_rounds=ps.get("refresh_max", 8),
                           allow_refresh=ps.get("auto_refresh", False),
                           want_ids=want,
                           block_ids=ps.get("block_ids"), stop=ctx.get("stop"),
                           claim_first=ps.get("claim_first", True),
                           refresh_first=ps.get("refresh_first", False),
                           stop_on_coin=ps.get("stop_on_coin", True),
                           auto_speedup=ps.get("auto_speedup", False),
                           prefer=ps.get("prefer", "power_asc"),
                           unlimited=ps.get("unlimited", True))
        res["idlePreparation"] = preparation
        return TaskResult(res["ok"], res["sent"], res["msg"], [res],
                          idle=res["ok"] and res["idle"], skipped=res["ok"] and dry)

    return Task("dispatch", "派遣任務", "日常", run, probe=CMD_DISP_LIST,
                desc="23800 列表 → 筛 quality>=2 钻石单 → 23802 派遣\n"
                     "★ assign_ids 是 [{partner_id}] 数组\n"
                     "★ 数量必须 == limit_num（否则「派遣夥伴數超出上限」）\n"
                     "★ 23806 领奖不带参数\n"
                     "★ 先领挂机奖励拿情报（bid=7 = 2000/单）\n"
                     "★ 红单全接，金单非钻石不接（用户规则）",
                need_team=False, default=True)


if __name__ == "__main__":
    import argparse
    ap = argparse.ArgumentParser(description="派遣自动刷钻石")
    ap.add_argument("-a", "--account", default="")
    ap.add_argument("-p", "--password", default="")
    ap.add_argument("--srv", default="")
    ap.add_argument("--channel", default="gjx")
    ap.add_argument("--qmin", type=int, default=2)
    ap.add_argument("--max", type=int, default=3, dest="maxo")
    ap.add_argument("--dry", action="store_true")
    a = ap.parse_args()
    if not a.account:
        print(__doc__)
        sys.exit(0)
    from offline_login3 import OfflineLogin
    import task_feature as TF
    ol = OfflineLogin(a.account, a.password, log=print, channel=a.channel)
    roles = ol.fetch_roles(a.srv or None)
    pick = None
    for x in roles:
        if not a.srv or str(x.get("srv_id")) == a.srv:
            pick = x
            break
    if pick is None and roles:
        pick = roles[0]
    bot = ol.connect(pick)
    r = TF.make_r(bot, print)
    dispatch_run(r, log=print, dry=a.dry, quality_min=a.qmin, max_orders=a.maxo)
    try:
        bot.close()
    except Exception:
        pass
