#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★ 活动刷新周期分类 —— 给 `activity_hub` 抓来的东西分门别类。

## 为什么

用户的要求：
> 「框架肯定是要你在框架的基础上搭建啊，而不是专门分一个叫做框架的东西出来，
>   可以给这里面抓的东西专门开一个，比如叫什么**每周活动**，
>   还有一些东西是**每14天刷新一次**的」

⇒ 框架是**底座**，不该单独占一个叫「框架」的任务；
   应该按**刷新周期**把它抓到的活动分成 每周 / 双周 / 每日 / 常驻。

## 周期怎么来的

**活动轮换没有配置表**（已由 `activity_rotation` agent 从源码确证）：
客户端只在登录请求一次 `16601`，之后本地每秒 `remain_sec -= 1`。
⇒ **只能从 `16601` 的实测数据反推周期**。

### 反推方法：按「绝对结束时刻」分桶

同一轮批次的活动**结束时刻完全相同**（都对齐到 0 点）。
```
abs_end = now + remain_sec
```
把 `abs_end` 相同的活动归为一桶，桶之间的间隔就是周期。

**实测**（2026-10-12 周一）：
```
结束 10-13（周二）  1 个   累計充值
结束 10-15（周四） 26 个   ★ 主批
结束 10-16（周五）  2 个   盛典卡池 / 緋刃出鞘
结束 10-17（周六）  1 个   禮包搶購
结束 10-22（周四）  2 个   ★ 樱花妹·阿璃 / 阿璃試煉
常驻                7 个   成長基金 / 週一補給 / 決勝特權 …
```
主批(10-15) 与 长批(10-22) **差 604800 秒 = 恰好 7 天**
⇒ 长批若是与主批同时开始，则它是 **14 天周期**。

## 三层数据来源（优先级从高到低）

