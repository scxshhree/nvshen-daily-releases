#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★★ 陣營秘境（赤壁之戰）—— 5 个阵营神殿，按 camp 组阵容。

> 「你看看游戏里还有哪些缺少的东西没写，比如什么阵营秘境，boos秘境啥的」

## ★ 我之前的错误
`task_feature.mk_element()` 有 115 行，发了 25000-25003，但：
```python
# 旧实现（错的）：用 11211 的默认阵容
d = r.send(11211, {"type": 7})
pos = d["pos_info"]        # ← 全是自己的主力（同阵营）
r.send(25001, {"type": t, "boss_id": 0, ...})
# ⇒ 实测返回「不滿足上陣夥伴需求」或「今日無法挑戰該神殿」
```

**真相：每关都要求「上阵 N 位指定阵营的伙伴」，而且 boss_id 是关卡 id 不是 0。**

## 协议（`game/element/element_controller.lua`）
```
25000 {}                                    -> {day, num, buy_num, pr_buy_num,
                                                refresh_time, list:[{type, group, boss_id, endtime}]}
25001 {type, boss_id, formation_type, pos_info:[{pos,id}], hallows_id}  -> 挑战
25002 {type, boss_id}                       -> 扫荡
25003 {}                                    -> 买次数
25004 {}                                    -> 次数刷新
25005 {}                                    -> 最大关卡数更新
```

## ★★★ 完整规则（`element_temple_data.lua` 原文）

### 5 个秘境 + 开放日
```lua
[1] = {type=1, name="冰海軍秘境",   group={1,2,11,12}, open_day={1,6,7}}
[2] = {type=2, name="熔岩團秘境",   group={3,4,13,14}, open_day={3,6,7}}
[3] = {type=3, name="暴風隊秘境",   group={5,6,15,16}, open_day={5,6,7}}
[4] = {type=4, name="登神者秘境",   group={7,8,17,18}, open_day={2,6,7}}
[5] = {type=5, name="異化魔秘境",   group={9,10,19,20}, open_day={4,6,7}}
```
**open_day 是星期几（1=周一 … 7=周日，6/7 全部开）。**

### 常量
```lua
join_lev       = 90      -- 指挥官 90 级开启
refresh_time   = 10800   -- 挑战次数刷新（3 小时）
refresh_number = 10      -- 挑战次数上限
challenge_free = 2       -- 特权每日赠送
```

### ★ 关卡要求（`data_customs`，20 组 × 每组 10 关）
```lua
[14] = {                                  -- group=14（熔岩團秘境用）
  [1] = {group=14, id=1, limit={{1,1}},
         limit_desc="本關需上陣1位冰海軍夥伴",
         unit_id=35121, power=440583, limit_dun_id=0},
  [2] = {group=14, id=2, limit={{1,2}}, ... "本關需上陣2位冰海軍夥伴" ...},
  [4] = {group=14, id=4, limit={{1,3}}, ... 3 位 ...},
  [6] = {group=14, id=6, limit={{1,4}}, ... 4 位 ...},
}
```

**★ `limit={{camp, count}}` —— 需要 `count` 位 `camp` 阵营的伙伴上阵。**
**★ 注意交叉：熔岩團秘境（type=2）要求「冰海軍(camp=1)」伙伴！**

| 秘境 type | group | 要求 camp | 阵营名 |
|---|---|---|---|
| 1 冰海軍 | 1,2,11,12 | 需查配置 | — |
| 2 熔岩團 | 3,4,13,14 | **1 冰海軍** | 交叉 |
| 3 暴風隊 | 5,6,15,16 | 需查配置 | — |
| 4 登神者 | 7,8,17,18 | 需查配置 | — |
| 5 異化魔 | 9,10,19,20 | 需查配置 | — |

### 实测错误信息对照
```
"今日無法挑戰該神殿"        → type 不对（今天没开）
"本關卡已通關"             → 该关已过
"不滿足上陣夥伴需求"        → ★ limit 没满足（阵营/数量不对）
"請先通關前置關卡"          → limit_dun_id 没打
```

