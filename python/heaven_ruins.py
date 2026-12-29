#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★★ 遺跡探索（`game/heaven/`，25200~25231）

## ★ 权威出处（C 端原文）

`config/dailyplay_data.lua :: data_exerciseactivity[8]`：
```lua
[8] = {id=8, name="遺跡探索", activate={{'world_lev',110},{'lev',105}},
       desc="全天開放，參與獲戰鬥義肢", val={{17193,28}},
       lock_desc="105級 且 世界等級110級 開啟 或 只需個人達120級開啟",
       goto_id=8, activate_2={{'lev',120}}, pic_name="txt_cn_activity_item_18"}
```

游戏里显示：**遺跡探索**（试炼之门 id=8）

## ★★★ 真服实测（本账号）

```
25200: count=2（剩余挑战次数）  buy_count=0  max_dun_id=10480
       chapter_info: list[48]  ← ★ **48 章**（用户说的对）
       每章 {id, all_star, award_info:[{id,flag}], is_finish}
       flag: 2=已领, 0=未领

25219: recruit_list: [
         {group_id:2, free_times:1, baodi_count:3,  day_count:0, is_open:1},
         {group_id:1, free_times:1, baodi_count:11, day_count:0, is_open:1}]
       ← ★ **每组每天 1 次免费抽**（用户说的「每天1次免费抽战体」对）
```

## 协议（`heaven_controller.lua` 注释原文）

```
25200 {}                       天界基礎數據（章节+次数）
25201 {id}                     某一章節數據
25205 {id, order_id}           挑戰關卡
25206                          挑戰結算
25207 {}                       購買次數
25208 {id, order_id}           掃蕩
25210 {type}                   阵型数据
25215 {id, award_id}           領取章節獎勵
25217 {group_id, times, recruit_type}   ★ 神裝抽獎
25219 {}                       神裝相關數據
25231 {group_id, id}           ★ 領取保底禮包
```

## ★★★ 安全边界

`HeavenConst.Dial_Way = {Free=1, Item=2, Gold=3}`
⇒ **只用 `recruit_type=1`（免费）抽**，`free_times<=0` 就**不抽**。
**绝不用道具/元宝抽。**

## 章节奖励

