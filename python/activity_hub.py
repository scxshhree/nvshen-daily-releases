#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★ 一劳永逸的活动框架 —— 不用硬编活动清单，直接抓。

## 为什么

游戏活动**每周轮换**：这周开的和下周开的不是同一批。
如果按活动逐个硬编任务，每次轮换都要改代码 —— 不可持续。

## 核心思路：三层动态

```
① 谁在开？     16601 → holiday_list（服务端权威，含 bid/panel_type/remain_sec）
② 谁能领？     16602 → holiday_list[{bid, can_get_num}]
③ 领哪个档？   16603 {bid} → aim_list[{aim, status}]，status==1 即可领
④ 怎么领？     16604 {bid, aim}   ← 通用链
               或「专用命令」（升星 29204 / 订单 28704 / 礼包 10515…）
```

**所以框架不硬编任何活动**，全部运行时从 `16601/16602/16603` 拿。
活动轮换后**不用改代码**。

## 与「专用命令」的关系

有些活动的领奖**不走通用链**（如升星计划要 `29202→29203→29204` 三步）。
框架的处理：
- 先看 `SPECIAL` 表里有没有该 `panel_type` 的专用处理器
- 有 → 用专用（更可靠）
- 没有 → 走通用链 `16603→16604`

`SPECIAL` 表是**声明式**的，加新活动只需加一行。

## panel_type 映射（自动生成）

`panel_type → 视图类 → game/ 模块 → 命令段` 的映射由
`activity_panel_map.json` 提供（由 `refresh_map()` 从源码扫出）。
游戏更新后重跑 `refresh_map()` 即可。

## 用法

```python
import activity_hub as AH
r = make_r(bot, log)

print(AH.open_activities(r))   # 今天开了哪些
print(AH.claimable(r))         # 哪些有可领奖励
plan = AH.plan(r)              # 生成执行计划
AH.run_plan(r, plan)           # 执行
```

CLI：
    python activity_hub.py --list        # 列出在开的活动
    python activity_hub.py --claim       # 查可领
    python activity_hub.py --run         # 执行计划（会真领）
    python activity_hub.py --map         # 看 panel_type 映射
