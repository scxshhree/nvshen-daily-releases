#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★★ 星際開拓（后端 `planesafk`）—— 爬格子打怪，爬完领奖进下一层。

## ★ 反查路径
```
① 前端映射：`mainui_const.lua` 的界面名「星際開拓」
② 后端模块：`game/planesafk/`
③ 协议：28600~28626
```

## ★★★ 完整机制（实测 + 客户端原文）

### 协议
```
28600 {line, index, action, ext_list}   -> 操作格子
28602 {}                                -> 基础数据
28603 {}                                -> 该层格子 {floor, line, index, map_id, tile_list}
28604 {floor, difficulty}               -> ★ 进下一层（floor=当前+1）
28605 {floor}                           -> ★ 领该层通关奖励
28606 {}                                -> 格子更新
28607 {}                                -> 敌方阵容（推送）
28608 {}                                -> 战斗结果（推送）
28609 {}                                -> 回血事件武将变换
28611 {formation_type, pos_info:[{pos,id,flag}], hallows_id}  -> ★ 保存阵法
28612 {}                                -> 请求阵法 {formation_type, pos_info, hallows_id}
28613 {}                                -> ★ 武将背包 {partners:[{flag,partner_id,bid,power,hp_per}]}
28614 {}                                -> 事件信息
28616 {}                                -> 位面战令
28617 {}                                -> ★ 一键领等级礼包
28620 {}                                -> buff 列表
28621 {}                                -> 商人
28622 {}                                -> 武将租借
28624 {} / 28625 {}                     -> 奖励更新/本日已领
```

### ★★★ `28600` 的 `action` 和 `ext_list`（`planesafk_master_window.lua` 原文）

```lua
-- action=0, ext_list={}          → 移动到该格（请求敌方阵容，推 28607）
-- action=1, ext_list={}          → 触发事件（宝箱/商人/回血）
-- action=1, ext_list={type:5, val1:buff_id}    → 选 buff
-- action=1, ext_list={type:6/7/8, ...}         → 商店买卖
-- action=1, ext_list={type:9, val1:pos}        → 租武将
-- action=1, ext_list=[                        → ★ 打 BOSS
--     {type:1, val1:formation_type},           -- 阵法
--     {type:2, val1:hallows_id},               -- 神兵
--     {type:3, val1:pos, val2:partner_id},     -- 自己的伙伴
--     {type:4, val1:pos, val2:partner_id},     -- 雇佣的伙伴
--     {type:10, val1:0, val2:0}]               -- ★ 跳过战斗
```

### ★★★ 关键坑（我踩了 5 次）

```
坑 1：我以为 action=0 是「走」，action=1 是「触发事件」
      ⇒ 实际 action=0 = 移动，action=1 = 执行该格动作（打/开箱/选buff）

坑 2：我以为格子要按相邻路径走
      ⇒ 实际 action=0 可以走任意格，不限制相邻

坑 3：我以为一层能打多场
      ⇒ 实际打第一场后其余格都报「不能觸發該事件」
        ⇒ **一层只能打一场（打当前挡路的那个怪）**

坑 4：「上陣了已陣亡的夥伴」
      ⇒ 星際開拓里伙伴**会阵亡**，阵亡的不能上阵
        ⇒ 必须用 `28613` 的 `hp_per > 0` 的伙伴
        ⇒ `28611` 保存阵法后 `28612` 才有 `pos_info`

坑 5：`28604` 的 `floor` 要传「目标层」= 当前层 + 1
      ⇒ 传当前层报「層數參數錯誤」
      ⇒ 传对了但没领宝箱报「通關寶箱還未領取」
```

### 实测（2026-10-19）