`25215 {id, award_id}` —— `award_info[].flag==0` 表示**未领**。
每章有 3 档奖励（award_id 1/2/3，对应不同星级门槛）。
"""
import sys

sys.stdout.reconfigure(encoding="utf-8") if sys.stdout else None

# ★ 抽奖类型（`HeavenConst.Dial_Way`）
DIAL_FREE = 1     # 免費抽
DIAL_ITEM = 2     # 道具抽（我们不用）
DIAL_GOLD = 3     # 元寶抽（我们不用）

# ★ 章节奖励档位名（`heaven_star_award_window` / star 门槛）
STAR_TIER = {1: "★", 2: "★★", 3: "★★★"}

# ★★★ award_info.flag 语义（**权威定义**）
#
# `game/heaven/view/heaven_star_award_window.lua:228` 注释原文：
# ```lua
# -- 0:未達成 1:可領取  2:已領取
# function HeavenStarAwardItem:getAwardStatus( award_id )
# ```
#
# ★ 我一开始判成「0=未领」⇒ **判反了**，去领了 47 个「未達成」的档，
#   服务端回 code=0（失败）。实测本账号 48 章的 award_info 是
#   `[{id:1,flag:2},{id:2,flag:2},{id:3,flag:0}]`
#   ⇒ 前两档**已领**（2），第三档**未達成**（0，星级不够）。
AWARD_NOT_REACHED = 0     # 未達成（★ 不领）
AWARD_CLAIMABLE = 1       # 可領取（★ 只领这个）
AWARD_CLAIMED = 2         # 已領取


def chapter_plan(base):
    """★ 生成章节奖励领取计划（**只领 flag==1「可領取」**）。

    Args:
        base: `25200` 回包

    Returns:
        `[(ch_id, award_id, tier_name), ...]`
    """
    out = []
    for ch in ((base or {}).get("chapter_info") or []):
        cid = ch.get("id")
        for a in (ch.get("award_info") or []):
            # ★★★ 只领 flag==1（可領取）；0=未達成 / 2=已領取 都跳过
            if a.get("flag") == AWARD_CLAIMABLE:
                out.append((cid, a.get("id"),
                            STAR_TIER.get(a.get("id"), f"档{a.get('id')}")))
    return out



def _drain(cli, secs=4.0, quiet=0.6):
    """★ 收一段时间的推送（`25217` 成功会推 `25219`）。

    参考 `task_feature._drain` 的做法（收到包 + 静默就提前返回）。
    """
    import time as _t
    out = {}
    t0 = _t.time()
    last_rx = None
    while _t.time() - t0 < secs:
        try:
            got = cli.pump(seconds=0.3)
        except Exception:
            break
        if got:
            for c, dd in got:
                out.setdefault(c, []).append(dd)
            last_rx = _t.time()
        elif last_rx and (_t.time() - last_rx) >= quiet:
            break
    return out


def draw_free(r, group_id, log=None, secs=8.0):
    """★★ 免费抽一次神裝（**发命令 + 收推送**）。

    ★ 为什么不用 `r.send`：`25217` 成功时**回包走推送 25219**，
      `r.send` 的内部 pump 会把推送吃掉 ⇒ 看起来"无回包"。
      （实测：免费次数 1→0、all_award_count 77→78，但 `send` 返回 None）

    Returns:
        `{"ok": bool, "code": int|None, "free_before": int,
          "free_after": int, "pushed": [...], "msg": str}`
    """
    log = log or (lambda s: None)
    cli = getattr(r, "cli", None)
    if cli is None:
        return {"ok": False, "msg": "无 cli"}

    # ① 先记抽前的免费次数
    pre = r.send(25219, {}, secs=6) or {}
    free_before = None
    for g in (pre.get("recruit_list") or []):
        if g.get("group_id") == group_id:
            free_before = g.get("free_times")
            break

    # ② ★ 发命令（不用 send，避免 pump 吃掉推送）
    try:
        cli.send(25217, {"group_id": group_id, "times": 1,
                         "recruit_type": DIAL_FREE})
    except Exception as e:
        return {"ok": False, "msg": f"发包失败 {type(e).__name__}: {e}",
                "free_before": free_before, "free_after": free_before}

    # ③ 收推送
    got = _drain(cli, secs, 0.6)
    pushed = sorted(got)
    log(f"      推送: {pushed}")

    # ④ 从推送（或再查一次）里读结果
    res19 = None
    for d in (got.get(25219) or []):
        res19 = d
        break
    if res19 is None:
        # 推送没到 ⇒ 主动查一次
        res19 = r.send(25219, {}, secs=6) or {}
    free_after = None
    for g in (res19.get("recruit_list") or []):
        if g.get("group_id") == group_id:
            free_after = g.get("free_times")
            break

    # ⑤ 判定成功：免费次数**减少**了 或 收到 25217 回包
    code = None
    for d in ((got.get(25217) or [])[:1]):
        code = (d or {}).get("code")
    ok_flag = False
    if isinstance(free_before, int) and isinstance(free_after, int):
        ok_flag = free_after < free_before
    if code == 1:
        ok_flag = True
    msg = ""
    for d in ((got.get(25217) or [])[:1]):
        msg = (d or {}).get("msg") or ""

    return {"ok": ok_flag, "code": code, "free_before": free_before,
            "free_after": free_after, "pushed": pushed, "msg": msg}

def free_draw_plan(t19):
    """★ 生成免费抽奖计划（**只抽免费的**）。

    Args:
        t19: `25219` 回包

    Returns:
        `[{"group_id":.., "times":1, "recruit_type":1, "free_times":..}, ...]`
    """
    out = []
    for g in ((t19 or {}).get("recruit_list") or []):
        ft = int(g.get("free_times") or 0)
        if ft > 0 and g.get("is_open"):
            out.append({"group_id": g.get("group_id"),
                        "times": 1,
                        "recruit_type": DIAL_FREE,   # ★ 只抽免费
                        "free_times": ft})
    return out


def run_heaven_ruins(r, log=None, claim_award=True, free_draw=True,
                     sweep=False, max_sweep=3, max_draw=2, dry=True):
    """★ 执行遺跡探索：领章节奖励 + 免费抽神裝（**不花元宝**）。

    Args:
        claim_award: 领章节奖励（25215）
        free_draw:  免费抽神裝（25217，只 recruit_type=1）
        sweep:      扫荡 3 星关（25208）
        max_sweep:  最多扫几关
        max_draw:   最多抽几组
        dry:        True=只看不发

    Returns:
        `{done, awards, draws, sweeps, stopped_by}`
    """
    log = log or (lambda s: None)
    base = r.send(25200, {}, secs=8)
    if not base:
        return {"done": 0, "stopped_by": "25200 无回包（功能未开放）"}

    chs = base.get("chapter_info") or []
    log(f"  25200 章节 {len(chs)} 个，剩余挑战次数 "
        f"{base.get('count')}，max_dun_id={base.get('max_dun_id')}")

    res = {"done": 0, "awards": [], "draws": [], "sweeps": [],
           "stopped_by": ""}

    # ---- ① 章节奖励 ----
    if claim_award:
        todo = chapter_plan(base)
        log(f"  章节未领奖励 {len(todo)} 个")
        if todo and dry:
            log(f"    (dry) 将领: {todo[:6]}")
        for cid, aid, tier in (todo if not dry else []):
            rr = r.send(25215, {"id": cid, "award_id": aid}, secs=8)
            good = bool(rr) and rr.get("code") == 1
            res["awards"].append({"ch": cid, "award": aid, "code":
                                  (rr or {}).get("code")})
            res["done"] += 1 if good else 0
            log(f"    25215 第{cid}章 {tier} 奖励 -> "
                f"code={(rr or {}).get('code')}")
            if good:
                base = r.send(25200, {}, secs=6) or base

    # ---- ② 免费抽神裝（★ 只抽免费）----
    if free_draw:
        t19 = r.send(25219, {}, secs=7)
        if t19:
            plan = free_draw_plan(t19)
            log(f"  神裝抽奖：{len(plan)} 组有免费次数（"
                f"{[(p['group_id'], p['free_times']) for p in plan]}）")
            for p in plan[:max_draw]:
                if dry:
                    log(f"    (dry) 免费抽组{p['group_id']} "
                        f"（剩 {p['free_times']} 次）")
                    continue
                rr = r.send(25217, {"group_id": p["group_id"],
                                    "times": p["times"],
                                    "recruit_type": DIAL_FREE}, secs=10)
                code = (rr or {}).get("code")
                good = code == 1
                res["draws"].append({"group": p["group_id"], "code": code})
                res["done"] += 1 if good else 0
                log(f"    25217 免费抽组{p['group_id']} times=1 "
                    f"type=1(免費) -> code={code}")
                # ★ 安全阀：若回"需元宝/道具"字样立刻停
                msg = (rr or {}).get("msg") or ""
                if not good and any(k in msg for k in
                                    ("元寶", "钻石", "道具", "不足")):
                    res["stopped_by"] = f"抽奖受限（{msg}）⇒ 停止"
                    log(f"      ⛔ {res['stopped_by']}")
                    break
        else:
            log("  25219 无回包（神裝功能未开放）")

    # ---- ③ 扫荡 3 星关（可选）----
    if sweep:
        todo = []
        for ch in chs[:8]:
            for du in (ch.get("dun_info") or []):
                if du.get("state") == 2 and (du.get("star") or 0) >= 3:
                    todo.append((ch.get("id"), du.get("id")))
        for cid, oid in todo[:max_sweep]:
            if dry:
                continue
            rr = r.send(25208, {"id": cid, "order_id": oid}, secs=10)
            good = bool(rr) and rr.get("code") == 1
            res["sweeps"].append({"ch": cid, "order": oid,
                                  "code": (rr or {}).get("code")})
            res["done"] += 1 if good else 0
            log(f"    25208 扫荡 {cid}/{oid} -> "
                f"code={(rr or {}).get('code')}")

    return res
