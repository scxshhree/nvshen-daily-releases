#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★★ 隕落迷宮（后端 `adventure`）—— 每 2 天一轮，5 伙伴闯关。

## ★ 反查路径
```
① 前端映射：`mainui_const.lua` 界面名「隕落迷宮」
② 后端模块：`game/adventure/`
③ 协议：20600~20636
```

## 玩法（`adventure_data.lua` 的 `data_explain` 原文）

```
[1] 隕落迷宮每2天開啟一輪，可選擇5個夥伴進行冒險，途中無法更換夥伴。
    根據上一輪冒險的通關層數提供不同的增益buff。

[2] 普通層玩法：
    每個守衛負責守護部分區域，擊敗守衛後可點擊附近格子進行探索。
    消滅所有守衛後boss出現，擊敗boss後可通過傳送門進入下一層。
    每次隕落迷宮開啟時，按照歷史最高層回退7層。

[3] 普通層戰鬥：
    所有戰鬥均為 1v1 的單挑戰鬥，一方生命為0或回合數達到上限時戰鬥結束，
    戰鬥結束後雙方維持生命值，生命值為0後無法繼續戰鬥。

[4] 普通層事件：
    守衛：擊敗副本中強大的敵人即可探索周圍區域。
    採集：不要白不要，點一下就可以獲得獎勵。
    答題：答對有獎，答錯也沒有懲罰喲。
    NPC事件：與他們交流說不定會有意外收穫。
    冒險buff：拾取後僅可獲得增益buff，本輪內對所有夥伴生效。
    神之祝福：獲得神的眷顧...
```

## ★★★ 协议（`adventure_controller.lua` 的注释原文）

```
20600 handle20600  基本信息
20601 handle20601  BUFF信息
20602 handle20602  房间信息
20603 handle20603  服务端通知更新指定房间信息
20604 handle20604  获取当前伙伴信息数据
20605 handle20605  设置上阵伙伴信息
20606 handle20606  每一层结算
20607 handle20607  使用3个主要技能的
20608 handle20608  进去指定房间
20609 handle20609  技能信息
20610 handle20610  选中伙伴
20611 handle20611  一击必杀请求
20612 handle20612  冒险重置（★ 服务端推送，无 sender）
20620              事件/战斗
20634              宝箱任务
20635              领宝箱
20636              买驱魂药剂
```

## ★★★ 关键常量（`adventure_event.lua` 原文）

### `AdventureEvent.EventType`（evt_type）
```lua
boss = 1,  mon = 5,   finger_guessing = 3,  box = 4,
npc = 6,   answer = 7, next = 9,            effect = 10,
block = 11, freebox = 12, npc_talk = 13,    shop = 14,
mysterious = 15, init = 16, mon1 = 17, mon2 = 18, mon3 = 19, skill = 20,
```

### `AdventureEvenHandleType`（`20620` 的 `action`）
```lua
requst  = 0,  -- 请求
handle  = 1,  -- ★ 确认操作（打/开箱）
refresh = 2,  -- 刷新
hook    = 3,  -- 扫荡（只针对怪物）
```

### `AdventureConst.status`（房间状态）
```lua
lock     = 0,  -- 未开始（需先击败附近守卫）
can_open = 1,  -- 可探索
         = 2,  -- 探索中
         = 3,  -- 已完成
```

### ★★★ `20620` 的 `ext_list`（`adventure_evt_challenge_window.lua` 原文）
```lua
-- type: 2 跳過戰鬥  3 連續
if self.is_skip_fight then
    for i=2,3 do
        table.insert(ext_list, {type = i, val = 1})
    end
end
controller:send20620(self.data.id, AdventureEvenHandleType.handle, ext_list)
```
**⇒ `ext_list = [{type:2, val:1}, {type:3, val:1}]` = 跳过战斗 + 连续挑战。**

## ★★★ 实测（2026-10-19）