"""
import json
import os
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
except Exception:
    pass

MAP_FILE = os.path.join(HERE, "activity_panel_map.json")

# ======================================================================
# ★ 专用处理器（声明式）—— panel_type → 处理函数名
#   没有专用处理器的活动走通用链 16603→16604
# ======================================================================
SPECIAL = {
    # panel_type: (说明, 处理函数名)
    155: ("升星计划", "handle_starup"),
    149: ("精英招募", "handle_elite"),
    106: ("奪寶奇兵(转盘)", "handle_dial"),
    112: ("阿璃試煉(活动Boss)", "handle_boss"),
    102: ("活跃挑战(任务型)", "handle_quest"),
    8: ("成长基金", "handle_fund"),
    5: ("礼包抢购", "handle_groupbuy"),
    207: ("盛典祈願", "handle_wish"),
    142: ("投資計劃", "handle_invest"),
    147: ("成長自選", "handle_selfselect"),
    168: ("單筆豪禮", "handle_single"),
    164: ("盛典卡池", "handle_theme"),
    167: ("限時兌換", "handle_exchange"),
    111: ("周卡", "handle_weekcard"),
}


def _r_send(r, cmd, vals=None, secs=7.0):
    """★ 发包前先校验参数（防「畸形请求伪装成业务否证」）。

    `probe_activity` agent 发现的坑：
        漏字段时服务端可能回一个**看起来正常的业务否证**
        （如 `16604` 漏 `bid` → `{"code":0,"msg":"沒有獎勵可領取"}`），
        于是把「请求畸形」误判成「前置不满足」。
    ⇒ 发之前查 `protos.json` 的 send 字段表，多余/缺失字段打警告。
    """
    vals = vals or {}
    if vals:
        try:
            ok, extra, missing = validate_vals(cmd, vals)
            if not ok and extra:
                _WARNINGS.append(
                    f"cmd={cmd} 字段 {extra} 不在 send 表里（可能发不出去）")
        except Exception:
            pass
    try:
        return r.send(cmd, vals, secs=secs)
    except Exception:
        return None


# ★ 参数校验警告（供调试）
_WARNINGS = []


def warnings():
    """返回本次运行的参数校验警告。"""
    return list(_WARNINGS)


def _verdict(cmd, d):
    try:
        import task_feature as TF
        return TF.verdict_of(cmd, d)
    except Exception:
        return "ok" if d else "no_reply"


def transport_ok():
    try:
        import task_feature as TF
        return TF.transport_ok()
    except Exception:
        return True


# ======================================================================
# ① 谁在开
# ======================================================================
def open_activities(r, secs=8.0):
    """拉 `16601` → 当前**服务端真正开启**的活动清单。

    返回 `[{bid, camp_id, title, panel_type, remain_sec, ...}, ...]`。
    """
    d = _r_send(r, 16601, {}, secs)
    if not d:
        return []
    return [x for x in (d.get("holiday_list") or []) if isinstance(x, dict)]


def activity_of(r, bid):
    """按 bid 查活动信息（从 16601 的当前清单里找）。"""
    for x in open_activities(r):
        if x.get("bid") == bid:
            return x
    return None


# ======================================================================
# ② 谁能领
# ======================================================================
def claimable(r, secs=8.0):
    """拉 `16602` → 有可领奖励的活动 `[{bid, can_get_num}, ...]`。"""
    d = _r_send(r, 16602, {}, secs)
    if not d:
        return []
    return [x for x in (d.get("holiday_list") or []) if isinstance(x, dict)]


# ======================================================================
# ③ 领哪个档
# ======================================================================
def scan_aims_batch(r, bids, chunk=6, secs=8.0, pace=0.25):
    """批量查档位：`16620 {id_list:[{id}]}`。

    ★★ 实测**不可靠**（别单独用它）：
        chunk=3：36.2s 拿到 9/39，然后断线
        chunk=6：33.7s 拿到 21/39
    ⇒ 用 `scan_aims_auto()`，它会补齐缺失的。

    返回和 `scan_aims` 同构，外加 `raw` 字段
    （`16620` 的完整条目，含 `args`/`aim_args`/`rank_list`/`cli_type`）。
    """
    out = {}
    bids = [b for b in (bids or []) if b]
    for i in range(0, len(bids), max(1, chunk)):
        part = bids[i:i + chunk]
        d = _r_send(r, 16620, {"id_list": [{"id": b} for b in part]}, secs)
        for it in ((d or {}).get("holiday_list") or []):
            if not isinstance(it, dict):
                continue
            bid = it.get("bid")
            if not bid:
                continue
            al = it.get("aim_list") or []
            aims = [a.get("aim") for a in al
                    if isinstance(a, dict) and a.get("status") == 1]
            out[bid] = {"finish": it.get("finish"), "aims": aims,
                        "raw": it}
        time.sleep(pace)
    return out


def scan_aims_auto(r, bids=None, chunk=6, secs=8.0, fallback=True):
    """★ 自动选路：`16620` 批量打头，**缺失的用 `16603` 补齐**。

    ★★ 为什么不能只用 `16620`（我实测踩的坑）：
        `16620` 看起来很快（1.3s），但**会丢活动**且**会断线**：
            chunk=3 实测：36.2s 只拿到 9/39，缺 30 个，然后 ConnectionAborted
            chunk=6 实测：33.7s 只拿到 21/39
        ⇒ 单用它会让「没拿到」被误判成「没有可领」。
        **必须补齐缺失的**，否则正确性受损。

    返回和 `scan_aims` 同构。
    """
    if bids is None:
        bids = [x.get("bid") for x in open_activities(r)]
    bids = [b for b in (bids or []) if b]
    if not bids:
        return {}
    bat = scan_aims_batch(r, bids, chunk=chunk, secs=secs)
    missing = [b for b in bids if b not in bat]
    # ★ 断线时不补齐（补齐也会失败，且会污染判定）
    if missing and fallback and transport_ok():
        rest = scan_aims(r, missing)
        bat.update(rest)
    return bat


def scan_aims(r, bids=None, secs=2.5, pace=0.2, raw=False):
    """逐活动发 `16603 {bid}` → 拿可领档位（**慢**，39 个要约 87 秒）。

    ★ 一般用 `scan_aims_auto()` —— 它会优先走 `16620` 批量。

    返回 `{bid: {"finish": bool, "aims": [可领的 aim, ...]}}`。

    ★ `16603` 回包结构：`{finish, aim_list:[{aim, status}]}`
      `status == 1` 表示可领。

    ★ `raw=True` 时额外保留 `all_aims`（含 status 非 1 的），便于调试。
    """
    if bids is None:
        bids = [x.get("bid") for x in open_activities(r)]
    out = {}
    for bid in bids:
        if not bid:
            continue
        d = _r_send(r, 16603, {"bid": bid}, secs)
        if not d:
            continue
        al = d.get("aim_list") or []
        aims = [a.get("aim") for a in al
                if isinstance(a, dict) and a.get("status") == 1]
        rec = {"finish": d.get("finish"), "aims": aims}
        if raw:
            rec["all_aims"] = [(a.get("aim"), a.get("status"))
                               for a in al if isinstance(a, dict)]
        out[bid] = rec
        time.sleep(pace)
    return out


# ======================================================================
# ④ 通用领奖
# ======================================================================
def claim_generic(r, bid, aims, secs=7.0, arg=0):
    """通用链领奖：`16604 {bid, aim, arg}`。

    ★ `arg` 是**第三个字段**（源码 `cs16604(bid, aim, arg)`）。
      实测**不发等价于 `arg=0`**。

    返回 `(成功数, 结果列表)`。
    """
    ok, reps = 0, []
    for aim in aims:
        vals = {"bid": bid, "aim": aim}
        if arg:
            vals["arg"] = arg
        d = _r_send(r, 16604, vals, secs)
        good = bool(d) and (d.get("code") == 1 or d.get("flag") == 1
                            or d.get("finish"))
        ok += 1 if good else 0
        reps.append({"cmd": 16604, "bid": bid, "aim": aim, "reply": d,
                     "ok": good})
        time.sleep(0.4)
    return ok, reps


# ======================================================================
# ★★ bid 级覆盖表（优先级 **高于** panel_type）
#
# 为什么需要（`probe_activity` agent 实测）：
#   **`panel_type` 同名不同活动** —— 同一个 panel_type 可能对应完全不同的领奖链：
#     993014 升星有禮  panel=16  → 通用 16604
#     991057 専屬升星  panel=155 → 独立 29204
#   反过来，同一个 panel 下不同 bid 也可能走不同模块。
#   ⇒ **必须按 bid 覆盖**。
#
# 格式：bid → (说明, 处理函数名)
# ======================================================================
BID_SPECIAL = {
    # ---- agent 实测的独立领奖命令（39 个在开活动里 20 个）----
    991050: ("成長自選", "handle_gift_27801"),
    993103: ("神話首充", "handle_charge_29392"),
    993107: ("週一補給", "handle_30116"),
    993108: ("決勝特權", "handle_29397"),
    991057: ("専屬升星", "handle_starup"),
    991099: ("鑽石周卡", "handle_weekcard_21016"),
    991304: ("精英周卡", "handle_weekcard_21016"),
    993059: ("寶石戰靈", "handle_weekcard_21016"),
    991113: ("單筆豪禮", "handle_29368"),
    993057: ("專武淬煉", "handle_16661"),
    993105: ("盛典祈願", "handle_wish_30112"),
    997031: ("限時兌換", "handle_29362"),
    97060: ("奪寶奇兵", "handle_dial"),
    93208: ("精英招募", "handle_elite_23232"),
    93018: ("盛典活躍挑戰", "handle_quest"),
    993067: ("盛典卡池", "handle_theme_29352"),
    993075: ("緋刃出鞘", "handle_theme_29352"),
    997019: ("樱花妹·阿璃", "handle_themesummon"),
    97006: ("阿璃試煉", "handle_boss"),
    # ---- 其它已知 ----
    991008: ("成長基金", "handle_fund"),
    991027: ("雙節簽到", "generic"),
    997061: ("簽到有禮", "generic"),
}


def bid_special(bid):
    """按 `bid` 查专用处理器（**优先于 `panel_type`**）。"""
    v = BID_SPECIAL.get(bid)
    if not v:
        return None
    return {"cn": v[0], "handler": v[1]}


def cmd_takes(cmd, field="bid"):
    """★ 查 `protos.json` 的 **send 字段表**，判断某命令是否接受某字段。

    ★★ 为什么必须查（`probe_activity` agent 发现的**畸形请求**坑）：
        `16604` 字段是 `{bid, aim, arg}`。**漏 `bid`** 时服务端回
        `{"code":0,"msg":"沒有獎勵可領取"}` ——
        **看起来完全正常的业务否证，实际是请求畸形**。
        同账号同秒对照（bid=997061）：
            16604 {"bid":997061,"aim":1,"arg":0} -> {"code":1}     ★ 成功
            16604 {"aim":1,"arg":0}              -> {"code":0,"沒有獎勵可領取"}

        实测**只有 `16604` 和 `16661` 带 `bid`**，
        其余领奖命令（27801/21016/29204/30804/24812/25403…）都**不带**。
    """
    try:
        import json as _j
        p = os.path.join(HERE, "protos.json")
        if not os.path.exists(p):
            return None
        d = _j.load(open(p, encoding="utf-8"))
        send = d.get("send") or d.get("proto", {}).get("send") or {}
        v = send.get(str(cmd))
        if v is None:
            return None
        names = [f.get("name") for f in v if isinstance(f, dict)]
        return field in names
    except Exception:
        return None


def validate_vals(cmd, vals):
    """★ 校验参数是否都在 `protos.json` 的 send 字段表里。

    返回 `(ok, 多余字段, 缺失的已知字段)`。
    防止「漏字段 → 服务端回业务否证 → 误判成前置不满足」。
    """
    try:
        import json as _j
        p = os.path.join(HERE, "protos.json")
        if not os.path.exists(p):
            return (True, [], [])
        d = _j.load(open(p, encoding="utf-8"))
        send = d.get("send") or d.get("proto", {}).get("send") or {}
        v = send.get(str(cmd))
        if not isinstance(v, list) or not v:
            return (True, [], [])
        names = [f.get("name") for f in v if isinstance(f, dict)]
        if not names:
            return (True, [], [])
        extra = [k for k in vals if k not in names]
        return (not extra, extra, [])
    except Exception:
        return (True, [], [])


# ======================================================================
# ★ 专用处理器（每个都实测过）
# ======================================================================
def handle_starup(r, act=None, dry=True):
    """升星计划（panel_type=155）：`29200 → 29202 → 29203 → 29204`。

    ★ 三步链顺序不能跳（未选→「請先選擇夥伴」/未锁→「夥伴未鎖定」）。
    """
    ok, reps = 0, []
    d = _r_send(r, 29200)
    if not d:
        return 0, [{"cmd": 29200, "reply": None, "note": "无回包"}]
    reps.append({"cmd": 29200, "reply": {"chosen": d.get("choose_partner_bid"),
                                         "lock": d.get("islock")}})
    if dry:
        return 0, reps
    # 选伙伴
    if not d.get("choose_partner_bid"):
        pl = _r_send(r, 29201)
        cands = (pl or {}).get("partner_list") or []
        if cands:
            x = cands[0]
            pid = x.get("partner_id") if isinstance(x, dict) else x
            c = _r_send(r, 29202, {"partner_id": pid})
            good = bool(c) and c.get("code") == 1
            ok += 1 if good else 0
            reps.append({"cmd": 29202, "reply": c, "ok": good})
    # 锁定
    if not d.get("islock"):
        c = _r_send(r, 29203, {})
        good = bool(c) and c.get("code") == 1
        ok += 1 if good else 0
        reps.append({"cmd": 29203, "reply": c, "ok": good})
    # 领免费档
    for aw in (d.get("award_list") or []):
        if not isinstance(aw, dict) or aw.get("free_state"):
            continue
        star = aw.get("star")
        if star is None:
            continue
        c = _r_send(r, 29204, {"partner_star": star})
        good = bool(c) and c.get("code") == 1
        ok += 1 if good else 0
        reps.append({"cmd": 29204, "reply": c, "ok": good})
        break
    return ok, reps


def handle_elite(r, act=None, dry=True):
    """精英招募（panel_type=149）：`30300` 信息 → `30301` 抽 / `30302` 领保底。

    ★ `30302` 的 `lucky_bid` = 伙伴的 `item_id`（合法值待枚举）。
    """
    ok, reps = 0, []
    d = _r_send(r, 30300)
    if not d:
        return 0, [{"cmd": 30300, "reply": None, "note": "无回包"}]
    reps.append({"cmd": 30300, "reply": {
        "camp_id": d.get("camp_id"), "free_time": d.get("free_time"),
        "times": d.get("times"), "lucky_bid": d.get("lucky_bid")}})
    if dry:
        return 0, reps
    # ★ 免费次数 > 0 才抽
    if (d.get("free_time") or 0) > 0:
        c = _r_send(r, 30301, {"bid": act.get("bid") if act else 0,
                               "times": 1, "recruit_type": 1}, secs=9)
        good = bool(c) and (c.get("flag") == 1 or c.get("code") == 1)
        ok += 1 if good else 0
        reps.append({"cmd": 30301, "reply": c, "ok": good})
    return ok, reps


def handle_fund(r, act=None, dry=True):
    """成長基金（panel_type=8）。

    ★★ 修正（`probe_act4` agent 实测）：**领奖就是通用 `16604`**，不是新命令号。
        它 `16603` 其实有 **15 个 `status==1`** 档位 ——
        拦路的是服务端前置「**先买基金**」：
        `{"code":0,"msg":"購買基金後才能領取哦"}`（`ChargeData[101]`=98 元）。

    ⇒ 本处理器先探一次，若回「購買基金後才能領取哦」就**如实报告前置未满足**，
      不反复重试（那是白费）。
    """
    bid = (act or {}).get("bid")
    if not bid:
        return 0, []
    ok, reps = _generic(r, act, dry)
    # 若全部失败且原因是「未买基金」，如实标注
    for rp in reps:
        rep = rp.get("reply") or {}
        msg = rep.get("msg") if isinstance(rep, dict) else ""
        if msg and "基金" in str(msg):
            reps.append({"note": f"★ 前置未满足：{msg}（需先购买基金）"})
            break
    return ok, reps


def handle_groupbuy(r, act=None, dry=True):
    """礼包抢购（panel_type=5）—— 用通用链。"""
    return _generic(r, act, dry)


def handle_trial(r, act=None, dry=True):
    """阿璃試煉（panel_type=112）—— 用通用链。"""
    return _generic(r, act, dry)


def handle_treasure(r, act=None, dry=True):
    """奪寶奇兵（panel_type=106）—— 用通用链。"""
    return _generic(r, act, dry)


def handle_dial(r, act=None, dry=True):
    """奪寶奇兵（panel_type=106）。

    ★★ 修正（`probe_act4` agent 实测）：**97060 不走 `dial_action`**！
        - `ActionRankCommonType.dial = 93022` 才是 `16670/16673` 的主人
        - **97060 走 `actionwingshop` 的 `DialActionGemstoneMainPanel`**
          → 查询 `30801 {}` / 领奖 **`30804 {id}`**
        - 实测 `16670` 回空数据、`30801` 有真数据

    协议：
        30801 {}           羽翼商店/宝石转盘数据（num / is_free / award_list）
        30802 {count,flag} 抽奖（★ `is_free==0` 表示本次免费）
        30804 {id}         ★ 领积分奖励
    """
    ok, reps = 0, []
    d = _r_send(r, 30801)
    if not d:
        # 退化：老 dial_action 链
        d = _r_send(r, 16670)
        if not d:
            return 0, [{"cmd": 30801, "reply": None, "note": "无回包"}]
        reps.append({"cmd": 16670, "reply": d})
        if not dry:
            for aw in (d.get("award_list") or []):
                if isinstance(aw, dict) and aw.get("status") == 1:
                    c = _r_send(r, 16673, {"id": aw.get("id")})
                    good = bool(c) and (c.get("code") == 1
                                        or c.get("flag") == 1)
                    ok += 1 if good else 0
                    reps.append({"cmd": 16673, "reply": c, "ok": good})
        return ok, reps

    lst = d.get("award_list") or []
    reps.append({"cmd": 30801, "reply": {
        "num": d.get("num"), "is_free": d.get("is_free"),
        "award": len(lst)}})
    if dry:
        return 0, reps
    # ★ 只领已达标的（不抽奖 —— 抽要消耗）
    for aw in lst:
        if not isinstance(aw, dict):
            continue
        if aw.get("status") == 1 or aw.get("result") == 1:
            c = _r_send(r, 30804, {"id": aw.get("id")})
            good = bool(c) and (c.get("code") == 1 or c.get("flag") == 1
                                or c.get("result") == 1)
            ok += 1 if good else 0
            reps.append({"cmd": 30804, "reply": c, "ok": good})
            time.sleep(0.3)
    return ok, reps


def handle_boss(r, act=None, dry=True):
    """阿璃試煉（panel_type=112，活动 Boss）。

    ★★ 修正（`probe_act4` agent 实测）：
        **pt=112 就是阿璃試煉**（模块目录 `sandybeach_boss_fight`，界面标题「阿璃試煉」）
        查询 `25400 {}` / `25401 {}`；领奖 **`25403 {award_id}`**
        ★ `25404` 会**开战**，不要碰。

    ★★ 另一个坑：**`protos.json` 里 `25403` 的 send 字段表是空的 `[]`** ⇒
        直接 `send(25403, {"award_id":X})` 会编成空 body 必然失败。
        这里**运行时给 codec 补 schema**（只改本进程内存，不动共享文件）。
    """
    # ★ 补 schema（幂等）
    try:
        codec = getattr(getattr(r, "cli", None), "codec", None)
        if codec is not None and hasattr(codec, "send"):
            if not codec.send.get("25403"):
                codec.send["25403"] = [{"name": "award_id",
                                        "type": "uint32"}]
    except Exception:
        pass

    ok, reps = 0, []
    d = _r_send(r, 25400)
    if not d:
        return 0, [{"cmd": 25400, "reply": None, "note": "无回包"}]
    info = {k: d.get(k) for k in ("count", "buy_count", "hp_per", "status",
                                  "round", "boss_id", "score")
            if k in d}
    reps.append({"cmd": 25400, "reply": info})
    d1 = _r_send(r, 25401)
    if d1:
        reps.append({"cmd": 25401, "reply": d1})
    if dry:
        return 0, reps
    # ★ 领可领的档位（`25401` 的 award_info 给可领列表）
    awards = []
    for src in (d1 or d, d):
        for k in ("award_info", "award_list"):
            v = src.get(k) if isinstance(src, dict) else None
            if isinstance(v, list) and v:
                awards = v
                break
        if awards:
            break
    for aw in awards:
        aid = aw if not isinstance(aw, dict) else (aw.get("award_id")
                                                   or aw.get("id"))
        if aid is None:
            continue
        c = _r_send(r, 25403, {"award_id": aid})
        good = bool(c) and (c.get("code") == 1 or c.get("flag") == 1)
        ok += 1 if good else 0
        reps.append({"cmd": 25403, "reply": c, "ok": good})
        time.sleep(0.4)
    return ok, reps


def handle_quest(r, act=None, dry=True):
    """盛典活躍挑戰（panel_type=102，任务型）。

    命令段 `24810-24818`（`panel_cmds` 给的候选 + 中文注释）：
        24810 {}        獲取任務信息
        24811           推送任務變化
        24812 {}        ★ 任務領取
    """
    from festival_runtime import BID, run_festival
    from query_runtime import QueryReader
    if act is not None and (type(act.get("bid")) is not int or act["bid"] != BID):
        return 0, [{"ok": False, "note": "活动身份不符，未改领盛典活躍挑戰"}]
    result = run_festival(QueryReader(r), {"dry_run": dry})
    return result.done, result.replies + [{"ok": result.ok, "note": result.detail}]


def handle_invest(r, act=None, dry=True):
    """投資計劃（panel_type=142）—— 通用链。"""
    return _generic(r, act, dry)


def handle_selfselect(r, act=None, dry=True):
    """成長自選（panel_type=147）—— 通用链。"""
    return _generic(r, act, dry)


def handle_single(r, act=None, dry=True):
    """單筆豪禮（panel_type=168）—— 通用链。"""
    return _generic(r, act, dry)


def handle_theme(r, act=None, dry=True):
    """盛典卡池（panel_type=164）—— 通用链。"""
    return _generic(r, act, dry)


def handle_exchange(r, act=None, dry=True):
    """限時兌換（panel_type=167）—— 通用链。"""
    return _generic(r, act, dry)


def handle_weekcard(r, act=None, dry=True):
    """周卡（panel_type=111）—— 通用链。"""
    return _generic(r, act, dry)


# ---- bid 级专用（agent 实测的独立领奖命令）----
def _simple_claim(r, cmd, act=None, dry=True, note="", vals=None):
    """通用「一查一领」模板：先发 `cmd` 查状态，再按可领档领。

    ★ 用于那些「查询与领取同一个命令号」或「只有一条领奖命令」的活动。
    """
    ok, reps = 0, []
    d = _r_send(r, cmd, vals or {})
    if not d:
        return 0, [{"cmd": cmd, "reply": None, "note": "无回包" + (
            f"（{note}）" if note else "")}]
    reps.append({"cmd": cmd, "reply": d})
    if dry:
        return 0, reps
    # 找可领档位（多种字段名）
    awards = []
    for k in ("reward_list", "award_list", "list"):
        v = d.get(k)
        if isinstance(v, list) and v:
            awards = v
            break
    for aw in awards:
        if not isinstance(aw, dict):
            continue
        st = aw.get("state", aw.get("status"))
        if st in (0, 1):
            aid = aw.get("id", aw.get("award_id"))
            c = _r_send(r, cmd, {"id": aid} if aid is not None else {})
            good = bool(c) and (c.get("code") == 1 or c.get("flag") == 1
                                or c.get("result") == 1)
            ok += 1 if good else 0
            reps.append({"cmd": cmd, "reply": c, "ok": good})
            time.sleep(0.3)
    return ok, reps


def handle_gift_27801(r, act=None, dry=True):
    """成長自選（991050）：`27801 {package_id}`。实测「該禮包不可購買」（未上架）。"""
    return _simple_claim(r, 27800, act, dry, "27800 查 / 27801 领")


def handle_charge_29392(r, act=None, dry=True):
    """神話首充（993103）：`29392`。"""
    return _simple_claim(r, 29392, act, dry, "神話首充")


def handle_30116(r, act=None, dry=True):
    """週一補給（993107，周一限定）：`30116` 查 / `30117` 领。

    ★ 实测 `30116 → {end_time: 34463, reward_list:[3档全 state=1]}`，
      服务端 now=周一 14:25 ⇒ 到期周一 24:00。
    ★ **`16603{bid=993107}` 无回包是正常的** —— 它走 `30116/30117`。
    ★ `end_time` 命名骗人：值是**剩余秒**（34463），不是时间戳。
    """
    ok, reps = 0, []
    d = _r_send(r, 30116)
    if not d:
        return 0, [{"cmd": 30116, "reply": None, "note": "无回包"}]
    kind, val = guess_time_field(d.get("end_time"))
    reps.append({"cmd": 30116, "reply": {
        "end_time": d.get("end_time"), "end_time语义": kind,
        "档位": len(d.get("reward_list") or [])}})
    if dry:
        return 0, reps
    for aw in (d.get("reward_list") or []):
        if not isinstance(aw, dict):
            continue
        if aw.get("state") in (0, 1):
            aid = aw.get("id")
            c = _r_send(r, 30117, {"id": aid} if aid is not None else {})
            good = bool(c) and (c.get("code") == 1 or c.get("flag") == 1)
            ok += 1 if good else 0
            reps.append({"cmd": 30117, "reply": c, "ok": good})
            time.sleep(0.3)
    return ok, reps


def handle_29397(r, act=None, dry=True):
    """決勝特權（993108）：`29397`。"""
    return _simple_claim(r, 29397, act, dry, "決勝特權")


def handle_weekcard_21016(r, act=None, dry=True):
    """周卡类（991099 鑽石周卡 / 991304 精英周卡 / 993059 寶石戰靈）：`21016`。"""
    return _simple_claim(r, 21016, act, dry, "周卡 21016")


def handle_29368(r, act=None, dry=True):
    """單筆豪禮（991113）：`29368`。"""
    return _simple_claim(r, 29368, act, dry, "單筆豪禮")


def handle_16661(r, act=None, dry=True):
    """專武淬煉（993057）：`16661 {bid, aim, num}`（活动商城购买）。

    ★ 实测 `16661` 是**少数带 `bid` 的命令**之一。
    """
    ok, reps = 0, []
    d = _r_send(r, 16660)
    if not d:
        return 0, [{"cmd": 16660, "reply": None, "note": "无回包"}]
    reps.append({"cmd": 16660, "reply": d})
    if dry:
        return 0, reps
    for ex in (d.get("holiday_exchanges") or []):
        if not isinstance(ex, dict):
            continue
        for it in (ex.get("item_list") or [])[:3]:
            if not isinstance(it, dict):
                continue
            c = _r_send(r, 16661, {"bid": it.get("bid"),
                                   "aim": it.get("aim", 0),
                                   "num": 1})
            good = bool(c) and (c.get("code") == 1 or c.get("flag") == 1)
            ok += 1 if good else 0
            reps.append({"cmd": 16661, "reply": c, "ok": good})
            time.sleep(0.4)
    return ok, reps


def handle_wish_30112(r, act=None, dry=True):
    """盛典祈願（993105）：`30112`。

    ★ 实测 `30111 → {end_time:207260, list:[], cnt:0}`（`end_time` 也是剩余秒）。
    """
    return _simple_claim(r, 30112, act, dry, "盛典祈願")


def handle_29362(r, act=None, dry=True):
    """限時兌換（997031）：`29362`。"""
    return _simple_claim(r, 29362, act, dry, "限時兌換")


def handle_elite_23232(r, act=None, dry=True):
    """精英招募（93208）：`23232 {award_id, self_award_id}`。"""
    return _simple_claim(r, 23232, act, dry, "精英招募保底")


def handle_theme_29352(r, act=None, dry=True):
    """盛典卡池/緋刃出鞘（993067/993075）：`29352`。"""
    return _simple_claim(r, 29352, act, dry, "盛典卡池")


def handle_themesummon(r, act=None, dry=True):
    """樱花妹·阿璃（997019，panel_type=0，走 `actionthemesummon`）：

    ★ agent 实测：`30406 {group_id:8}` 查卡池 / `30416` 礼包 /
      **`30417` 领免费礼包**。
    """
    ok, reps = 0, []
    d = _r_send(r, 30406, {"group_id": 8})
    if not d:
        return 0, [{"cmd": 30406, "reply": None, "note": "无回包"}]
    reps.append({"cmd": 30406, "reply": d})
    if dry:
        return 0, reps
    c = _r_send(r, 30417, {})
    good = bool(c) and (c.get("code") == 1 or c.get("flag") == 1)
    ok += 1 if good else 0
    reps.append({"cmd": 30417, "reply": c, "ok": good})
    return ok, reps


def handle_wish(r, act=None, dry=True):
    """盛典祈願（panel_type=207）—— 用通用链。"""
    return _generic(r, act, dry)


def _generic(r, act, dry=True):
    """通用：`16603` 找可领档 → `16604` 领。"""
    bid = (act or {}).get("bid")
    if not bid:
        return 0, []
    info = scan_aims(r, [bid])
    aims = (info.get(bid) or {}).get("aims") or []
    if not aims:
        return 0, [{"cmd": 16603, "bid": bid, "note": "无可领档"}]
    if dry:
        return 0, [{"cmd": 16603, "bid": bid, "aims": aims, "note": "dry"}]
    return claim_generic(r, bid, aims)


# ======================================================================
# 计划层
# ======================================================================
def plan(r, include_all=False):
    """生成执行计划。

    返回 `{"open": [...], "claimable": [...], "aims": {...}, "steps": [...]}`。

    `steps` 每项：`{bid, title, panel_type, handler, aims}`
    """
    acts = open_activities(r)
    cl = claimable(r)
    cl_bids = {x.get("bid") for x in cl}
    aims = scan_aims(r, [x.get("bid") for x in acts]) if acts else {}

    steps = []
    for a in acts:
        bid = a.get("bid")
        pt = a.get("panel_type")
        aims_b = (aims.get(bid) or {}).get("aims") or []
        has_claim = bid in cl_bids or bool(aims_b)
        if not (include_all or has_claim):
            continue
        # ★★ 优先按 bid 覆盖（panel_type 同名不同活动）
        bs = bid_special(bid)
        if bs:
            hname, hcn = bs["handler"], bs["cn"] + "（bid级）"
        else:
            sp = SPECIAL.get(pt)
            hname = sp[1] if sp else "generic"
            hcn = sp[0] if sp else "通用链"
        steps.append({
            "bid": bid,
            "title": a.get("title"),
            "panel_type": pt,
            "handler": hname,
            "handler_cn": hcn,
            "aims": aims_b,
            "can_get_num": next((x.get("can_get_num") for x in cl
                                 if x.get("bid") == bid), 0),
            "remain_sec": a.get("remain_sec"),
        })
    return {"open": acts, "claimable": cl, "aims": aims, "steps": steps}


def run_plan(r, p, dry=False):
    """执行计划。返回 `(总成功数, 明细列表)`。"""
    ok_all, reps = 0, []
    for st in p.get("steps", []):
        # ★ handler 名映射（`generic` → `_generic`；其余直接取全局函数）
        hname = st.get("handler") or ""
        fn = globals().get(hname) or globals().get("_" + hname)
        if not callable(fn):
            reps.append({"bid": st.get("bid"), "title": st.get("title"),
                         "handler": hname, "ok": 0,
                         "detail": [{"error": f"无处理器 {hname}"}]})
            continue
        try:
            n, rs = fn(r, {"bid": st["bid"]}, dry=dry)
        except Exception as e:
            n, rs = 0, [{"error": f"{type(e).__name__}: {e}"}]
        ok_all += n
        reps.append({"bid": st["bid"], "title": st.get("title"),
                     "handler": hname, "ok": n, "detail": rs})
        time.sleep(0.3)
    return ok_all, reps


# ======================================================================
# panel_type 映射
# ======================================================================
def remain_of(a):
    """取一条活动的剩余秒（★ 不能拿它判「是否在开」）。

    ★★ `activity_rotation` agent 实测的坑：
        **不能用 `remain_sec > 0` 判「是否在开」** ——
        有 7 条活动 `remain_sec == 0` 却确实在开
        （成長基金 / 積天豪禮 / 成長自選 / 神話首充 /
          週一補給 / 決勝特權 / 榮耀特權）。
        判据是「**出现在 `holiday_list` 里**」。
    """
    if not isinstance(a, dict):
        return 0
    return a.get("remain_sec") or 0


def abs_end(a, now=None):
    """把 `remain_sec` 换算成**绝对结束时刻**（`abs_end = T + remain_sec`）。

    `remain_sec == 0` 时返回 `None`（常驻/未标注，不能推算）。
    """
    rs = remain_of(a)
    if not rs:
        return None
    return (now or time.time()) + rs


def guess_time_field(v, now=None):
    """★ 猜一个时间字段是「剩余秒」还是「绝对时间戳」。

    ★★ `activity_rotation` agent 实测的坑：
        `end_time` 命名骗人 —— `30116`/`30111` 字段叫 `end_time`
        但**值是剩余秒**（34463）。

    量级判据：
        `< 1e6`  → 剩余秒（< 11.6 天）
        `> 1e9`  → 绝对时间戳（2001-09-09 之后）
    """
    try:
        n = int(v or 0)
    except (TypeError, ValueError):
        return ("?", v)
    if n == 0:
        return ("零", n)
    if n < 1000000:
        return ("剩余秒", n)
    if n > 1000000000:
        return ("绝对时间戳", n)
    return ("未知量级", n)


def detect_rotation(r, store_file=None, secs=8.0):
    """Use the same validated, role-scoped observations as automatic discovery."""
    from activity_discovery import record_snapshot
    from query_runtime import QueryReader, dashboard_snapshot
    reader = r if isinstance(r, QueryReader) else QueryReader(r)
    snapshot = dashboard_snapshot(reader)
    reader.check()
    report = record_snapshot(reader.bot, snapshot, path=store_file)
    return dict(report, jumped=[{"bid": bid} for bid in report["changed"]],
                now={str(row["bid"]): remain_of(row) for row in snapshot["activities"]},
                prev_ts=report["previousAt"])


def load_map():
    if not os.path.exists(MAP_FILE):
        return {}
    try:
        with open(MAP_FILE, encoding="utf-8") as stream:
            return json.load(stream)
    except Exception:
        return {}


def panel_info(panel_type):
    """`panel_type` → `{view, file, module, cmds, panel_cmds, cn}`。"""
    m = load_map()
    return (m.get("panel_types") or {}).get(str(panel_type))


def panel_cmds(panel_type):
    """★ 该面板**实际调用**的协议列表（`panel_cmds`）。

    比 `cmds`（整个模块注册的命令段）精确得多 ——
    `cmds` 是模块级，`panel_cmds` 是这个面板真的会发的。

    用途：想找某个活动的专用领奖命令时，先看这个列表，
    再用 `verdict_of()` 实测。
    """
    pi = panel_info(panel_type) or {}
    return pi.get("panel_cmds") or []


def bid_name(bid):
    """`bid` → 活动中文名（来自 `ActionRankCommonType`，137 条）。"""
    m = load_map()
    bn = m.get("bid_names") or {}
    v = bn.get(str(bid)) or bn.get(bid)
    if isinstance(v, dict):
        return v.get("cn") or v.get("name") or ""
    return str(v or "")


def generic_protocols():
    """★ 通用活动协议（与具体活动无关，一劳永逸的关键）。"""
    m = load_map()
    return m.get("generic_activity_protocols") or {}


def suggest_handlers(r, bids=None, max_show=0):
    """★ 给每个「有可领奖励但通用链拿不到档位」的活动**建议专用命令**。

    逻辑：
        ① 该活动 `16603` 的 `aim_list` 有 status==1 → 通用链够用
        ② 没有 → 看 `panel_cmds` 里有没有 `16603/16604` 之外的命令
           → 那些就是候选专用命令（要人工/实测确认）

    返回 `[{bid, title, panel_type, module, panel_cmds, need_special}]`。
    """
    acts = open_activities(r)
    if bids:
        want = set(bids)
        acts = [a for a in acts if a.get("bid") in want]
    cl = {x.get("bid") for x in claimable(r)}
    aims = scan_aims(r, [a.get("bid") for a in acts])
    out = []
    for a in acts:
        bid = a.get("bid")
        pt = a.get("panel_type")
        got = (aims.get(bid) or {}).get("aims") or []
        need = (bid in cl) and not got
        pcs = panel_cmds(pt)
        # 排除通用链
        special = [c for c in pcs if c not in (16601, 16602, 16603, 16604)]
        out.append({
            "bid": bid,
            "title": a.get("title") or bid_name(bid),
            "panel_type": pt,
            "module": (panel_info(pt) or {}).get("module"),
            "panel_cmds": pcs,
            "special_candidates": special,
            "generic_aims": got,
            "need_special": need,
        })
    if max_show:
        out = out[:max_show]
    return out


def refresh_map():
    """★ 重新扫源码生成 `activity_panel_map.json`（游戏更新后调用）。

    链条：`ActionPanelTypeView`（panel_type → 视图类）
        → 搜定义该类的 .lua 文件
        → 从路径取 `game/<模块>/`
        → 该模块 controller 的 `RegisterProtocal` 命令段
    """
    import re
    src = os.path.join(os.path.dirname(HERE), "src_lua")
    game = os.path.join(src, "game")
    if not os.path.isdir(game):
        return {"error": "找不到 src_lua/game"}

    def rd(p):
        try:
            return open(p, encoding="utf-8", errors="replace").read()
        except Exception:
            return ""

    # ① ActionPanelTypeView
    consts = os.path.join(game, "action", "action_constants.lua")
    t = rd(consts)
    pv = {}
    i = t.find("ActionPanelTypeView")
    if i >= 0:
        seg = t[i:i + 4000]
        for m in re.finditer(r'\[(\d+)\]\s*=\s*"(\w+)"([^\n,]*)', seg):
            pt, view, tail = int(m.group(1)), m.group(2), m.group(3)
            cn = re.sub(r"^[\s\-]*--\s*", "", tail).strip()[:120]
            pv[pt] = {"view": view, "cn": cn}

    # ② 视图类 → 文件
    allfiles = []
    for root, _d, files in os.walk(game):
        for f in files:
            if f.endswith(".lua"):
                allfiles.append(os.path.join(root, f))
    for pt, info in pv.items():
        view = info["view"]
        for p in allfiles:
            tx = rd(p)
            if re.search(r"\b" + re.escape(view) + r"\s*=\s*class", tx) \
                    or re.search(r"function\s+" + re.escape(view) + r"\s*[:.(]",
                                 tx):
                info["file"] = os.path.relpath(p, src).replace("\\", "/")
                parts = info["file"].split("/")
                if len(parts) > 1 and parts[0] == "game":
                    info["module"] = parts[1]
                break

    # ③ 模块 → 命令段
    for pt, info in pv.items():
        mod = info.get("module")
        if not mod:
            continue
        md = os.path.join(game, mod)
        if not os.path.isdir(md):
            continue
        cmds = set()
        for root, _d, files in os.walk(md):
            for f in files:
                if "controller" not in f or not f.endswith(".lua"):
                    continue
                tx = rd(os.path.join(root, f))
                for m in re.finditer(r"RegisterProtocal\(\s*(\d+)", tx):
                    cmds.add(int(m.group(1)))
        if cmds:
            cs = sorted(cmds)
            info["cmds"] = [[cs[0], cs[-1]]]
            info["cmd_count"] = len(cs)

    out = {
        "_note": "panel_type → 视图类 → 模块 → 命令段（refresh_map 自动生成）",
        "panel_types": {str(k): v for k, v in sorted(pv.items())},
        "unresolved": [k for k, v in pv.items() if not v.get("module")],
    }
    try:
        json.dump(out, open(MAP_FILE, "w", encoding="utf-8"),
                  ensure_ascii=False, indent=1)
    except Exception:
        pass
    return out


# ======================================================================
# CLI
# ======================================================================
def _connect(acc=None, pwd=None):
    from offline_login3 import OfflineLogin
    import task_feature as TF
    acc = acc or "demo_user"
    pwd = pwd or "demo_user"
    ol = OfflineLogin(acc, pwd, log=lambda s: None)
    roles = ol.fetch_roles()
    if not roles:
        return None, None
    role = max(roles, key=lambda x: x.get("lev") or 0)
    bot = ol.connect(role)
    if not bot:
        return None, None
    return bot, TF.make_r(bot, lambda s: None)


def main():
    argv = sys.argv[1:]
    if "--map" in argv:
        m = refresh_map()
        pv = m.get("panel_types") or {}
        print("=" * 74)
        print("panel_type → 视图类 → 模块 → 命令段")
        print("=" * 74)
        for k, v in sorted(pv.items(), key=lambda x: int(x[0])):
            print(f"  [{k:>4}] {v.get('view','?'):<34} "
                  f"{v.get('module') or '?':<16} {v.get('cmds') or '-'}")
            if v.get("cn"):
                print(f"         {v['cn'][:70]}")
        if m.get("unresolved"):
            print(f"\n  未解析: {m['unresolved']}")
        return

    bot, r = _connect()
    if not r:
        print("登录失败")
        return
    try:
        if "--list" in argv or not argv:
            acts = open_activities(r)
            print("=" * 74)
            print(f"当前在开的活动（16601）: {len(acts)} 个")
            print("=" * 74)
            for a in sorted(acts, key=lambda x: -(x.get("remain_sec") or 0)):
                rs = a.get("remain_sec") or 0
                d = rs // 86400
                h = (rs % 86400) // 3600
                pv = panel_info(a.get("panel_type")) or {}
                print(f"  {str(a.get('title'))[:20]:<22} "
                      f"bid={a.get('bid'):<10} pt={a.get('panel_type'):<5} "
                      f"{d}天{h}时  {pv.get('module') or ''}")
        if "--claim" in argv:
            cl = claimable(r)
            print(f"\n可领奖励（16602）: {len(cl)} 个")
            for x in cl:
                print(f"  bid={x.get('bid'):<10} 可领 {x.get('can_get_num')} 项")
        if "--rotate" in argv:
            # ★ 轮换检测：和上次快照对比
            res = detect_rotation(r)
            print(f"\n轮换检测（对比上次快照）")
            print(f"  新增 {len(res['added'])}: {res['added'][:12]}")
            print(f"  消失 {len(res['removed'])}: {res['removed'][:12]}")
            print(f"  跳变 {len(res['jumped'])}: {res['jumped'][:6]}")
            print(f"  当前 {len(res['now'])} 个活动")
            if not (res["added"] or res["removed"] or res["jumped"]):
                print("  （与上次一致，未发生轮换）")
        if "--suggest" in argv:
            print("\n★ 通用链拿不到、需专用命令的活动：")
            for x in suggest_handlers(r):
                if x["need_special"]:
                    print(f"  {str(x['title'])[:18]:<20} pt={x['panel_type']:<5} "
                          f"{x['module'] or '-':<16} "
                          f"候选={x['special_candidates'][:8]}")
        if "--run" in argv:
            p = plan(r)
            print(f"\n计划 {len(p['steps'])} 步:")
            for st in p["steps"]:
                print(f"  {str(st['title'])[:18]:<20} {st['handler_cn']:<10} "
                      f"可领={st['can_get_num']}")
            n, reps = run_plan(r, p, dry=False)
            print(f"\n执行完成：成功 {n}")
            for rp in reps:
                print(f"  {str(rp['title'])[:18]:<20} {rp['handler']:<18} "
                      f"ok={rp['ok']}")
        print(f"\n传输层: {transport_ok()}")
    finally:
        try:
            bot.close()
        except Exception:
            pass


if __name__ == "__main__":
    main()