1. `activity_cadence.json` 的 `per_bid[bid].period_days`（人工/agent 确认过）
2. `activity_cadence.json` 的 `buckets.*.bids`（按桶列）
3. **启发式兜底**：`remain_sec == 0` ⇒ 常驻；否则按天数粗分
"""
import json
import os
import time

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in __import__("sys").path:
    __import__("sys").path.insert(0, HERE)
try:
    __import__("sys").stdout.reconfigure(encoding="utf-8")
except Exception:
    pass

CADENCE_FILE = os.path.join(HERE, "activity_cadence.json")

# ★★ 每周活动的轮换锚点（**用户实测确认**）
#

#
# 我的实测（`16605` 绝对时间戳）完全对上：
#     1791993599 = 2026-10-14 23:59:59（周三）≡ 2026-10-15 00:00（周四）
#     26 个主批活动全部结束于这一刻  ← 正是「周四 0 点」
#
# ★ 时间表示法：`16605` 返回 **23:59:59**（该日最后一秒），
#   而 `16601` 的 `remain_sec` 反算会得到次日 **00:00:00**（+15s 漂移）。
#   两者是同一瞬间 ⇒ 表述统一用「**周四 00:00**」。
ANCHOR = {
    "weekday": 4,
    "weekday_cn": "周四",
    "hour": 0,
    "desc": "每周活动结束/轮换于**周四 00:00**（用户实测确认）",
    "evidence": "16605 主批 26 个活动 end_time=1791993599 "
                "= 2026-10-14 23:59:59 周三 ≡ 2026-10-15 00:00 周四",
    "tier": "Observed（用户确认 + 16605 实测）",
}

# 周期分类定义（顺序即界面顺序）
KINDS = [
    ("weekly",    "每周活动", 7),
    ("biweekly",  "双周活动", 14),
    ("daily",     "每日活动", 1),
    ("permanent", "常驻活动", 0),
    ("other",     "其他活动", -1),
]
KIND_CN = {k: cn for k, cn, _ in KINDS}
KIND_DAYS = {k: d for k, _, d in KINDS}


def _r_send(r, cmd, vals=None, secs=7.0):
    """发包（走 `activity_hub._r_send` 以复用参数校验）。"""
    try:
        import activity_hub as AH
        return AH._r_send(r, cmd, vals, secs)
    except Exception:
        try:
            return r.send(cmd, vals or {}, secs=secs)
        except Exception:
            return None


def query_end_times(r, bids=None, secs=10.0):
    """★★ 用 `16605 {bid_list}` 拿**绝对结束时间戳**（权威，覆盖 39/39）。

    ★★ 为什么用它而不用 `now + remain_sec`（`probe_cadence` agent 发现）：
        `16601` 的 `remain_sec` 反算会有 **+15 秒漂移**且**依赖本地时钟**；
        `16605` 直接给服务端绝对 Unix 时间戳。

    ★ **时间表示法坑**：`16605` 返回 **23:59:59**（该日最后一秒），
      而 `now + remain_sec` 会得到次日 **00:00:00** —— 同一瞬间，表示法不同。
      ```
      1791993599 = 2026-10-14 23:59:59（周三） ≡ 2026-10-15 00:00:00（周四）
      ```
      ⇒ 锚点表述用「**周三 24:00 = 周四 00:00**」以对齐两个来源。

    ★ 字段是 `bid_list = [{bid}]`（**不是** `id_list`，那是 `16620` 的）。
      实测一次 39 个 OK；太大就分批。

    返回 `{bid: {"code":…, "end_time":…}}`。
    """
    if bids is None:
        bids = [x.get("bid") for x in open_activities(r)]
    bids = [b for b in (bids or []) if b]
    out = {}
    CH = 20
    for i in range(0, len(bids), CH):
        part = bids[i:i + CH]
        d = _r_send(r, 16605, {"bid_list": [{"bid": b} for b in part]}, secs)
        for it in ((d or {}).get("status") or []):
            if isinstance(it, dict) and it.get("bid"):
                out[it["bid"]] = it
        if not out:
            continue
    return out


def is_permanent(bid, ends=None, act=None):
    """★ 判断一个活动是否**真常驻**。

    ★★ 踩过的坑（我实测纠正了 agent 的判据）：
        agent 建议「用 `16605.code != 1` 判常驻」——
        但实测**那 7 个 `remain_sec==0` 的活动在 `16605` 里全是 `code=1`**，
        所以 `code` **区分不了**。
        而 `end_time == 0` 才是有效信号。

        但 **`end_time == 0` 也只是「服务端没给结束时间」**，
        **不等于真常驻** —— 实测 `993107 週一補給` 的 `16605.end_time == 0`，
        可它的专用命令 `30116` 回 `end_time=26716`（倒计时）
        → 归零 = **次日 00:00**（周开、当日结束，出现周期 7 天）。

    ⇒ 判定顺序：
        ① `end_time` 有值  → **不是常驻**
        ② `end_time == 0`  → 查该活动有没有**专用查询命令**
             - 有且拿到倒计时 → **不是常驻**（按周期活动处理）
             - 没有            → **常驻**（`993109 榮耀特權` 就是这种：
                                 全 src_lua 搜不到它的面板实现）
    """
    e = (ends or {}).get(bid) or {}
    if e.get("end_time"):
        return False, "16605.end_time 有值"
    # ★ 专用命令里能拿到倒计时的，不是常驻
    SPEC = {
        993107: ("週一補給", 30116),
    }
    sp = SPEC.get(bid)
    if sp:
        return False, f"{sp[0]} 走 {sp[1]}（周开、当日结束）"
    return True, "无结束时间且无专用倒计时命令"


def load():
    """读 `activity_cadence.json`（缺了返回空壳）。

    ★ 该文件由 `probe_cadence` agent 产出，含：
        `per_bid[bid].period_days`   ← 逐活动周期（优先级最高）
        `buckets.<kind>.bids`        ← 按桶列
        `batches_by_end_instant`     ← 按绝对结束时刻分桶（权威）
        `authoritative_oracles`      ← `16605`/`16660`/`10925`/`30116` 说明
    """
    if not os.path.exists(CADENCE_FILE):
        return {"_missing": True, "per_bid": {}, "buckets": {}}
    try:
        return json.load(open(CADENCE_FILE, encoding="utf-8"))
    except Exception as e:
        return {"_error": str(e), "per_bid": {}, "buckets": {}}


def bucket_ends(acts, now=None):
    """★ 按「绝对结束时刻」把活动分桶。

    返回 `{对齐到分钟的 abs_end: [活动, ...]}`（`remain_sec==0` 的另放）。
    """
    now = now or time.time()
    out, perm = {}, []
    for a in acts:
        rs = a.get("remain_sec") or 0
        if not rs:
            perm.append(a)
            continue
        key = int((now + rs) // 60 * 60)
        out.setdefault(key, []).append(a)
    return out, perm


def infer_periods(acts, now=None):
    """★ 从分桶**反推**周期（启发式兜底）。

    ★★ 基准怎么选（踩过一次）：
        第一版我拿了**最早的桶**当基准 —— 那是「累計充值」单独一桶（1 个活动），
        导致 26 个活动的主批被算成 9 天，全落进「其他」。
        **正确做法：拿最大的桶当基准** —— 那是本轮的**主批**（每周批次）。

    然后：
        与主批同桶          ⇒ 7 天（每周）
        比主批晚 7 天       ⇒ 14 天（双周）★ 实测 604800 秒 = 恰好 7 天
        比主批晚 N 天       ⇒ 7 + N 天（但 N≠7 时通常是独立周期，标 -1 待确认）

    返回 `{bid: period_days}`（`-1` = 单快照推不出，待配置证据）。
    """
    now = now or time.time()
    buckets, perm = bucket_ends(acts, now)
    out = {}
    for a in perm:
        if a.get("bid"):
            out[a["bid"]] = 0          # 常驻
    if not buckets:
        return out

    # ★ 最大的桶 = 本轮主批（每周批次）
    base_end = max(buckets, key=lambda k: len(buckets[k]))
    for end, lst in buckets.items():
        delta_days = round((end - base_end) / 86400)
        if delta_days == 0:
            period = 7                 # 与主批同批 ⇒ 每周
        elif delta_days == 7:
            period = 14                # 比主批晚 7 天 ⇒ 双周
        elif delta_days == 14:
            period = 21
        else:
            # 单快照推不出（可能是独立周期，等配置证据）
            period = -1
        for a in lst:
            if a.get("bid"):
                out[a["bid"]] = period
    return out


def cadence_of(bid, acts=None, now=None, data=None):
    """★ 查一个活动的周期（天）。

    优先级：
        ① `activity_cadence.json` 的 `per_bid[bid].period_days`（确认过）
        ② `buckets.*.bids` 里列了这个 bid
        ③ 启发式反推（`infer_periods`）

    返回 `(period_days, 来源说明)`。
    """
    d = data if data is not None else load()
    # ① per_bid
    pb = (d.get("per_bid") or {}).get(str(bid))
    if isinstance(pb, dict) and pb.get("period_days") is not None:
        return int(pb["period_days"]), "cadence.json/per_bid"
    # ② buckets
    for k, v in (d.get("buckets") or {}).items():
        bids = [str(x) for x in (v.get("bids") or [])]
        if str(bid) in bids:
            pd = v.get("period_days")
            if pd is None:
                pd = KIND_DAYS.get(k, -1)
            return int(pd), f"cadence.json/buckets.{k}"
    # ③ 启发式
    if acts:
        inf = infer_periods(acts, now)
        if bid in inf:
            return inf[bid], "启发式反推"
    return -1, "未知"


def kind_of(period_days):
    """周期天数 → 分类键。"""
    if period_days == 0:
        return "permanent"
    if period_days == 1:
        return "daily"
    if period_days == 7:
        return "weekly"
    if period_days == 14:
        return "biweekly"
    return "other"


def split(acts, now=None, ends=None):
    """★ 把在开活动按周期分成 `{kind: [活动, ...]}`。

    `ends` 可传入 `query_end_times()` 的结果（**推荐**）——
    有了绝对 `end_time` 就能**准确判常驻**（`end_time==0` 且无专用倒计时命令）。

    返回 `(分组, 明细)`：
        分组 = `{"weekly": [...], "biweekly": [...], ...}`
        明细 = `{bid: {"period_days": N, "kind": "weekly", "src": "…"}}`
    """
    data = load()
    now = now or time.time()
    groups = {k: [] for k, _, _ in KINDS}
    detail = {}
    for a in acts:
        bid = a.get("bid")
        if not bid:
            continue
        pd, src = cadence_of(bid, acts, now, data)
        # ★★ 用 `16605` 的绝对 end_time 复核「常驻」
        if ends is not None:
            perm, why = is_permanent(bid, ends, a)
            if not perm and pd == 0:
                # 服务端有结束时间（或专用命令给倒计时）⇒ 不是常驻
                pd = 7 if bid == 993107 else -1
                src = f"16605复核（{why}）"
            elif perm and pd != 0:
                pd = 0
                src = f"16605复核（{why}）"
        k = kind_of(pd)
        detail[bid] = {"period_days": pd, "kind": k, "src": src,
                       "title": a.get("title"),
                       "end_time": ((ends or {}).get(bid) or {}).get("end_time")}
        groups[k].append(a)
    return groups, detail


def summary(acts, now=None):
    """给 GUI 用的摘要：每个分类有几个活动、几个可领。"""
    groups, detail = split(acts, now)
    return {k: {"cn": KIND_CN[k], "period_days": KIND_DAYS[k],
                "n": len(v), "bids": [x.get("bid") for x in v]}
            for k, v in groups.items()}