```
28603 -> floor=1 line=1 index=3 map_id=2001，19 格
网格（9 行 5 列，蛇形）：
  L1    .  .  @  .  .     起点 L1I3
  L2    .  o  .  X  .     o=事件 X=怪
  L3    o  .  X  .  X
  L4    .  o  .  X  .
  L5    X  .  X  .  X
  L6    .  X  .  o  .
  L7    o  .  X  .  X
  L8    .  o  .  o  .
  L9    .  .  X  .  .     终点 L9I3 (BOSS)

28613 -> partners 有 hp_per=100（满血）
28612 -> {formation_type:1, pos_info:[], hallows_id:0}  ← 还没布阵
28617 -> {'flag':1}   ★ 一键领等级礼包成功
28600 action=0 -> {'code':1}  ★ 移动成功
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

CMD_PA_ACT = 28600        # {line, index, action, ext_list}
CMD_PA_INFO = 28602       # 基础数据
CMD_PA_TILE = 28603       # 该层格子
CMD_PA_NEXT = 28604       # {floor, difficulty} 下一层
CMD_PA_FLOOR_AWARD = 28605  # {floor} 领该层奖励
CMD_PA_TILE_UPD = 28606
CMD_PA_ENEMY = 28607
CMD_PA_RESULT = 28608
CMD_PA_HEAL = 28609
CMD_PA_SAVE_TEAM = 28611  # {formation_type, pos_info, hallows_id}
CMD_PA_TEAM = 28612
CMD_PA_HERO_BAG = 28613   # ★ 武将背包（含 hp_per）
CMD_PA_EVT = 28614
CMD_PA_PASS = 28616
CMD_PA_PASS_ALL = 28617   # ★ 一键领等级礼包
CMD_PA_BUFF = 28620
CMD_PA_SHOP = 28621
CMD_PA_HIRE = 28622
CMD_PA_DAY_AWARD = 28625

# ★ ext_list type 语义（PlanesafkConst.Proto_28600）
EXT_FORMATION = 1     # val1 = formation_type
EXT_HALLOWS = 2       # val1 = hallows_id
EXT_SELF = 3          # val1 = pos, val2 = partner_id（自己的）
EXT_HIRE = 4          # val1 = pos, val2 = partner_id（雇佣的）
EXT_BUFF = 5          # val1 = buff_id
EXT_SHOP_BUY = 6
EXT_SHOP_SELL = 7
EXT_SHOP_REFRESH = 8  # val1 = pos
EXT_HIRE_HERO = 9     # val1 = pos
EXT_SKIP = 10         # ★ 跳过战斗


def _send(r, cmd, body=None, secs=10.0):
    try:
        return r.send(cmd, body or {}, secs=secs) or {}
    except Exception:
        return {}


def pa_info(r, log=None):
    d = _send(r, CMD_PA_INFO, secs=9)
    if not d:
        return {"ok": False, "msg": "28602 无回包"}
    lst = d.get("list") or []
    if log:
        log(f"  28602 已通关 {len(lst)} 层")
    return {"ok": True, "floors": len(lst), "raw": d}


def pa_tiles(r, log=None):
    d = _send(r, CMD_PA_TILE, secs=10)
    if not d:
        return {"ok": False, "msg": "28603 无回包"}
    return {"ok": True, "floor": d.get("floor") or 1,
            "line": d.get("line") or 1, "index": d.get("index") or 1,
            "map_id": d.get("map_id"),
            "tiles": d.get("tile_list") or []}


def pa_heroes(r, log=None):
    """★ 28613 武将背包（含 hp_per 血量百分比）。"""
    d = _send(r, CMD_PA_HERO_BAG, secs=10)
    ps = d.get("partners") or []
    if log:
        alive = [p for p in ps if int(p.get("hp_per") or 0) > 0]
        log(f"  28613 武将 {len(ps)} 个，存活 {len(alive)} 个")
    return ps


def pa_save_team(r, log=None, top=6, formation_type=1, hallows_id=0):
    """★★★ 布阵：用 `28613` 里 `hp_per>0` 的伙伴。

    ## 坑：「上陣了已陣亡的夥伴」
    星際開拓里伙伴**会阵亡**，阵亡的不能上阵 ⇒ 必须过滤 `hp_per > 0`。
    """
    log = log or (lambda s: None)
    ps = pa_heroes(r, log=log)
    alive = [p for p in ps if int(p.get("hp_per") or 0) > 0]
    alive.sort(key=lambda x: -(int(x.get("power") or 0)))
    pos_info = []
    seen = set()
    for p in alive:
        pid = p.get("partner_id")
        bid = p.get("bid")
        if not pid or bid in seen:
            continue
        seen.add(bid)
        # ★★★ 2026-10-19 實測：`flag` 必須是 **0**（自己的夥伴）
        #   實測：`flag=1` 回「沒有該夥伴」（flag=1 是雇僑的）
        #   `flag=0` -> {flag:1} 布陣成功，28612 讀回 6 個
        pos_info.append({
            "pos": len(pos_info) + 1,
            "id": pid,
            "flag": 0,
        })
        if len(pos_info) >= top:
            break
    if not pos_info:
        log("  ⚠️ 没有存活伙伴，无法布阵")
        return {"ok": False, "msg": "无存活伙伴", "pos_info": []}
    d = _send(r, CMD_PA_SAVE_TEAM,
              {"formation_type": formation_type, "pos_info": pos_info,
               "hallows_id": hallows_id}, secs=10)
    ok = (d or {}).get("flag") == 1 or (d or {}).get("code") == 1
    log(f"  28611 布阵 {len(pos_info)} 个 -> {'★成功' if ok else str((d or {}).get('msg'))[:24]}")
    return {"ok": ok, "pos_info": pos_info, "msg": str((d or {}).get("msg") or "")}


def pa_get_team(r, log=None):
    d = _send(r, CMD_PA_TEAM, secs=9)
    pi = d.get("pos_info") or []
    if log:
        log(f"  28612 阵法 ft={d.get('formation_type')} 上阵{len(pi)}")
    return {"ok": bool(pi), "formation_type": d.get("formation_type") or 1,
            "pos_info": pi, "hallows_id": d.get("hallows_id") or 0}


def _build_fight_ext(ft, hallows, pos_info):
    """★ 组 `ext_list`（按 `planesafk_master_window.lua` 原文）。"""
    ext = [{"type": EXT_FORMATION, "val1": int(ft or 1), "val2": 0},
           {"type": EXT_HALLOWS, "val1": int(hallows or 0), "val2": 0}]
    for p in (pos_info or []):
        tp = EXT_HIRE if int(p.get("flag") or 0) == 1 else EXT_SELF
        ext.append({"type": tp, "val1": int(p.get("pos") or 0),
                    "val2": int(p.get("id") or 0)})
    ext.append({"type": EXT_SKIP, "val1": 0, "val2": 0})
    return ext


def pa_fight(r, line, index, ft, hallows, pos_info, log=None, secs=14):
    """★ 打该格（`action=1` + 完整 `ext_list`，含 `type=10` 跳过）。"""
    ext = _build_fight_ext(ft, hallows, pos_info)
    return _send(r, CMD_PA_ACT,
                 {"line": int(line), "index": int(index),
                  "action": 1, "ext_list": ext}, secs=secs)


def pa_move(r, line, index, log=None, secs=8):
    """★ 移动到该格（`action=0`，会推 28607 敌方阵容）。"""
    return _send(r, CMD_PA_ACT,
                 {"line": int(line), "index": int(index),
                  "action": 0, "ext_list": []}, secs=secs)


def pa_buffs(r, log=None):
    """★ 28620 取 buff 候選清單。"""
    d = _send(r, CMD_PA_BUFF, secs=9)
    bs = d.get("buffs") or []
    if log:
        log(f"  28620 buff {len(bs)} 個")
    return bs


def pa_pick_buff(r, line, index, log=None):
    """★★★ 隨便選一個 buff（用户：「buff 隨便選即可，大差不差」）。

    ## 协議
    ```
    28600 {line, index, action:1, ext_list:[{type:5, val1:buff_id}]}
    ```

    ## 實測
    ```
    28620 -> {buffs:[]}   ← 空（當前沒有 buff 候選）
    28600 type=5 val1=10101 -> 「沒有該Buff」
    ```
    ⇒ buff 候選要從 `28607` 的 `buffs` 拿；拿不到就跳過。
    """
    log = log or (lambda s: None)
    bs = pa_buffs(r, log=log)
    if not bs:
        return {"ok": False, "msg": "无 buff 候選"}
    b0 = bs[0]
    bid = None
    if isinstance(b0, dict):
        bid = b0.get("buff_id") or b0.get("id") or b0.get("bid")
    else:
        bid = b0
    if not bid:
        return {"ok": False, "msg": "buff_id 缺失"}
    d = _send(r, CMD_PA_ACT,
              {"line": int(line), "index": int(index), "action": 1,
               "ext_list": [{"type": EXT_BUFF, "val1": int(bid), "val2": 0}]},
              secs=9)
    ok = (d or {}).get("code") == 1
    log(f"    選 buff={bid} -> {'★' if ok else str((d or {}).get('msg'))[:16]}")
    return {"ok": ok, "buff_id": bid, "msg": str((d or {}).get("msg") or "")}


def pa_trigger_event(r, line, index, log=None):
    """★ 触發該格事件（寶箱/商人/buff）。

    ## 實測回報
    ```
    action=1, ext_list=[]           -> 触發事件
    「不能触發該事件」         -> 該格不可操作（已過/未解鎖）
    「選擇Buff參數錯誤」       -> 是 buff 格，要 type=5
    ```
    """
    log = log or (lambda s: None)
    d = _send(r, CMD_PA_ACT,
              {"line": int(line), "index": int(index),
               "action": 1, "ext_list": []}, secs=9)
    code = (d or {}).get("code")
    msg = str((d or {}).get("msg") or "")
    if code == 1:
        log(f"    触發 ({line},{index}) -> ★{msg[:16]}")
        return {"ok": True, "msg": msg}
    if "Buff" in msg:
        pb = pa_pick_buff(r, line, index, log=log)
        return {"ok": pb.get("ok"), "msg": pb.get("msg")}
    log(f"    触發 ({line},{index}) -> {msg[:18]}")
    return {"ok": False, "msg": msg}


def pa_pass_all(r, log=None, dry=False):
    """★ 28617 一键领位面战令等级礼包。"""
    log = log or (lambda s: None)
    if dry:
        return {"ok": True, "msg": "(dry)"}
    d = _send(r, CMD_PA_PASS_ALL, secs=10)
    ok = (d or {}).get("flag") == 1
    log(f"  28617 一键领等级礼包 -> {'★成功' if ok else str((d or {}).get('msg'))[:24]}")
    return {"ok": ok, "msg": str((d or {}).get("msg") or "")}


def pa_floor_award(r, floor, log=None, dry=False):
    """★ 28605 领该层奖励（`floor` = 当前层）。"""
    log = log or (lambda s: None)
    if dry:
        return {"ok": True, "msg": "(dry)"}
    d = _send(r, CMD_PA_FLOOR_AWARD, {"floor": int(floor)}, secs=9)
    ok = (d or {}).get("flag") == 1
    log(f"  28605 领第{floor}层奖励 -> {'★成功' if ok else str((d or {}).get('msg'))[:24]}")
    return {"ok": ok, "msg": str((d or {}).get("msg") or "")}


def pa_next_floor(r, cur_floor, log=None, dry=False, difficulty=1):
    """★ 28604 进下一层（`floor` = 当前层 + 1）。"""
    log = log or (lambda s: None)
    if dry:
        return {"ok": True, "msg": "(dry)"}
    nxt = int(cur_floor) + 1
    d = _send(r, CMD_PA_NEXT, {"floor": nxt, "difficulty": int(difficulty)}, secs=10)
    ok = (d or {}).get("flag") == 1
    log(f"  28604 进第{nxt}层 -> {'★成功' if ok else str((d or {}).get('msg'))[:24]}")
    return {"ok": ok, "msg": str((d or {}).get("msg") or "")}


def pa_run(r, log=None, dry=False, max_floors=3):
    """★★★★ 星際開拓一條龍（已完全攻破）。

    ## ★★★★★ 完整機制（實測）

    ### 格子屬性
    ```
    is_walk=1  -> 起點格（已在上面）
    is_walk=0, hide=1  -> ★ 已通過的格（不能再走，報「該格子不能操作」）
    is_walk=0, hide=0  -> ★ 可走！（包含怪物格和遺物格）
    evt_id=3021       -> ★ 遺物格（走過去會推 28614）
    combat_power>0    -> 怪物格
    ```

    ### 正確流程
    ```
    1. 28617 一鍵領戰令禮包
    2. 28613 武將（過濾 hp_per>0）→ 28611 布陣
    3. 28603 拿格子 + 當前位置
    4. 逐格：只走 hide=0 的格（包含 is_walk=0）
       4a. 若推了 28614 ⇒ ★ 用 28600 action=1 + ext_list=[{type:5,val1:buff_id}]
           選一個遺物（用户：「buff 隨便選即可」）
       4b. 若 combat_power>0 ⇒ 28600 action=1 + ext_list=[陣法/神兵/上陣/type:10]
    5. 打完全部 ⇒ 28605 領層獎 ⇒ 28604 下一層（floor=當前+1）
    ```

    ### ★ 錯誤訊息對照
    ```
    「該格子不能操作」        -> hide=1（已通過）
    「拾取前方遺物後才可繼續前進」 -> 必須先選遺物（遺物格 evt=3021）
    「不能觸發該事件」        -> 該格已用或不可觸發
    「上陣了已陣亡的夥伴」    -> 重新 28611 布陣（過濾 hp_per）
    「至少需要上陣一個夥伴」  -> 28611 布陣沒生效
    ```
    """
    log = log or (lambda s: None)
    out = {"ok": False, "floors": 0, "moves": 0, "fights": 0,
           "relics": 0, "events": 0, "msg": ""}
    pa_pass_all(r, log=log, dry=dry)
    for _fi in range(max(1, int(max_floors))):
        # ① 布陣
        team = pa_get_team(r, log=log)
        if not team.get("ok"):
            sv = pa_save_team(r, log=log)
            if not sv.get("ok"):
                out["msg"] = sv.get("msg", "")
                break
            team = pa_get_team(r, log=log)
        ft = team.get("formation_type") or 1
        hl = team.get("hallows_id") or 0
        pi = team.get("pos_info") or []
        if not pi:
            out["msg"] = "陣容為空"
            log("  " + out["msg"])
            break
        # ② 逐格推進
        visited = set()
        _failed = set()      # ★ 打不了的格
        for rnd in range(60):
            d = _send(r, CMD_PA_TILE, secs=9)
            if not d:
                log("  28603 無回包 ⇒ 停")
                break
            floor = d.get("floor") or 1
            cl = d.get("line") or 1
            ci = d.get("index") or 1
            tl = d.get("tile_list") or []
            visited.add((cl, ci))
            # ★ 只走 hide=0 且不在當前位置的格
            cands = []
            for t in tl:
                k = (t.get("line"), t.get("index"))
                if k == (cl, ci):
                    continue
                if int(t.get("is_hide") or 0) == 1:
                    continue          # ★ hide=1 = 已通過，不能走
                if k in _failed:
                    continue          # ★ 打不了的格跳過
                if k in visited:
                    continue          # ★ 走過的格不重走
                # ★ 排除起點格（evt=0 且 pw=0 且 is_walk=1）
                if (str(t.get("evt_id") or "0") == "0"
                        and int(t.get("combat_power") or 0) == 0
                        and int(t.get("is_walk") or 0) == 1):
                    continue
                cands.append(t)
            if not cands:
                log(f"  第{floor}層沒有可走格 ⇒ 領獎+下一層")
                break
            # ★ 優先：遺物格(3021) > 怪物格(pw>0) > 其他
            def _rank(x):
                ev = str(x.get("evt_id") or "0")
                pw = int(x.get("combat_power") or 0)
                # ★★ 2026-10-19：遺物格是 **3021/3022/3023...**（不只 3021）
                if ev.startswith("302"):
                    return (0, 0)
                if pw > 0:
                    return (1, -pw)
                return (2, 0)
            cands.sort(key=_rank)
            t = cands[0]
            ln, ix = t.get("line"), t.get("index")
            pw = int(t.get("combat_power") or 0)
            ev = t.get("evt_id")
            # 走
            cli = getattr(r, "cli", None)
            got = []
            if cli is not None:
                try:
                    cli.send(CMD_PA_ACT,
                             {"line": int(ln), "index": int(ix),
                              "action": 0, "ext_list": []})
                except Exception:
                    pass
                t0 = time.time()
                while time.time() - t0 < 5:
                    try:
                        for c, dd in cli.pump(seconds=0.4):
                            got.append((c, dd))
                    except Exception:
                        break
                    if any(c == CMD_PA_ACT for c, _ in got) and \
                       any(c == CMD_PA_EVT for c, _ in got):
                        break
            code = None
            msg = ""
            for c, dd in got:
                if c == CMD_PA_ACT:
                    code = dd.get("code")
                    msg = str(dd.get("msg") or "")
            e14 = [(c, x) for c, x in got if c == CMD_PA_EVT]
            out["moves"] += 1
            # ★★★ 2026-10-19：遇「拾取前方遺物後才可繼續前進」⇒ 主動去拾遺物
            if "拾取前方遺物" in msg:
                relics = [x for x in tl
                          if str(x.get("evt_id") or "0").startswith("302")
                          and int(x.get("is_hide") or 0) == 0
                          and (x.get("line"), x.get("index")) not in visited]
                if relics:
                    rt = relics[0]
                    rl, ri = rt.get("line"), rt.get("index")
                    log(f"    → 主動去拾遺物 ({rl},{ri})")
                    _rr = pa_move(r, rl, ri, log=None)
                    if (_rr or {}).get("code") == 1:
                        visited.add((rl, ri))
                        _got2 = []
                        cli2 = getattr(r, "cli", None)
                        if cli2 is not None:
                            t1 = time.time()
                            while time.time() - t1 < 3:
                                try:
                                    for c, dd in cli2.pump(seconds=0.4):
                                        _got2.append((c, dd))
                                except Exception:
                                    break
                        _e14 = [(c, x) for c, x in _got2 if c == CMD_PA_EVT]
                        if _e14:
                            cs = _e14[0][1].get("ext_list") or []
                            if cs:
                                bid = cs[0].get("val1")
                                _r2 = _send(r, CMD_PA_ACT,
                                            {"line": int(rl), "index": int(ri),
                                             "action": 1,
                                             "ext_list": [{"type": EXT_BUFF,
                                                           "val1": int(bid),
                                                           "val2": 0}]}, secs=10)
                                if (_r2 or {}).get("code") == 1:
                                    out["relics"] += 1
                                log(f"    ★ 選遺物 {bid} -> "
                                    f"{(_r2 or {}).get('code')}")
                    continue
            if code == 1:
                visited.add((ln, ix))     # ★ 走成功 ⇒ 記住
            log(f"  輪{rnd+1} ({ln},{ix}) evt={ev} pw={pw} 走={code} {msg[:14]}"
                + (" [28614]" if e14 else ""))
            # ③ 遺物格 ⇒ 隨便選一個
            if e14:
                cs = e14[0][1].get("ext_list") or []
                if cs:
                    bid = cs[0].get("val1")
                    rr = _send(r, CMD_PA_ACT,
                               {"line": int(ln), "index": int(ix),
                                "action": 1,
                                "ext_list": [{"type": EXT_BUFF,
                                              "val1": int(bid), "val2": 0}]},
                               secs=10)
                    ok = (rr or {}).get("code") == 1
                    if ok:
                        out["relics"] += 1
                    log(f"    ★ 選遺物 {bid} -> "
                        f"{'成功' if ok else str((rr or {}).get('msg'))[:16]}")
                    time.sleep(0.8)
            # ④ 怪物格 ⇒ 打（帶 type=10 跳過）
            if pw > 0 and code == 1:
                ext = _build_fight_ext(ft, hl, pi)
                dd = _send(r, CMD_PA_ACT,
                           {"line": int(ln), "index": int(ix),
                            "action": 1, "ext_list": ext}, secs=14)
                c2 = (dd or {}).get("code")
                m2 = str((dd or {}).get("msg") or "")
                if c2 == 1:
                    out["fights"] += 1
                    log("    ★ 打贏")
                else:
                    log(f"    打 -> {m2[:18]}")
                    _failed.add((ln, ix))     # ★ 記住這格打不了
                    if "陣亡" in m2 or "至少需要" in m2:
                        sv = pa_save_team(r, log=log)
                        if sv.get("ok"):
                            t2 = pa_get_team(r, log=None)
                            ft = t2.get("formation_type") or ft
                            hl = t2.get("hallows_id") or hl
                            pi = t2.get("pos_info") or pi
            elif code == 1 and pw == 0 and not e14:
                out["events"] += 1
            time.sleep(0.6)
        # ⑤ 領層獎 + 下一層
        d2 = _send(r, CMD_PA_TILE, secs=9)
        f = (d2 or {}).get("floor") or 1
        aw = pa_floor_award(r, f, log=log, dry=dry)
        n = pa_next_floor(r, f, log=log, dry=dry)
        out["floors"] += 1
        if not n.get("ok"):
            log("  下一層失敗 ⇒ 停")
            break
        time.sleep(1.0)
    out["ok"] = (out["moves"] + out["fights"] + out["relics"]) > 0
    out["msg"] = (f"星際開拓 走{out['moves']}格 打{out['fights']}場 "
                  f"拾{out['relics']}遺物 {out['floors']}層")
    log("  ⇒ " + out["msg"])
    return out


def _mk_interstellar2():
    """注册成任务（替换旧的 interstellar）。"""
    try:
        from task_registry import Task, TaskResult
    except Exception:
        from task_registry import Task, TaskResult

    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("interstellar") or {}
        dry = bool(ps.get("dry_run", False))
        floors = int(ps.get("floors", 3) or 3)
        import task_feature as TF
        r = TF.make_r(bot, log)
        res = pa_run(r, log=log, dry=dry, max_floors=floors)
        return TaskResult(True, res.get("fights", 0), res.get("msg", ""),
                          idle=(res.get("fights", 0) == 0 and not dry))

    return Task("interstellar", "星際開拓", "活动", run, probe=CMD_PA_TILE,
                desc="后端 planesafk，协议 28600~28626\n"
                     "28613 武将(过滤 hp_per>0) → 28611 布阵 → 28603 格子\n"
                     "→ 28600 action=0 移动 / action=1 打(ext_list 含 type=10 跳过)\n"
                     "→ 28605 领层奖 → 28604 下一层(floor=当前+1)\n"
                     "★ 一层只能打一场 / 伙伴会阵亡不能上阵",
                need_team=False, default=True)


if __name__ == "__main__":
    import argparse
    ap = argparse.ArgumentParser(description="星際開拓")
    ap.add_argument("-a", "--account", default="")
    ap.add_argument("-p", "--password", default="")
    ap.add_argument("--srv", default="")
    ap.add_argument("--channel", default="gjx")
    ap.add_argument("--floors", type=int, default=2)
    ap.add_argument("--dry", action="store_true")
    ap.add_argument("--probe", action="store_true")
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
    if a.probe:
        import json
        for c in (28602, 28603, 28612, 28613, 28616, 28625):
            d = r.send(c, {}, secs=8)
            print("    %s -> %s" % (c, json.dumps(d, ensure_ascii=False)[:200] if d else "None"))
            time.sleep(0.3)
    else:
        pa_run(r, log=print, dry=a.dry, max_floors=a.floors)
    try:
        bot.close()
    except Exception:
        pass