## 实测（2026-10-19，day=3 周三 ⇒ 只开 type=2 熔岩團）
```
25000 -> {day:3, num:10, buy_num:0, list:[
            {type:5, group:9,  boss_id:0},
            {type:4, group:17, boss_id:0},
            {type:3, group:16, boss_id:0},
            {type:2, group:14, boss_id:0, endtime:1792598400},
            {type:1, group:1,  boss_id:0}]}

25001 {type:2, boss_id:1} -> "不滿足上陣夥伴需求"    ← 关卡对了，阵容不对
25001 {type:2, boss_id:2} -> "請先通關前置關卡"      ← 前置没打
25001 {type:1..5, boss_id:0} -> "今日無法挑戰該神殿"/"本關卡已通關"
```
"""
import os
import sys
import time
from copy import deepcopy

sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)

try:
    from paths import APP_DIR as HERE
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)

CMD_ET_INFO = 25000      # 基礎數據
CMD_ET_FIGHT = 25001     # 挑战
CMD_ET_SWEEP = 25002     # 扫荡
CMD_ET_BUY = 25003       # 买次数
CMD_ET_REFRESH = 25004   # 次数刷新
CMD_ET_MAXDUN = 25005    # 最大关卡数

# ★ 5 个秘境（element_temple_data.data_base 原文）
TEMPLES = {
    1: {"name": "冰海軍秘境", "groups": (1, 2, 11, 12), "open_day": (1, 6, 7)},
    2: {"name": "熔岩團秘境", "groups": (3, 4, 13, 14), "open_day": (3, 6, 7)},
    3: {"name": "暴風隊秘境", "groups": (5, 6, 15, 16), "open_day": (5, 6, 7)},
    4: {"name": "登神者秘境", "groups": (7, 8, 17, 18), "open_day": (2, 6, 7)},
    5: {"name": "異化魔秘境", "groups": (9, 10, 19, 20), "open_day": (4, 6, 7)},
}

# ★ 常量
JOIN_LEV = 90
REFRESH_NUMBER = 10
CHALLENGE_FREE = 2

# ★★★ 2026-10-19 实测修正：**camp 不能硬编码，必須從 group 的 limit 讀**
#
#   實測（element_temple.py --limits）：
#   ```
#   group=1/2   limit=[(3,1)]  本關需上陣 1 位暴風隊夥伴
#   group=3/4   limit=[(1,1)]  本關需上陣 1 位冰海軍夥伴
#   group=5/6   limit=[(2,1)]  本關需上陣 1 位熔岩團夥伴
#   ```
#   ⇒ 熔岩團秘境（type=2）用 group=14 ⇒ limit=[(1,N)] ⇒ 要**冰海軍**
#   ⇒ 但 group=3/4（也屬於熔岩團秘境）也是 camp=1
#   ⇒ **正確做法：用服務端回的 `group` 去查 `limits[group][stage].limit`**
_TEMPLE_CAMP = {}     # 保留為降級用；正常路徑不用

_CAMP_NAME = {1: "冰海軍", 2: "熔岩團", 3: "暴風隊", 4: "光", 5: "暗", 0: "?"}


def _send(r, cmd, body=None, secs=10.0):
    try:
        return r.send(cmd, body or {}, secs=secs) or {}
    except Exception:
        return {}


def _cfg_dir():
    """找真配置目录。"""
    try:
        import game_data as GD
        return GD.cfg_dir()
    except Exception:
        for p in (os.path.join(HERE, "src_lua", "config"),
                  os.path.join(os.path.dirname(HERE), "src_lua", "config")):
            if os.path.isdir(p):
                return p
    return ""


def load_stage_limits():
    """★ 读 `element_temple_data.lua` 的 `data_customs`，返回关卡要求。

    Returns:
        `{group: {id: {"limit": [(camp, num)], "power":, "desc":}}}`
    """
    import re
    p = os.path.join(_cfg_dir(), "element_temple_data.lua")
    out = {}
    if not os.path.isfile(p):
        return out
    try:
        t = open(p, encoding="utf-8", errors="replace").read()
    except Exception:
        return out
    i = t.find("data_customs = {")
    if i < 0:
        return out
    seg = t[i:]
    for m in re.finditer(
            r"\[(\d+)\]\s*=\s*\{group=(\d+),\s*id=(\d+),\s*limit=\{(.+?)\},\s*"
            r"limit_desc=\"([^\"]*)\".*?power=(\d+)", seg):
        gid, group, sid = int(m.group(2)), int(m.group(2)), int(m.group(3))
        lim_raw = m.group(4)
        lim = []
        for mm in re.finditer(r"\{(\d+),(\d+)\}", lim_raw):
            lim.append((int(mm.group(1)), int(mm.group(2))))
        out.setdefault(group, {})[sid] = {
            "limit": lim, "power": int(m.group(6)),
            "desc": m.group(5)}
    return out


def today_open_temples(day=None):
    """★ 今天开哪些秘境（day: 1=周一 … 7=周日，None=从服务端读）。"""
    import datetime
    if day is None:
        day = datetime.datetime.now().isoweekday()
    return [t for t, v in TEMPLES.items() if day in v["open_day"]]


def _partners_by_camp(r, camp, top=5):
    """★ 按 camp 取战力最高的伙伴，组成 `pos_info`。

    ## 关键：`11000` 返回的伙伴**没有 camp 字段**
    ⇒ 必须用 `bid` 反查 `game_data.load_partners()` 的 `camp`。
    """
    import game_data as GD
    pmap = GD.load_partners()
    # ★★★ 2026-10-19 實測：`11000` 回包不穩（有時 None / 有時 301 筆）
    #   ⇒ 加檔存（同一個 r 只拉一次）+ 多輪重試
    cache = getattr(r, "_et_ps_cache", None)
    if cache:
        ps = cache
    else:
        ps = []
        for _t in range(5):
            d = _send(r, 11000, secs=14)
            ps = d.get("partners") or []
            if ps:
                try:
                    r._et_ps_cache = ps
                except Exception:
                    pass
                break
            time.sleep(1.2)
    hit = []
    for p in ps:
        bid = p.get("bid")
        info = pmap.get(bid) or {}
        if int(info.get("camp") or 0) != camp:
            continue
        hit.append((int(p.get("power") or 0), p.get("partner_id"), bid))
    hit.sort(key=lambda x: -x[0])
    # ★★★ 2026-10-19 實測修正：服務端判「相同夥伴」是按 **`bid`**，不是 `partner_id`！
    #
    #   實測：`11000` 返 301 個夥伴
    #     partner_id 全唯一（沒重複）
    #     bid 有重複：10504/10505/10506/10507/10508...
    #   ⇒ 傳 partner_id 去重仍會報「不能同時上陣 2 個相同夥伴」
    #   ⇒ **必須按 bid 去重**
    seen = set()
    out = []
    for _pw, pid, bid in hit:
        if bid in seen:
            continue
        seen.add(bid)
        out.append({"pos": len(out) + 1, "id": pid})
        if len(out) >= top:
            break
    return out


def _team_with_fill(r, camp, need, size=6):
    """★★★★★ 組隊：**滿足阵營人數 + 其餘位置用最強夥伴補滿**

    ## ★★ 2026-10-22 用户纠正（重大）
    > 「陣營秘境是何意味，我這些角色的練度完全夠從1打到10隨便過的啊，
    >   是不是你只會上光，不會上暴走浪花那種強力sp，
    >   直接走5+1或者4+2就行了，不用走純種的啊」

    ## 舊邏輯（錯的）
    ```python
    top = max(1, min(5, need))        # 需 1 個就只上 1 個！
    pos = _partners_by_camp(r, camp, top=top)
    # ⇒ 第1關需 1 位光 ⇒ 只上 1 个光 ⇒ 1 打 6 ⇒ 必敗
    ```

    ## 正確邏輯
    ```
    第1關 需 1 位光 ⇒ 上 1 光 + 5 最強 = 6 人   (1+5)
    第2關 需 2 位光 ⇒ 上 2 光 + 4 最強 = 6 人   (2+4)
    第4關 需 3 位光 ⇒ 上 3 光 + 3 最強 = 6 人   (3+3)
    第11關 需 5 位光 ⇒ 上 5 光 + 1 最強 = 6 人  (5+1)
    ```
    **⇒ 用户說的「5+1 或 4+2」就是這個意思。**

    Args:
        camp: 要求的阵營
        need: 該阵營需要幾個
        size: 上陣人數（最大 6）
    """
    import game_data as GD
    pmap = GD.load_partners()
    cache = getattr(r, "_et_ps_cache", None)
    if cache:
        ps = cache
    else:
        ps = []
        for _t in range(5):
            d = _send(r, 11000, secs=14)
            ps = d.get("partners") or []
            if ps:
                try:
                    r._et_ps_cache = ps
                except Exception:
                    pass
                break
            time.sleep(1.2)
    # 按戰力降序全部夥伴
    all_p = sorted(ps, key=lambda x: -(int(x.get("power") or 0)))
    seen = set()
    picked = []
    # ① 先選 `need` 個該阵營的（戰力降序）
    for p in all_p:
        if len(picked) >= need:
            break
        bid = p.get("bid")
        info = pmap.get(bid) or {}
        if int(info.get("camp") or 0) != camp:
            continue
        if bid in seen:
            continue
        seen.add(bid)
        picked.append({"pos": len(picked) + 1, "id": p.get("partner_id")})
    # ② 其餘位置用最強夥伴補滿（不限阵營）
    for p in all_p:
        if len(picked) >= size:
            break
        bid = p.get("bid")
        if bid in seen:
            continue
        seen.add(bid)
        picked.append({"pos": len(picked) + 1, "id": p.get("partner_id")})
    return picked


def fight_with_skip(r, cmd, body, log=None, secs=20.0, skip_cmd=20062):
    """element_temple"""
    log = log or (lambda s: None)
    out = {"ok": False, "frames": [], "secs": 0.0, "result": None,
           "rewards": [], "skipped": False}
    cli = getattr(r, "cli", None)
    if cli is None:
        out["msg"] = "无 cli"
        return out
    t0 = time.time()
    try:
        cli.send(cmd, body)
    except Exception as e:
        out["msg"] = f"{type(e).__name__}: {e}"
        return out
    got = []
    seen_20002 = False
    t1 = time.time()
    while time.time() - t1 < secs:
        try:
            for c, dd in cli.pump(seconds=0.4):
                got.append((c, dd))
                # ★ 收到回合開始 ⇒ 立刻跳過
                if c == 20002 and not seen_20002:
                    seen_20002 = True
                    try:
                        cli.send(skip_cmd, {})
                        out["skipped"] = True
                        log(f"    ★ {c} 收到（{time.time()-t0:.1f}s）⇒ 發 {skip_cmd} 跳過")
                    except Exception:
                        pass
                if c == 20006:
                    out["result"] = dd.get("result")
                    out["rewards"] = dd.get("item_rewards") or []
                    break
        except Exception:
            break
        if any(c == 20006 for c, _ in got):
            break
    out["frames"] = [c for c, _ in got]
    out["secs"] = round(time.time() - t0, 1)
    out["ok"] = out["result"] == 1
    return out


def _legacy_element_temple(r, log=None, dry=False, want_temple=None,
                   max_fight=10, buy_limit=0):
    """★★★ 陣營秘境一条龙：查开放 → 按 camp 组阵容 → 逐关打 → 扫荡。

    Args:
        want_temple: 指定 type（None=自动挑今天开的）
        max_fight: 最多打几次
        buy_limit: 买几次次数（0=不买）
    """
    log = log or (lambda s: None)
    out = {"ok": False, "fights": 0, "sweeps": 0, "temple": 0,
           "stages": [], "msg": ""}
    d = _send(r, CMD_ET_INFO, secs=10)
    if not d:
        out["msg"] = "25000 无回包"
        log("  " + out["msg"])
        return out
    day = d.get("day")
    num = int(d.get("num") or 0)
    lst = d.get("list") or []
    log(f"  25000 day={day} 次数={num} buy={d.get('buy_num')} 秘境{len(lst)} 个")

    # ★ 找今天开的 + 有 endtime 的（endtime>0 = 已开启）
    opened = []
    for x in lst:
        tp = int(x.get("type") or 0)
        et = int(x.get("endtime") or 0)
        gid = int(x.get("group") or 0)
        nm = (TEMPLES.get(tp) or {}).get("name", f"type{tp}")
        mark = "★开" if et > 0 else "关"
        log(f"    type={tp} {nm} group={gid} endtime={et} {mark}")
        if et > 0:
            opened.append({"type": tp, "group": gid})
    if not opened:
        out["ok"] = True
        out["msg"] = "今天没有开放的秘境"
        log("  " + out["msg"])
        return out
    if want_temple:
        opened = [x for x in opened if x["type"] == want_temple] or opened
    tgt = opened[0]
    tp, gid = tgt["type"], tgt["group"]
    out["temple"] = tp
    tname = (TEMPLES.get(tp) or {}).get("name", f"type{tp}")
    log(f"  ⇒ 目标：{tname}（type={tp} group={gid}）")

    # ★★★ 2026-10-22 修 bug：之前用 `_TEMPLE_CAMP.get(tp, 1)`，但 `_TEMPLE_CAMP` 是**空字典**
    #   ⇒ 永遠回默認 1（冰海軍），導致所有秘境都組錯陣容
    #   ⇒ 實測（周四 異化魔秘境 group=9）：第1關 limit=[(4,1)] 要**登神者 camp=4**
    #      但我組了冰海軍(camp=1) ⇒「不滿足上陣夥伴需求」
    #   ⇒ 必須從 `limits[group][第1關].limit[0][0]` 讀 camp，且 key 要按**數字排序**
    limits = load_stage_limits()
    glim = limits.get(gid) or {}
    camp = 0
    if glim:
        _k0 = sorted(glim.keys(), key=lambda x: int(x))[0]
        _first = glim.get(_k0) or glim.get(int(_k0)) or {}
        _lim0 = _first.get("limit") or []
        if _lim0:
            camp = int(_lim0[0][0])
    if not camp:
        camp = 1
    log(f"  要求阵营 camp={camp}（{_CAMP_NAME.get(camp)}），"
        f"關卡配置 {len(glim)} 條")

    if num <= 0 and buy_limit > 0 and not dry:
        b = _send(r, CMD_ET_BUY, secs=9)
        if (b or {}).get("code") == 1:
            num = int(b.get("num") or 1)
            log(f"  25003 买次数 -> num={num}")

    # ★★★ 2026-10-19 實測修正：**`boss_id` 是「當前待打關卡 id」，不是序號**
    #
    #   實測：
    #   ```
    #   起 25000: type=2 boss_id=1
    #   打 boss_id=1 -> 通過 -> 25000 boss_id 變 3
    #   打 boss_id=3 -> 通過 -> 25000 boss_id 變 5
    #   ```
    #   ⇒ **每輪必須重讀 `25000` 拿最新 `boss_id`**，不能自己總加。
    while num > 0 and out["fights"] < max_fight:
        d2 = _send(r, CMD_ET_INFO, secs=9)
        if not d2:
            log("    25000 無回包，停")
            break
        cur = None
        for x in (d2.get("list") or []):
            if int(x.get("type") or 0) == tp:
                cur = x
                break
        num = int(d2.get("num") or 0)
        if cur is None:
            log("    找不到目標秘境，停")
            break
        # ★★★ 2026-10-19 實測確認：**`boss_id` = 「已通關到第幾關」**
        #

        #   ```
        #   25000 boss_id=0 ⇒ 打 boss_id=1 ⇒ 通過 ⇒ 25000 boss_id 變 1
        #   25000 boss_id=1 ⇒ 打 boss_id=2 ⇒ 通過 ⇒ 25000 boss_id 變 2
        #   ⇒ **下一關要打 `boss_id + 1`**
        #   ```
        #   旧實現直接用 boss_id 打 ⇒ 永遠「本關卡已通關」
        _cur = int(cur.get("boss_id") or 0)
        stage = _cur + 1
        log(f"    ── 25000 boss_id={_cur}（已通）⇒ 打第{stage}關")
        if stage <= 0:
            log("    boss_id=0（已全通），停")
            break
        if num <= 0:
            log("    次數用完，停")
            break
        need = 1
        if glim.get(stage):
            lim = glim[stage]["limit"]
            need = lim[0][1] if lim else 1
        log(f"    打第{stage}關（需 {need} 位 {_CAMP_NAME.get(camp)}，餘 {num} 次）")
        # ★★★ 2026-10-22 用户纠正：**不要走純種，要 5+1 / 4+2 補滿**
        #   舊：`top=max(1, min(5, need))` ⇒ 需 1 個就只上 1 個 ⇒ 1 打 6 ⇒ 必敗
        #   新：`_team_with_fill(r, camp, need)` ⇒ need 個該阵營 + 其餘最強補滿 6 人
        pos = _team_with_fill(r, camp, need, size=6)
        _seen = set()
        _uniq = []
        for _p in pos:
            if _p["id"] in _seen:
                continue
            _seen.add(_p["id"])
            _uniq.append({"pos": len(_uniq) + 1, "id": _p["id"]})
        pos = _uniq
        if len(pos) < need:
            log(f"    ⚠️ {_CAMP_NAME.get(camp)} 夥伴只有 {len(pos)} 個"
                f"，不夠 {need} 個 ⇒ 停")
            break
        if dry:
            log(f"    (dry) 將打第{stage}關，陣容 {pos}")
            out["fights"] += 1
            break
        # ★★★ 2026-10-19：用 `fight_with_skip`（收到 20002 後立刻發 20062）
        #   實測：不跳 20+ 秒，跳得 **6.9 秒**
        _fw = fight_with_skip(
            r, CMD_ET_FIGHT,
            {"type": tp, "boss_id": stage, "formation_type": 1,
             "pos_info": pos, "hallows_id": 0},
            log=log, secs=20.0)
        rr = {"code": 1 if _fw.get("ok") else 0,
              "msg": "" if _fw.get("ok") else "戰鬥未勝"}
        code = rr.get("code")
        msg = str(rr.get("msg") or "")
        if code == 1:
            out["fights"] += 1
            out["stages"].append(stage)
            log(f"    ★ 第{stage}關 通過")
        else:
            log(f"    第{stage}關 失敗：{msg[:24]}")
            # ★ 2026-10-19 實測：`已通關` 但 boss_id 不變 ⇒ 會死循環
            #   ⇒ 記錄上一個 stage，同一個失敗 2 次就停
            if "已通關" in msg:
                # ★★★ 2026-10-19 實測：`25000.boss_id` 是「下一個可打關卡」
                #   但服務端有時沒推進 ⇒ 自己 `boss_id+1` 往前試
                if out.get("_last_same") == stage:
                    nxt = stage + 1
                    if nxt > 12:
                        log("    已到最後一關，停")
                        break
                    log(f"    第{stage}關已通 ⇒ 下輪打第{nxt}關")
                    out["_stage_override"] = nxt
                    out["_last_same"] = None
                    time.sleep(0.8)
                    continue
                out["_last_same"] = stage
                time.sleep(0.8)
                continue
            else:
                break
        # 重新取組容備走下一輪
        time.sleep(1.0)

    # ★ 扫荡剩余次数
    while num > 0 and out["stages"] and not dry:
        last = max(out["stages"])
        sw = _send(r, CMD_ET_SWEEP, {"type": tp, "boss_id": last}, secs=12)
        if (sw or {}).get("code") == 1:
            out["sweeps"] += 1
            num -= 1
            log(f"    25002 扫荡第{last}关 -> 成功（余 {num} 次）")
        else:
            log(f"    25002 扫荡失败 {str((sw or {}).get('msg'))[:24]}")
            break
        time.sleep(2.0)

    out["ok"] = (out["fights"] + out["sweeps"]) > 0
    out["msg"] = (f"{tname} 打{out['fights']}关 扫{out['sweeps']}次"
                  f"（余 {num} 次）")
    log("  ⇒ " + out["msg"])
    return out


def element_temple(r, log=None, dry=False, want_temple=None,
                   max_fight=10, buy_limit=0, stop=None, **options):
    """Compatibility entry using the same verified engine as the normal task."""
    from element_runtime import run_task
    params = dict(options, dry_run=dry, temple=want_temple or 0,
                  max_fight=max_fight, buy_limit=buy_limit)
    result = run_task(r, params, log, stop)
    state = deepcopy(result.replies[0]["modeResult"])
    return dict(state, ok=result.ok, msg=result.detail, result=result)


def _mk_element():
    """注册成任务。"""
    try:
        from task_registry import Task, TaskResult
    except Exception:
        from task_registry import Task, TaskResult

    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("element") or {}
        import task_feature as TF
        from element_runtime import run_task
        r = TF.make_r(bot, log)
        return run_task(r, ps, log, ctx.get("stop"))

    return Task("element", "陣營秘境", "活动", run, probe=CMD_ET_INFO,
                desc="按开放时间和关卡阵营要求补满六人队，结算及剩余次数独立确认；"
                     "未知结果不重试，战败停止。",
                need_team=False, default=False)


if __name__ == "__main__":
    import argparse
    ap = argparse.ArgumentParser(description="陣營秘境")
    ap.add_argument("-a", "--account", default="")
    ap.add_argument("-p", "--password", default="")
    ap.add_argument("--srv", default="")
    ap.add_argument("--channel", default="gjx")
    ap.add_argument("--temple", type=int, default=0)
    ap.add_argument("--dry", action="store_true")
    ap.add_argument("--limits", action="store_true", help="只看关卡配置")
    a = ap.parse_args()
    if a.limits:
        lim = load_stage_limits()
        print("  关卡配置 %d 组" % len(lim))
        for g in sorted(lim):
            print("    group=%s: %d 关" % (g, len(lim[g])))
            for sid in sorted(lim[g])[:4]:
                v = lim[g][sid]
                print("      第%s关 limit=%s power=%s  %s"
                      % (sid, v["limit"], v["power"], v["desc"]))
        sys.exit(0)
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
    element_temple(r, log=print, dry=a.dry, want_temple=a.temple or None)
    try:
        bot.close()
    except Exception:
        pass