```
20600 -> {pass_id:80, pass_num:21, id:73, room:25, is_kill_boss:1,
          map_id:3, is_all_finish:1, current_id:73}
          ★ 已通关 80 层 / 历史最高 21 层 / 当前第 73 层

20605 [{id:693},{id:6312},{id:3},{id:2367},{id:4151}]
      -> {code:1, msg:"", last_num:0}   ★ 选伙伴成功

20604 -> {id:693, combat_num:0, partners:[
           {now_hp:3234615, partner_id:693, bid:20511, lev:340, star:13}]}

20602 -> 25 个房间
20608 进房 -> {code:0, msg:"", room_id:N}
20620 {room_id, action:1, ext_list:[{type:2,val:1},{type:3,val:1}]}
      -> 房 9: {code:2} + 20006 result=1   ★ 打赢！
      -> 房 7: {code:2, msg:"已通關"}
      -> 房 1: {code:0, msg:"秘寶鑰匙就藏在本層的某個角落噢"}   宝箱
      -> 房 2: {code:0, msg:"查找不到題目信息"}                答题
      -> 房 3/4/5: {code:0, msg:"擊敗附近守衛後可探索該區域"}
```

## ★ 我踩的坑

```
坑 1：20605 的 plist 是 `[{id}]` 数组，不是裸 id 列表
      ⇒ 传 [693, 6312] 无回包（combat_num 还从 1 变 0）
      ⇒ 传 [{id:693}, {id:6312}] -> {code:1}  ★

坑 2：20620 报「查找不到信息，冒險未開通」
      ⇒ 不是没开！是**还没选伙伴**（20605 没做）
      ⇒ 选完伙伴 20602/20611 立刻有房间列表

坑 3：action=0 是「请求」（拿事件详情），action=1 才是「确认操作」（打/开箱）
      ⇒ 打怪必须 action=1 + ext_list=[{type:2,val:1},{type:3,val:1}]

坑 4：code=2 也是成功（「已通關」或「无 msg」）
      ⇒ 不能只判 code==1

坑 5：status=0 的房间报「擊敗附近守衛後可探索該區域」
      ⇒ 说明守卫还没打，要先找 status=1/2 的守卫房打掉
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

CMD_LAB_INFO = 20600      # ★ 基础数据
CMD_LAB_BUFF = 20601      # buff
CMD_LAB_ROOMS = 20602     # 房间列表
CMD_LAB_ROOMS2 = 20603
CMD_LAB_TEAM = 20604      # ★ 队伍（partners 含 now_hp）
CMD_LAB_PICK = 20605      # ★ 选 5 伙伴 {plist:[{id}]}
CMD_LAB_FLOOR = 20606     # 每层结算
CMD_LAB_SKILL = 20607
CMD_LAB_ENTER = 20608     # {room_id} 进房间
CMD_LAB_SKILLS = 20609
CMD_LAB_PICKROOM = 20610  # 选中伙伴
CMD_LAB_KILLALL = 20611   # 一击必杀请求
CMD_LAB_RESET = 20612     # 冒险重置（服务端推送）
CMD_LAB_EVENT = 20620     # ★ {room_id, action, ext_list:[{type,val}]}
CMD_LAB_BOX_TASK = 20634  # 宝箱任务
CMD_LAB_BOX_GET = 20635   # 领宝箱
CMD_LAB_BUY = 20636       # 买驱魂药剂

# ★ action（AdventureEvenHandleType）
ACT_REQUEST = 0
ACT_HANDLE = 1
ACT_REFRESH = 2
ACT_HOOK = 3

# ★ ext_list type（adventure_evt_challenge_window.lua）
EXT_SKIP = 2       # 跳过战斗
EXT_SERIES = 3     # 连续挑战

# ★ 房间状态（AdventureConst.status）
ST_LOCK = 0
ST_CAN_OPEN = 1
ST_EXPLORING = 2
ST_DONE = 3

# ★ evt_type（AdventureEvent.EventType）
ET_BOSS = 1
ET_FINGER = 3
ET_BOX = 4
ET_MON = 5
ET_NPC = 6
ET_ANSWER = 7
ET_NEXT = 9
ET_EFFECT = 10
ET_BLOCK = 11
ET_FREEBOX = 12
ET_NPC_TALK = 13
ET_SHOP = 14
ET_MYSTERIOUS = 15
ET_INIT = 16
ET_MON1 = 17
ET_MON2 = 18
ET_MON3 = 19
ET_SKILL = 20

TEAM_SIZE = 5


def _send(r, cmd, body=None, secs=10.0):
    try:
        return r.send(cmd, body or {}, secs=secs) or {}
    except Exception:
        return {}


def lab_info(r, log=None):
    """★ 20600 基础数据。"""
    log = log or (lambda s: None)
    d = _send(r, CMD_LAB_INFO, secs=9)
    if not d:
        return {"ok": False, "msg": "20600 无回包"}
    out = {"ok": True,
           "pass_id": int(d.get("pass_id") or 0),
           "pass_num": int(d.get("pass_num") or 0),
           "id": int(d.get("id") or 0),
           "room": int(d.get("room") or 0),
           "map_id": int(d.get("map_id") or 0),
           "is_all_finish": int(d.get("is_all_finish") or 0),
           "is_kill_boss": int(d.get("is_kill_boss") or 0),
           "current_id": int(d.get("current_id") or 0)}
    log(f"  20600 已通关 {out['pass_id']} 层 / 历史最高 {out['pass_num']} 层 / "
        f"当前第 {out['id']} 层 / 房间 {out['room']} / "
        f"all_finish={out['is_all_finish']} kill_boss={out['is_kill_boss']}")
    return out


def lab_team(r, log=None):
    """★ 20604 当前队伍（partners 含 now_hp）。"""
    d = _send(r, CMD_LAB_TEAM, secs=9)
    ps = d.get("partners") or []
    if log:
        log(f"  20604 队伍 {len(ps)} 个 combat_num={d.get('combat_num')}")
    return {"ok": bool(ps), "id": d.get("id"),
            "combat_num": d.get("combat_num"), "partners": ps}


def lab_pick(r, log=None, top=TEAM_SIZE, dry=False):
    """★★★ 20605 选 5 个伙伴。

    ## ★ 坑：`plist` 是 `[{id}]` 数组，不是裸 id 列表
    ```
    [693, 6312, ...]           -> 无回包
    [{"id":693}, {"id":6312}]  -> {code:1}  ★
    ```
    """
    log = log or (lambda s: None)
    t = lab_team(r, log=log)
    if t.get("ok") and len(t.get("partners") or []) > 0:
        log(f"  已有队伍 {len(t['partners'])} 个，不用重选")
        return {"ok": True, "picked": [], "msg": "已有队伍"}
    ps = []
    for _ in range(3):
        d = _send(r, 11000, secs=14)
        ps = d.get("partners") or []
        if ps:
            break
        time.sleep(1.0)
    if not ps:
        return {"ok": False, "msg": "11000 无伙伴数据"}
    ps = sorted(ps, key=lambda x: -(int(x.get("power") or 0)))
    plist = [{"id": p.get("partner_id")} for p in ps[:top]]
    log(f"  20605 选伙伴 {len(plist)} 个: {[x['id'] for x in plist]}")
    if dry:
        return {"ok": True, "picked": plist, "msg": "(dry)"}
    rr = _send(r, CMD_LAB_PICK, {"plist": plist}, secs=12)
    ok = (rr or {}).get("code") == 1
    log(f"  20605 -> {'★成功' if ok else str((rr or {}).get('msg'))[:24]}")
    return {"ok": ok, "picked": plist,
            "msg": str((rr or {}).get("msg") or "")}


def lab_rooms(r, log=None):
    """★ 20602 房间列表。"""
    d = _send(r, CMD_LAB_ROOMS, secs=9)
    rl = d.get("room_list") or []
    if log:
        from collections import Counter
        c = Counter(int(x.get("status") or 0) for x in rl)
        log(f"  20602 房间 {len(rl)} 个，状态分布 {dict(c)}")
    return {"ok": True, "rooms": rl}


def lab_enter(r, room_id, log=None):
    """★ 20608 进房间。"""
    d = _send(r, CMD_LAB_ENTER, {"room_id": int(room_id)}, secs=10)
    return {"ok": True, "msg": str((d or {}).get("msg") or ""), "raw": d}


def _ext_fight():
    """★ 跳过战斗 + 连续挑战（`adventure_evt_challenge_window.lua` 原文）。"""
    return [{"type": EXT_SKIP, "val": 1}, {"type": EXT_SERIES, "val": 1}]


def lab_event(r, room_id, action=ACT_HANDLE, ext=None, log=None, secs=14,
              skip_battle=True):
    """★ 20620 事件/战斗（带 20062 跳过）。"""
    cli = getattr(r, "cli", None)
    body = {"room_id": int(room_id), "action": int(action),
            "ext_list": ext or []}
    if cli is None:
        return _send(r, CMD_LAB_EVENT, body, secs=secs)
    # ★ 用 cli 收发，能抓 20002 战斗帧
    t0 = time.time()
    try:
        cli.send(CMD_LAB_EVENT, body)
    except Exception as e:
        return {"code": -1, "msg": f"{type(e).__name__}"}
    got = []
    seen_20002 = False
    while time.time() - t0 < secs:
        try:
            for c, d in cli.pump(seconds=0.5):
                got.append((c, d))
                if c == 20002 and not seen_20002 and skip_battle:
                    seen_20002 = True
                    try:
                        cli.send(20062, {})
                    except Exception:
                        pass
                if c == 20006:
                    break
        except Exception:
            break
        if any(c == 20006 for c, _ in got):
            break
        if any(c == CMD_LAB_EVENT for c, _ in got):
            # 有事件返回就不再等（除非已经在战斗）
            if not seen_20002:
                break
    res = None
    result = None
    for c, d in got:
        if c == CMD_LAB_EVENT:
            res = d
        if c == 20006:
            result = d.get("result")
    out = dict(res or {"code": -1, "msg": "无回包"})
    out["battle_result"] = result
    out["frames"] = [c for c, _ in got]
    return out


def lab_box(r, log=None, dry=False):
    """★ 20634 宝箱任务 + 20635 领宝箱。"""
    log = log or (lambda s: None)
    d = _send(r, CMD_LAB_BOX_TASK, secs=9)
    km = int((d or {}).get("kill_mon") or 0)
    lst = (d or {}).get("list") or []
    can = [x for x in lst if int(x.get("status") or 0) == 1]
    log(f"  20634 杀怪 {km} 个，宝箱 {len(lst)} 个，可领 {len(can)}")
    if not can or dry:
        return {"ok": bool(can), "msg": "(dry)" if dry else "无宝箱"}
    rr = _send(r, CMD_LAB_BOX_GET, {"id": 0}, secs=9)
    ok = (rr or {}).get("code") in (1, 2)
    log(f"  20635 领宝箱 -> {'★成功' if ok else str((rr or {}).get('msg'))[:20]}")
    return {"ok": ok, "msg": str((rr or {}).get("msg") or "")}


def lab_run(r, log=None, dry=False, max_rounds=40):
    """★★★ 隕落迷宮一条龙。

    ## 流程
    ```
    ① 20600 基础数据
    ② 20605 选 5 个战力最高的伙伴（plist 是 [{id}]）
    ③ 20602 拿房间列表
    ④ 优先打 status=1/2 的守卫房（20608 进 → 20620 action=1 + ext_list）
    ⑤ 守卫打完后再探索 status=0 的格子
    ⑥ 20634/20635 领宝箱
    ```
    """
    log = log or (lambda s: None)
    out = {"ok": False, "rooms": 0, "fights": 0, "events": 0, "msg": ""}
    info = lab_info(r, log=log)
    if not info.get("ok"):
        out["msg"] = info.get("msg", "")
        return out
    pk = lab_pick(r, log=log, dry=dry)
    if not pk.get("ok"):
        out["msg"] = pk.get("msg", "选伙伴失败")
        log("  " + out["msg"])
        return out
    if dry:
        out["ok"] = True
        out["msg"] = "(dry)"
        return out
    ext = _ext_fight()
    tried = set()
    for rnd in range(max(1, int(max_rounds))):
        rr = lab_rooms(r, log=None)
        rooms = rr.get("rooms") or []
        if not rooms:
            log("  没有房间 ⇒ 停")
            break
        # ★ 排序：守卫(status=1/2)优先，其次 status=0
        def _rank(x):
            st = int(x.get("status") or 0)
            evt = str(x.get("evt_id") or "0")
            is_mon = evt[:1] == "1" and len(evt) >= 4 and evt[1:3] in (
                "07", "09", "10", "11", "01", "00")
            return (0 if st in (1, 2) else 1, 0 if is_mon else 1,
                    int(x.get("id") or 0))
        rooms.sort(key=_rank)
        target = None
        for x in rooms:
            rid = int(x.get("id") or 0)
            if rid in tried:
                continue
            target = x
            break
        if target is None:
            log("  所有房间都试过了 ⇒ 停")
            break
        rid = int(target.get("id") or 0)
        st = int(target.get("status") or 0)
        evt = target.get("evt_id")
        tried.add(rid)
        log(f"  轮{rnd+1} 房 {rid} status={st} evt={evt}")
        lab_enter(r, rid, log=log)
        time.sleep(0.3)
        d = lab_event(r, rid, ACT_HANDLE, ext=ext, log=log)
        code = (d or {}).get("code")
        msg = str((d or {}).get("msg") or "")
        br = d.get("battle_result")
        if code in (1, 2):
            out["rooms"] += 1
            if br == 1:
                out["fights"] += 1
                log(f"    ★ 打赢（battle_result=1）")
            else:
                out["events"] += 1
                log(f"    ★ 成功 {msg[:18] or '(无msg)'}")
        else:
            log(f"    失败 {msg[:22]}")
            if "守衛" in msg or "守衛後" in msg:
                # 需要先打守卫 ⇒ 后面再试
                pass
        time.sleep(0.7)
        if out["rooms"] >= 25:
            break
    # 领宝箱
    lab_box(r, log=log, dry=dry)
    out["ok"] = (out["rooms"] + out["fights"]) > 0
    out["msg"] = (f"隕落迷宮 探索{out['rooms']}房 打赢{out['fights']}场 "
                  f"事件{out['events']}")
    log("  ⇒ " + out["msg"])
    return out


def _mk_labyrinth2():
    """注册成任务（替换旧的 labyrinth）。"""
    try:
        from task_registry import Task, TaskResult
    except Exception:
        from task_registry import Task, TaskResult

    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("labyrinth") or {}
        dry = bool(ps.get("dry_run", False))
        import task_feature as TF
        r = TF.make_r(bot, log)
        res = lab_run(r, log=log, dry=dry)
        return TaskResult(True, res.get("rooms", 0), res.get("msg", ""),
                          idle=(res.get("rooms", 0) == 0 and not dry))

    return Task("labyrinth", "隕落迷宮", "活动", run, probe=CMD_LAB_INFO,
                desc="后端 adventure，协议 20600~20636\n"
                     "20600 基础 → 20605 选5伙伴([{id}]) → 20602 房间\n"
                     "→ 20608 进房 → 20620 action=1 + ext_list=[{type:2},{type:3}]\n"
                     "★ 每2天一轮 / 5伙伴不能换 / 1v1单挑 / 血量继承\n"
                     "★ 每次开启按历史最高层回退7层 / 20634 宝箱",
                need_team=False, default=True)


if __name__ == "__main__":
    import argparse
    ap = argparse.ArgumentParser(description="隕落迷宮")
    ap.add_argument("-a", "--account", default="")
    ap.add_argument("-p", "--password", default="")
    ap.add_argument("--srv", default="")
    ap.add_argument("--channel", default="gjx")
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
        for c in (20600, 20601, 20604, 20606, 20609, 20634):
            d = r.send(c, {}, secs=8)
            print("    %s -> %s" % (c, json.dumps(d, ensure_ascii=False)[:200] if d else "None"))
            time.sleep(0.3)
    else:
        lab_run(r, log=print, dry=a.dry)
    try:
        bot.close()
    except Exception:
        pass
