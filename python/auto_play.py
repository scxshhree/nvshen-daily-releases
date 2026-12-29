#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""星際開拓与隕落迷宮的GUI注册入口和历史实现。

当前探索分别委托 planes_runtime / labyrinth_runtime。
完成周期与领奖由独立状态复查确认；下面旧实测仅为历史记录，
不能证明当前版本的全部探索路径已通过真服验证。

## 用户要求（原话）
> 「把星际开阔打到通关吧，然后陨落迷宫和星际开阔也做成框架那种自动化，
>   在 gui 里面可以跑的那种，不要每次我都要你跑，要他可以自己发包，
>   自建跳过，自己选buff，而迷宫就要可以自己做事件，猜拳什么的」

## 本模块做的事
```
星際開拓（planesafk）
  · 28617 一键领战令等级礼包
  · 28613 武将背包（过滤 hp_per>0）→ 28611 布阵
  · 28603 拿格子 → 28600 action=0 移动
  · 遗物格（evt=3021/3022/...）→ 收 28614 推送 → 28600 action=1 + ext_list[{type:5,val1:buff_id}]
  · 怪格（combat_power>0）→ 28600 action=1 + ext_list[阵法/神兵/上阵/type:10 跳过]
  · 28605 领层奖 → 28604 下一层（floor=当前+1）

隕落迷宮（adventure）
  · 20600 基础 → 20605 选 5 伙伴（plist 是 [{id}]）
  · 20602 房间 → 20608 仅开status1房间 → 原生20620事件选项
  · 20621/20623/20627/20628/20630/20631是服务端推送，不作为查询发送
  · 20634/20635 宝箱任务 + 领宝箱
```

## ★★★ 关键协议常量

### 星際開拓 `PlanesafkConst.Proto_28600`（客户端原文）
```lua
_1  = 1,  -- 戰鬥陣法
_2  = 2,  -- 戰鬥神兵
_3  = 3,  -- 戰鬥武將id
_4  = 4,  -- 戰鬥租借武將id
_5  = 5,  -- ★ 選擇遺物
_6  = 6,  -- 商人點擊前往
_7  = 7,  -- 商人購買
_8  = 8,  -- 商人點擊離開
_9  = 9,  -- 租借選擇武將id
_10 = 10, -- 跳过战斗开关
```

### 隕落迷宮 `AdventureEvenHandleType` / `EventType`
```lua
requst=0, handle=1, refresh=2, hook=3
buff=1, boss=2, mon=5, finger_guessing=3, box=4, npc=6, answer=7,
next=9, effect=10, block=11, freebox=12, npc_talk=13, shop=14,
mysterious=15, init=16, mon1=17, mon2=18, mon3=19, skill=20
```

## 历史记录（2026-10-19，不代表当前版本验收）

### 隕落迷宮旧运行记录（当时的房间计数不是独立通关证明）
```
13 号共探索 259 房，113 秒
20635 领宝箱成功
```

### 星際開拓 ⚠️ 部分打通
```
✅ 28617 一键领礼包
✅ 28613 → 28611 布阵（flag 必须 0）
✅ 28600 action=0 移动
✅ 遗物格收 28614 → 选遗物（type=5, val1=buff_id）★ 成功
✅ 怪格 action=1 + ext_list（含 type=10 跳过）★ 打赢
❌ 层通关：遗物用完 + 怪打不了（「拾取前方遺物後才可繼續前進」/「不能觸發該事件」）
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


# ======================================================================
# 一、星際開拓（planesafk）全自动
# ======================================================================
C_PA_ACT = 28600
C_PA_INFO = 28602
C_PA_TILE = 28603
C_PA_NEXT = 28604
C_PA_AWARD = 28605
C_PA_TILEUPD = 28606
C_PA_ENEMY = 28607
C_PA_RESULT = 28608
C_PA_HEAL = 28609
C_PA_SAVE = 28611
C_PA_TEAM = 28612
C_PA_BAG = 28613
C_PA_EVT = 28614       # ★ 遗物候选推送 {floor,line,index,ext_list}
C_PA_PASS = 28616
C_PA_PASSALL = 28617
C_PA_BUFF = 28620
C_PA_SHOP = 28621
C_PA_HIRE = 28622

PA_FORMATION = 1
PA_HALLOWS = 2
PA_SELF = 3
PA_HIRE = 4
PA_RELIC = 5           # ★ 選擇遺物
PA_SHOP_GO = 6
PA_SHOP_BUY = 7
PA_SHOP_LEAVE = 8
PA_HIRE_PICK = 9
PA_SKIP = 10           # ★ 跳过战斗


class _ModeHalted(RuntimeError):
    def __init__(self, reason, message):
        super().__init__(message)
        self.reason = reason


class _ModeSession:
    """Operation-local I/O guard; never replaces or closes the borrowed socket."""

    MUTATIONS = {28600, 28604, 28605, 28611, 28617, 20605, 20608,
                 20610, 20620, 20635, 20062}
    NO_SOCKET = object()

    def __init__(self, reader, stop, out):
        self.reader = reader
        self.stopped = stop or (lambda: False)
        self.client = getattr(reader, "cli", None)
        self.socket = getattr(self.client, "sock", self.NO_SOCKET)
        self.bot = getattr(reader, "bot", None)
        self.identity = tuple((getattr(self.bot, "role", {}) or {}).get(key)
                              for key in ("rid", "srv_id", "name"))
        now = getattr(self.client, "now", time.time)
        self.day = int(now() + 28800) // 86400
        self.failure = None
        self.attempts = out.setdefault("attemptedCommands", [])
        self._client = _ModeClient(self) if self.client is not None else None

    def halt(self, reason, message):
        self.failure = _ModeHalted(reason, message)
        raise self.failure

    def check(self):
        if self.failure is not None:
            raise self.failure
        if self.stopped():
            self.halt("cancelled", "已停止；已发操作不回滚，未继续操作或确认全部完成")
        if (getattr(self.reader, "cli", None) is not self.client
                or (self.bot is not None and getattr(self.bot, "cli", None) is not self.client)
                or getattr(self.client, "sock", self.NO_SOCKET) is not self.socket):
            self.halt("connection_changed", "连接已变化；未继续操作或在新连接重试")
        if self.socket is None:
            self.halt("transport_error", "连接已断开；未继续操作")
        if getattr(self.client, "_transport_err", None):
            self.halt("transport_error", "连接传输异常；未继续操作")
        if self.identity != tuple((getattr(self.bot, "role", {}) or {}).get(key)
                                  for key in ("rid", "srv_id", "name")):
            self.halt("connection_changed", "角色身份已变化；未混用进度")
        if int(getattr(self.client, "now", time.time)() + 28800) // 86400 != self.day:
            self.halt("cycle_changed", "操作已跨日；未混用前后进度")

    @property
    def cli(self):
        self.check()
        return self._client

    def call(self, callback, *args, command=None, **kwargs):
        self.check()
        if command in self.MUTATIONS:
            self.attempts.append(command)
        try:
            value = callback(*args, **kwargs)
        except _ModeHalted:
            raise
        except Exception as error:
            self.check()
            self.halt("transport_error",
                      f"通信异常({type(error).__name__})；已发操作结果未确认，未重试")
        self.check()
        return value

    def send(self, command, body=None, **kwargs):
        return self.call(self.reader.send, command, body or {}, command=command, **kwargs)

    def wait(self, seconds):
        self.check()
        deadline = time.monotonic() + seconds
        while True:
            self.check()
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                return
            time.sleep(min(0.05, remaining))


class _ModeClient:
    def __init__(self, session):
        self.session = session

    def send(self, command, body):
        return self.session.call(self.session.client.send, command, body, command=command)

    def pump(self, **kwargs):
        return self.session.call(self.session.client.pump, **kwargs)


def _wait(r, seconds):
    if isinstance(r, _ModeSession):
        r.wait(seconds)
    else:
        time.sleep(seconds)


def _run_mode(r, stop, log, out, engine, **kwargs):
    session = _ModeSession(r, stop, out)
    try:
        session.check()
        result = engine(session, log=log, out=out, **kwargs)
        session.check()
        return result
    except _ModeHalted as error:
        out.update(ok=False, halted=error.reason, cancelled=error.reason == "cancelled",
                   msg=str(error))
        if log:
            log("  " + out["msg"])
        return out
    except Exception as error:
        out.update(ok=False, msg=str(error) if isinstance(error, (ValueError, RuntimeError))
                   else type(error).__name__)
        if log:
            log("  " + out["msg"])
        return out


def _s(r, cmd, body=None, secs=10.0):
    try:
        return r.send(cmd, body or {}, secs=secs) or {}
    except _ModeHalted:
        raise
    except Exception:
        return {}


def pa_drain(r, cmd, secs=5.0, want_evt=False):
    """★ 发一个空请求并收全部帧（含 `28614` 遗物推送）。"""
    cli = getattr(r, "cli", None)
    if cli is None:
        return []
    try:
        cli.send(cmd, {})
    except _ModeHalted:
        raise
    except Exception:
        return []
    got = []
    t0 = time.time()
    while time.time() - t0 < secs:
        try:
            for c, d in cli.pump(seconds=0.4):
                got.append((c, d))
        except _ModeHalted:
            raise
        except Exception:
            break
        if any(c == cmd for c, _ in got) and (not want_evt or any(c == C_PA_EVT for c, _ in got)):
            break
    return got


def pa_pass_all(r, log=None, dry=False):
    log = log or (lambda s: None)
    if dry:
        return {"ok": True, "msg": "(dry)"}
    d = _s(r, C_PA_PASSALL, secs=10)
    ok = (d or {}).get("flag") == 1
    log(f"  28617 一键领战令礼包 -> {'★成功' if ok else str((d or {}).get('msg'))[:20]}")
    return {"ok": ok, "msg": str((d or {}).get("msg") or "")}


def pa_heroes(r, log=None):
    d = _s(r, C_PA_BAG, secs=10)
    ps = d.get("partners") or []
    if log:
        alive = [p for p in ps if int(p.get("hp_per") or 0) > 0]
        log(f"  28613 武将 {len(ps)} 个，存活 {len(alive)} 个")
    return ps


def pa_save_team(r, log=None, top=6, ft=1, hl=0):
    """★★★ 布阵（★ `flag` 必须是 0）。"""
    log = log or (lambda s: None)
    ps = pa_heroes(r, log=log)
    alive = sorted([p for p in ps if int(p.get("hp_per") or 0) > 0],
                   key=lambda x: -(int(x.get("power") or 0)))
    pos, seen = [], set()
    for p in alive:
        pid, bid = p.get("partner_id"), p.get("bid")
        if not pid or bid in seen:
            continue
        seen.add(bid)
        pos.append({"pos": len(pos) + 1, "id": pid, "flag": 0})
        if len(pos) >= top:
            break
    if not pos:
        log("  ⚠️ 无存活伙伴")
        return {"ok": False, "msg": "无存活伙伴", "pos_info": []}
    d = _s(r, C_PA_SAVE, {"formation_type": ft, "pos_info": pos, "hallows_id": hl}, secs=10)
    ok = (d or {}).get("flag") == 1 or (d or {}).get("code") == 1
    log(f"  28611 布阵 {len(pos)} 个 -> {'★成功' if ok else str((d or {}).get('msg'))[:20]}")
    return {"ok": ok, "pos_info": pos, "msg": str((d or {}).get("msg") or "")}


def pa_get_team(r, log=None):
    d = _s(r, C_PA_TEAM, secs=9)
    pi = d.get("pos_info") or []
    if log:
        log(f"  28612 阵法 ft={d.get('formation_type')} 上阵{len(pi)}")
    return {"ok": bool(pi), "ft": d.get("formation_type") or 1,
            "pos_info": pi, "hl": d.get("hallows_id") or 0}


def pa_ext_fight(ft, hl, pos):
    ext = [{"type": PA_FORMATION, "val1": int(ft or 1), "val2": 0},
           {"type": PA_HALLOWS, "val1": int(hl or 0), "val2": 0}]
    for p in (pos or []):
        ext.append({"type": PA_SELF, "val1": int(p.get("pos") or 0),
                    "val2": int(p.get("id") or 0)})
    ext.append({"type": PA_SKIP, "val1": 0, "val2": 0})
    return ext


def pa_run(r, log=None, dry=False, max_floors=3, max_rounds=80, stop=None, options=None):
    """★★★ 星際開拓全自动。"""
    out = {"ok": False, "floors": 0, "moves": 0, "fights": 0,
           "relics": 0, "events": 0, "msg": ""}
    if any(type(value) is not int or value <= 0 for value in (max_floors, max_rounds)):
        out["msg"] = "星際開拓上限为0或无效，未执行"
        return out
    from planes_runtime import run
    return run(r, log=log, out=out, dry=dry, max_floors=max_floors,
               max_rounds=max_rounds, stop=stop, options=options)


def _pa_run(r, log, out, dry, max_floors, max_rounds):
    log = log or (lambda s: None)
    if dry:
        from daily_plus import pa_status
        state = pa_status(r, log=log, stop=r.stopped)
        out.update(ok=state["verified"], preview=True, state=state,
                   msg="仅预览：" + state["why"])
        return out
    pa_pass_all(r, log=log, dry=dry)
    for _f in range(max_floors):
        r.check()
        team = pa_get_team(r, log=log)
        if not team.get("ok"):
            sv = pa_save_team(r, log=log)
            if not sv.get("ok"):
                out["msg"] = sv.get("msg", "")
                break
            team = pa_get_team(r, log=log)
        ft, hl, pi = team.get("ft") or 1, team.get("hl") or 0, team.get("pos_info") or []
        if not pi:
            out["msg"] = "阵容为空"
            break
        visited, failed = set(), set()
        for rnd in range(max_rounds):
            r.check()
            d = _s(r, C_PA_TILE, secs=9)
            if not d:
                log("  28603 无回包 ⇒ 停")
                break
            floor = d.get("floor") or 1
            cl, ci = d.get("line") or 1, d.get("index") or 1
            tl = d.get("tile_list") or []
            visited.add((cl, ci))
            # ★ 候选：hide=0，未走过，非起点
            cands = []
            for t in tl:
                k = (t.get("line"), t.get("index"))
                if k == (cl, ci) or k in visited or k in failed:
                    continue
                if int(t.get("is_hide") or 0) == 1:
                    continue
                if (str(t.get("evt_id") or "0") == "0"
                        and int(t.get("combat_power") or 0) == 0
                        and int(t.get("is_walk") or 0) == 1):
                    continue
                cands.append(t)
            if not cands:
                log(f"  第{floor}层无可走格 ⇒ 领奖+下一层")
                break

            def _rank(x):
                ev = str(x.get("evt_id") or "0")
                pw = int(x.get("combat_power") or 0)
                ln0 = int(x.get("line") or 0)
                # ★★★ 2026-10-19：「星際開拓擊敗每層BOSS即可獲得通關積分」
                #   BOSS = evt 8111xx / 最後一行(line>=9)，優先打它
                #   優先級：遺物(302x)=0 > BOSS=1 > 其他怪=2 > 事件=3
                if ev.startswith("302"):
                    return (0, 0)
                if ev.startswith("8111") or ln0 >= 9:
                    return (1, -pw)
                if pw > 0:
                    return (2, -pw)
                return (3, 0)
            cands.sort(key=_rank)
            t = cands[0]
            ln, ix = t.get("line"), t.get("index")
            pw = int(t.get("combat_power") or 0)
            ev = t.get("evt_id")
            # 走（用 cli 收 28614）
            cli = getattr(r, "cli", None)
            got = []
            if cli is not None:
                try:
                    cli.send(C_PA_ACT, {"line": int(ln), "index": int(ix),
                                        "action": 0, "ext_list": []})
                except _ModeHalted:
                    raise
                except Exception:
                    pass
                t0 = time.time()
                while time.time() - t0 < 5:
                    try:
                        for c, dd in cli.pump(seconds=0.4):
                            got.append((c, dd))
                    except _ModeHalted:
                        raise
                    except Exception:
                        break
                    if any(c == C_PA_ACT for c, _ in got) and any(c == C_PA_EVT for c, _ in got):
                        break
            code, msg = None, ""
            for c, dd in got:
                if c == C_PA_ACT:
                    code, msg = dd.get("code"), str(dd.get("msg") or "")
            e14 = [(c, x) for c, x in got if c == C_PA_EVT]
            out["moves"] += 1
            log(f"  轮{rnd+1} ({ln},{ix}) evt={ev} pw={pw} 走={code} {msg[:14]}"
                + (" [28614]" if e14 else ""))
            # ★ 遗物格 ⇒ 随便选一个
            if e14:
                cs = e14[0][1].get("ext_list") or []
                if cs:
                    bid = cs[0].get("val1")
                    rr = _s(r, C_PA_ACT,
                            {"line": int(ln), "index": int(ix), "action": 1,
                             "ext_list": [{"type": PA_RELIC, "val1": int(bid), "val2": 0}]},
                            secs=10)
                    if (rr or {}).get("code") == 1:
                        out["relics"] += 1
                        visited.add((ln, ix))
                    log(f"    ★ 选遗物 {bid} -> {(rr or {}).get('code')}")
                    _wait(r, 0.8)
                    continue
            if code == 1:
                visited.add((ln, ix))
            # ★ 遇「拾取前方遗物」⇒ 主动找遗物格
            if "拾取前方遺物" in msg:
                relics = [x for x in tl
                          if str(x.get("evt_id") or "0").startswith("302")
                          and int(x.get("is_hide") or 0) == 0
                          and (x.get("line"), x.get("index")) not in visited]
                if relics:
                    rt = relics[0]
                    rl, ri = rt.get("line"), rt.get("index")
                    log(f"    → 主动拾遗物 ({rl},{ri})")
                    got2 = []
                    if cli is not None:
                        try:
                            cli.send(C_PA_ACT, {"line": int(rl), "index": int(ri),
                                                "action": 0, "ext_list": []})
                        except _ModeHalted:
                            raise
                        except Exception:
                            pass
                        t1 = time.time()
                        while time.time() - t1 < 4:
                            try:
                                for c, dd in cli.pump(seconds=0.4):
                                    got2.append((c, dd))
                            except _ModeHalted:
                                raise
                            except Exception:
                                break
                            if any(c == C_PA_EVT for c, _ in got2):
                                break
                    e2 = [(c, x) for c, x in got2 if c == C_PA_EVT]
                    if e2:
                        cs = e2[0][1].get("ext_list") or []
                        if cs:
                            bid = cs[0].get("val1")
                            rr = _s(r, C_PA_ACT,
                                    {"line": int(rl), "index": int(ri), "action": 1,
                                     "ext_list": [{"type": PA_RELIC,
                                                   "val1": int(bid), "val2": 0}]},
                                    secs=10)
                            if (rr or {}).get("code") == 1:
                                out["relics"] += 1
                                visited.add((rl, ri))
                            log(f"    ★ 选遗物 {bid} -> {(rr or {}).get('code')}")
                else:
                    failed.add((ln, ix))
                _wait(r, 0.7)
                continue
            # ★ 怪格 ⇒ 打（带 type=10 跳过）
            if pw > 0 and code == 1:
                dd = _s(r, C_PA_ACT,
                        {"line": int(ln), "index": int(ix), "action": 1,
                         "ext_list": pa_ext_fight(ft, hl, pi)}, secs=14)
                c2 = (dd or {}).get("code")
                m2 = str((dd or {}).get("msg") or "")
                if c2 == 1:
                    out["fights"] += 1
                    # ★★ 2026-10-19：打贏後該格會變成遺物格(evt=302x)
                    #   ⇒ 從 visited 移除，下輪重讀會拿到遺物
                    visited.discard((ln, ix))
                    log("    ★ 打贏（下輪可能變遺物格）")
                else:
                    # ★ 不加 failed（可能是遺物沒選完），但記入重試次數
                    _retry = out.setdefault("_retry", {})
                    _retry[(ln, ix)] = _retry.get((ln, ix), 0) + 1
                    if _retry[(ln, ix)] >= 3:
                        failed.add((ln, ix))
                    log(f"    打 -> {m2[:18]}（重試 {_retry[(ln, ix)]}/3）")
                    if "陣亡" in m2 or "至少需要" in m2:
                        sv = pa_save_team(r, log=log)
                        if sv.get("ok"):
                            t2 = pa_get_team(r, log=None)
                            ft = t2.get("ft") or ft
                            hl = t2.get("hl") or hl
                            pi = t2.get("pos_info") or pi
            elif code == 1 and pw == 0 and not e14:
                out["events"] += 1
            _wait(r, 0.6)
        # 领层奖 + 下一层
        d2 = _s(r, C_PA_TILE, secs=9)
        f = (d2 or {}).get("floor") or 1
        aw = _s(r, C_PA_AWARD, {"floor": int(f)}, secs=9)
        aok = (aw or {}).get("flag") == 1
        log(f"  28605 领第{f}层奖励 -> {'★成功' if aok else str((aw or {}).get('msg'))[:20]}")
        nx = _s(r, C_PA_NEXT, {"floor": int(f) + 1, "difficulty": 1}, secs=10)
        nok = (nx or {}).get("flag") == 1
        log(f"  28604 进第{f+1}层 -> {'★成功' if nok else str((nx or {}).get('msg'))[:20]}")
        out["floors"] += 1
        if not nok:
            break
        _wait(r, 1.0)
    out["ok"] = (out["moves"] + out["fights"] + out["relics"]) > 0
    out["msg"] = (f"星際開拓 走{out['moves']}格 打{out['fights']}场 "
                  f"拾{out['relics']}遗物 {out['floors']}层")
    log("  ⇒ " + out["msg"])
    return out


# ======================================================================
# 二、隕落迷宮（adventure）全自动
# ======================================================================
C_LA_INFO = 20600
C_LA_BUFF = 20601
C_LA_ROOMS = 20602
C_LA_TEAM = 20604
C_LA_PICK = 20605
C_LA_FLOOR = 20606
C_LA_ENTER = 20608
C_LA_SKILLS = 20609
C_LA_EVENT = 20620
C_LA_FINGER = 20621     # ★ 猜拳结果
C_LA_QUIZ = 20623       # ★ 答题
C_LA_HP = 20624
C_LA_SKILL = 20625
C_LA_NPC = 20627
C_LA_NPCRET = 20628
C_LA_BOX = 20630
C_LA_SHOP = 20631
C_LA_SHOPALL = 20632
C_LA_SHOPBUY = 20633
C_LA_BOXTASK = 20634
C_LA_BOXGET = 20635

LA_REQ = 0
LA_HANDLE = 1
LA_REFRESH = 2
LA_HOOK = 3

LA_EXT_SKIP = 2         # ★ 跳过战斗
LA_EXT_SERIES = 3       # ★ 连续挑战

LA_ST_LOCK = 0
LA_ST_CAN = 1
LA_ST_DOING = 2
LA_ST_DONE = 3
LA_CHEST_THRESHOLDS = {1: 5, 2: 10, 3: 15, 4: 20, 5: 30}


def la_base(value):
    from daily_plus import labyrinth_base
    return labyrinth_base(value)


def la_chests(value):
    if (not isinstance(value, dict) or set(value) != {"list", "kill_mon"}
            or type(value["kill_mon"]) is not int or not 0 <= value["kill_mon"] <= 0xffffffff
            or not isinstance(value["list"], list)):
        raise ValueError("隕落迷宮宝箱状态未确认")
    rows = {}
    for row in value["list"]:
        if (not isinstance(row, dict) or set(row) != {"id", "status"}
                or type(row["id"]) is not int or row["id"] not in LA_CHEST_THRESHOLDS
                or row["id"] in rows or type(row["status"]) is not int
                or row["status"] not in (0, 1, 2)
                or row["status"] == 1 and value["kill_mon"] < LA_CHEST_THRESHOLDS[row["id"]]):
            raise ValueError("隕落迷宮宝箱档位、状态或击杀门槛未确认")
        rows[row["id"]] = row["status"]
    if set(rows) != set(LA_CHEST_THRESHOLDS):
        raise ValueError("隕落迷宮宝箱列表未完整确认")
    return dict(value, list=sorted((dict(row) for row in value["list"]), key=lambda row: row["id"]))


def la_claim_chests(r, base, out, log):
    """Only exact eligible native IDs, each with a fresh claimed-state read."""
    from copy import deepcopy
    records = out.setdefault("chestEvidence", [])
    claimed = out.setdefault("claimed", [])

    def query(command, values=None):
        record = {"cmd": command, "vals": dict(values or {}), "confirmed": False}
        if command == C_LA_BOXGET:
            record["attempted"] = True
        records.append(record)
        reply = r.send(command, values or {}, secs=6)
        record["reply"] = deepcopy(reply)
        if command == C_LA_INFO:
            la_base(reply)
            record["confirmed"] = True
        elif command == C_LA_BOXTASK:
            la_chests(reply)
            record["confirmed"] = True
        return reply, record

    def cycle():
        current = la_base(query(C_LA_INFO)[0])
        if current != base:
            raise ValueError("隕落迷宮周期或进度变化，未继续领取")

    current = la_chests(query(C_LA_BOXTASK)[0])
    out["chestsBefore"] = deepcopy(current)
    for bid in sorted(LA_CHEST_THRESHOLDS):
        if next(row["status"] for row in current["list"] if row["id"] == bid) != 1:
            continue
        cycle()
        fresh = la_chests(query(C_LA_BOXTASK)[0])
        if fresh != current:
            raise ValueError("隕落迷宮宝箱状态变化，未发送领取")
        ack, record = query(C_LA_BOXGET, {"id": bid})
        if (not isinstance(ack, dict) or set(ack) != {"code", "msg"}
                or type(ack["code"]) is not int or ack["code"] != 1
                or not isinstance(ack["msg"], str)):
            raise ValueError("隕落迷宮宝箱领取应答未确认，未重发")
        cycle()
        after = la_chests(query(C_LA_BOXTASK)[0])
        expected = deepcopy(fresh)
        next(row for row in expected["list"] if row["id"] == bid)["status"] = 2
        if sorted(after["list"], key=lambda row: row["id"]) != sorted(
                expected["list"], key=lambda row: row["id"]) or after["kill_mon"] != fresh["kill_mon"]:
            raise ValueError("隕落迷宮宝箱领取后状态未确认，未重发")
        record["confirmed"] = True
        claimed.append(bid)
        current = after
        log(f"  隕落迷宮：第 {bid} 档宝箱已独立确认领取")
    out["chestsAfter"] = deepcopy(current)
    return current


def la_info(r, log=None):
    d = _s(r, C_LA_INFO, secs=9)
    try:
        d = la_base(d)
    except ValueError as error:
        return {"ok": False, "msg": str(error)}
    out = {"ok": True, "pass_id": int(d.get("pass_id") or 0),
           "pass_num": int(d.get("pass_num") or 0),
           "id": int(d.get("id") or 0), "room": int(d.get("room") or 0),
           "all_finish": int(d.get("is_all_finish") or 0), "base": d}
    if log:
        log(f"  隕落迷宮 历史最高 {out['pass_id']} 层 / 层内计数 {out['pass_num']} / "
            f"当前第 {out['id']} 层 / all_finish={out['all_finish']}")
    return out


def la_pick(r, log=None, top=5, dry=False):
    """★★★ 选 5 伙伴（★ `plist` 是 `[{id}]`）。"""
    log = log or (lambda s: None)
    t = _s(r, C_LA_TEAM, secs=9)
    if (t.get("partners") or []):
        log(f"  已有队伍 {len(t['partners'])} 个")
        return {"ok": True, "msg": "已有队伍"}
    ps = []
    for _ in range(3):
        d = _s(r, 11000, secs=14)
        ps = d.get("partners") or []
        if ps:
            break
        _wait(r, 1.0)
    if not ps:
        return {"ok": False, "msg": "11000 无伙伴"}
    ps.sort(key=lambda x: -(int(x.get("power") or 0)))
    plist = [{"id": p.get("partner_id")} for p in ps[:top]]
    if dry:
        return {"ok": True, "msg": "(dry)"}
    rr = _s(r, C_LA_PICK, {"plist": plist}, secs=12)
    ok = (rr or {}).get("code") == 1
    log(f"  20605 选伙伴 {len(plist)} 个 -> {'★成功' if ok else str((rr or {}).get('msg'))[:20]}")
    return {"ok": ok, "msg": str((rr or {}).get("msg") or "")}


def la_rooms(r, log=None):
    d = _s(r, C_LA_ROOMS, secs=9)
    rl = d.get("room_list") or []
    if log:
        from collections import Counter
        c = Counter(int(x.get("status") or 0) for x in rl)
        log(f"  20602 房间 {len(rl)} 个 状态{dict(c)}")
    return rl


def _legacy_la_event(r, log=None, room_id=0, action=LA_HANDLE, ext=None, secs=14):
    """★ 20620 事件（带 20062 跳过）。"""
    cli = getattr(r, "cli", None)
    body = {"room_id": int(room_id), "action": int(action), "ext_list": ext or []}
    if cli is None:
        return _s(r, C_LA_EVENT, body, secs=secs)
    t0 = time.time()
    try:
        cli.send(C_LA_EVENT, body)
    except _ModeHalted:
        raise
    except Exception as e:
        return {"code": -1, "msg": type(e).__name__}
    got = []
    seen = False
    while time.time() - t0 < secs:
        try:
            for c, d in cli.pump(seconds=0.5):
                got.append((c, d))
                if c == 20002 and not seen:
                    seen = True
                    try:
                        cli.send(20062, {})
                    except _ModeHalted:
                        raise
                    except Exception:
                        pass
                if c == 20006:
                    break
        except _ModeHalted:
            raise
        except Exception:
            break
        if any(c == 20006 for c, _ in got):
            break
        if any(c == C_LA_EVENT for c, _ in got) and not seen:
            break
    res, br = None, None
    for c, d in got:
        if c == C_LA_EVENT:
            res = d
        if c == 20006:
            br = d.get("result")
    out = dict(res or {"code": -1, "msg": "无回包"})
    out["battle"] = br
    out["frames"] = [c for c, _ in got]
    return out


def _legacy_la_handle_event(r, log=None, room_id=0, evt_id=0):
    """自动处理事件（★ 按 evt_id 精准调用，不是每房都发 5 个协议）。

    ## ★★ 2026-10-23 性能修正
    ```
    旧：每房都发 20621/20623/20627/20630/20631 共 5 个
        每个 secs=7 ⇒ 25 房 × 12 秒 = 308 秒
    新：只发 20620 action=1（带跳过+连续）
        只有失败时才补发对应协议
    ⇒ 25 房 × ~2 秒 ≈ 50 秒
    ```
    """
    log = log or (lambda s: None)
    _ev = str(evt_id or "0")
    ext = [{"type": LA_EXT_SKIP, "val": 1},
           {"type": LA_EXT_SERIES, "val": 1}]
    # ① 直接 action=1（跳过 + 连续）
    h = _legacy_la_event(r, log=log, room_id=room_id, action=LA_HANDLE,
                 ext=ext, secs=12)
    if (h or {}).get("code") in (1, 2):
        return h
    msg = str((h or {}).get("msg") or "")
    # ② 怪物格 / 已通关 ⇒ 不需要补
    if _ev.startswith("1073") or _ev.startswith("810") or "已通關" in msg:
        return h
    # ③ 只针对特定类型补发一个协议
    tail = _ev[-2:]
    if tail == "07" or "題" in msg or "题目" in msg:
        qz = _s(r, C_LA_QUIZ, secs=5)
        if qz:
            log(f"    答題 {str(qz)[:30]}")
    elif tail == "03" or "猜" in msg:
        fg = _s(r, C_LA_FINGER, secs=5)
        if fg:
            log(f"    猜拳 {str(fg)[:30]}")
    elif tail == "04" or "寶箱" in msg or "宝箱" in msg:
        _s(r, C_LA_BOX, secs=5)
    elif tail == "06" or "NPC" in msg:
        _s(r, C_LA_NPC, secs=5)
    elif tail == "14" or "商店" in msg:
        _s(r, C_LA_SHOP, secs=5)
    # ④ 再试一次 action=1
    return _legacy_la_event(r, log=log, room_id=room_id, action=LA_HANDLE,
                    ext=ext, secs=10)



def la_run(r, log=None, dry=False, max_rooms=3000, stop=None, options=None):
    """★★★ 隕落迷宮全自动。"""
    out = {"ok": False, "rooms": 0, "fights": 0, "events": 0, "msg": ""}
    if type(max_rooms) is not int or not 1 <= max_rooms <= 5000:
        out["msg"] = "隕落迷宮房间上限为0或无效，未执行"
        return out
    return _run_mode(r, stop, log, out, _la_run, dry=dry, max_rooms=max_rooms, options=options)


def _la_run(r, log, out, dry, max_rooms, options=None):
    log = log or (lambda s: None)
    if options is not None and not isinstance(options, dict):
        raise ValueError("隕落迷宮设置格式无效")
    if type(dry) is not bool:
        raise ValueError("隕落迷宮预览开关无效")
    for key in ("claim_box", "advance", "answer_try", "open_chests"):
        if key in (options or {}) and type(options[key]) is not bool:
            raise ValueError("隕落迷宮事件开关无效")
    if dry:
        from daily_plus import la_status
        state = la_status(r, log=log, stop=r.stopped)
        out.update(ok=state["verified"], preview=True, state=state,
                   msg="仅预览：" + state["why"])
        return out
    info = la_info(r, log=log)
    if not info.get("ok"):
        out["msg"] = info.get("msg", "")
        return out
    base = info["base"]
    out["before"] = dict(base)
    now = getattr(r.client, "now", time.time)()
    if base["start_time"] > now or base["end_time"] and base["end_time"] <= now:
        out.update(ok=True, idle=True, msg="隕落迷宮本轮尚未开放或已经结束，未选队或操作房间")
        return out
    from daily_plus import labyrinth_entry_needed
    needs_entry = info["all_finish"] == 1 and labyrinth_entry_needed(r, base, r.stopped)
    out["needsEntry"] = needs_entry
    from labyrinth_runtime import load_rules
    next_floor = str(base['id'] + 1) in load_rules()['floors']
    last_floor_clean = False
    if info['all_finish'] == 1 and not needs_entry and not next_floor:
        rooms = _s(r, C_LA_ROOMS, secs=6)
        from query_runtime import validate_fields
        validate_fields(r.client.codec.recv[str(C_LA_ROOMS)], rooms)
        last_floor_clean = not any(row['status'] in (1, 2) for row in rooms['room_list'])
    if last_floor_clean:
        out["claimed"] = []
        if (options or {}).get("claim_box", True):
            la_claim_chests(r, base, out, log)
        out.update(ok=True, idle=not out["claimed"],
                   msg=f"隕落迷宮本轮已全部完成，确认领取 {len(out['claimed'])} 档宝箱；未重新选队或扫房")
        return out
    from labyrinth_runtime import explore
    return explore(r, log, out, base, max_rooms, options)


def _legacy_la_explore(r, log, out, base, dry, max_rooms):
    """Historical implementation only; never registered or called by la_run."""
    pk = la_pick(r, log=log, dry=dry)
    if not pk.get("ok"):
        out["msg"] = pk.get("msg", "")
        return out
    if dry:
        out["ok"] = True
        out["msg"] = "(dry)"
        return out
    tried = set()
    for rnd in range(max_rooms):
        r.check()
        rooms = la_rooms(r, log=None)
        if not rooms:
            log("  无房间 ⇒ 停")
            break
        # ★ 守卫/探索中优先
        def _rk(x):
            st = int(x.get("status") or 0)
            return (0 if st in (LA_ST_CAN, LA_ST_DOING) else 1,
                    int(x.get("id") or 0))
        rooms.sort(key=_rk)
        tgt = None
        for x in rooms:
            rid = int(x.get("id") or 0)
            if rid in tried:
                continue
            tgt = x
            break
        if tgt is None:
            log("  所有房间试过 ⇒ 停")
            break
        rid = int(tgt.get("id") or 0)
        st = int(tgt.get("status") or 0)
        ev = tgt.get("evt_id")
        tried.add(rid)
        log(f"  轮{rnd+1} 房 {rid} status={st} evt={ev}")
        _s(r, C_LA_ENTER, {"room_id": rid}, secs=9)
        _wait(r, 0.3)
        h = _legacy_la_handle_event(r, log=log, room_id=rid, evt_id=ev)
        code = (h or {}).get("code")
        msg = str((h or {}).get("msg") or "")
        br = h.get("battle")
        if code in (1, 2):
            out["rooms"] += 1
            if br == 1:
                out["fights"] += 1
                log("    ★ 打赢")
            else:
                out["events"] += 1
                log(f"    ★ 成功 {msg[:16]}")
        else:
            log(f"    失败 {msg[:20]}")
        _wait(r, 0.6)
    final = la_base(r.send(C_LA_INFO, {}, secs=6))
    if (base["start_time"], base["end_time"]) != (final["start_time"], final["end_time"]):
        raise ValueError("隕落迷宮周期变化，未继续领奖")
    la_claim_chests(r, final, out, log)
    out["ok"] = (out["rooms"] + out["fights"]) > 0
    out["msg"] = f"隕落迷宮 探索{out['rooms']}房 打赢{out['fights']}场 事件{out['events']}"
    log("  ⇒ " + out["msg"])
    return out


# ======================================================================
# 三、注册成任务
# ======================================================================
def _mk_interstellar3():
    try:
        from task_registry import Task, TaskResult
    except Exception:
        from task_registry import Task, TaskResult

    def run(bot, ctx):
        log = ctx.get("log", print)
        stopped = ctx.get("stop") or (lambda: False)
        if stopped():
            return TaskResult(False, 0, "已停止，未执行星際開拓", skipped=True)
        ps = (ctx.get("params") or {}).get("interstellar") or {}
        dry = ps.get("dry_run", False)
        if type(dry) is not bool:
            return TaskResult(False, 0, "星際開拓预览开关无效，未执行")
        floors = ps.get("floors", 3)
        if type(floors) is not int or floors < 0:
            return TaskResult(False, 0, "星際開拓层数上限无效，未执行")
        if floors == 0:
            return TaskResult(False, 0, "星際開拓层数上限为0，未执行", skipped=True)
        import task_feature as TF
        r = TF.make_r(bot, log)
        rounds = ps.get("max_rounds", 240)
        if type(rounds) is not int or not 1 <= rounds <= 500:
            return TaskResult(False, 0, "星際開拓探索预算无效，未执行")
        options = {key: ps.get(key, default) for key, default in (
            ("do_fight", True), ("skip_fight", True), ("claim_box", True),
                ("claim_order", True), ("next_floor", True), ("fail_limit", 3))}
        res = pa_run(r, log=log, dry=dry, max_floors=floors,
                     max_rounds=rounds, stop=stopped, options=options)
        ok = res.get("ok") is True and not stopped()
        if not dry and options["do_fight"] and res.get("pending"):
            ok = False
        battles = res.get("battles", res.get("fights", 0))
        return TaskResult(ok, battles,
                          "已停止；已返回进度保留，未确认全部完成" if stopped()
                          else res.get("msg", ""),
                          [{"modeResult": res}],
                          skipped=(ok and dry),
                          idle=(ok and battles == 0 and not dry))

    return Task("interstellar", "星際開拓", "每2天重置", run, probe=C_PA_TILE,
                desc="全自动框架（自己发包/自己跳过/自己选遗物）\n"
                     "28613 武将(过滤 hp_per>0) → 28611 布阵(flag=0) → 28603 格子\n"
                     "→ 28600 action=0 移动\n"
                     "→ 遗物格(evt=302x) 收 28614 → 28600 action=1 + ext_list[{type:5,val1:buff_id}]\n"
                     "→ 怪格 28600 action=1 + ext_list[阵法/神兵/上阵/type:10 跳过]\n"
                     "→ 28605 领层奖 → 28604 下一层(floor=当前+1)",
                need_team=False, default=True)


def _mk_labyrinth3():
    try:
        from task_registry import Task, TaskResult
    except Exception:
        from task_registry import Task, TaskResult

    def run(bot, ctx):
        log = ctx.get("log", print)
        stopped = ctx.get("stop") or (lambda: False)
        if stopped():
            return TaskResult(False, 0, "已停止，未执行隕落迷宮", skipped=True)
        ps = (ctx.get("params") or {}).get("labyrinth") or {}
        dry = ps.get("dry_run", False)
        if type(dry) is not bool:
            return TaskResult(False, 0, "隕落迷宮预览开关无效，未执行")
        rooms = ps.get("max_rooms", 3000)
        if type(rooms) is not int or rooms < 0:
            return TaskResult(False, 0, "隕落迷宮房间上限无效，未执行")
        if rooms == 0:
            return TaskResult(False, 0, "隕落迷宮房间上限为0，未执行", skipped=True)
        import task_feature as TF
        r = TF.make_r(bot, log)
        res = la_run(r, log=log, dry=dry, max_rooms=rooms, stop=stopped, options=ps)
        ok = res.get("ok") is True and not stopped()
        done = res.get("rooms", 0) + len(res.get("claimed", []))
        return TaskResult(ok, done,
                          "已停止；已返回进度保留，未确认全部完成" if stopped()
                          else res.get("msg", ""),
                          [{"modeResult": res}],
                          skipped=(ok and dry),
                          idle=(ok and done == 0 and not dry))

    return Task("labyrinth", "隕落迷宮", "每2天重置", run, probe=C_LA_INFO,
                desc="按当前周期探索；本轮完成后不重新选队或扫房，宝箱逐档复查。\n"
                     "20600 基础 → 20605 选5伙伴([{id}]) → 20602 房间\n"
                     "→ 20608 仅开可探索房 → 原生事件选项与本次推送\n"
                     "→ 本层交互处理完再下楼；猜拳按设置下注，商店仅查看不购买\n"
                     "→ 20634/20635 宝箱任务",
                need_team=False, default=True)


if __name__ == "__main__":
    import argparse
    ap = argparse.ArgumentParser(description="星際開拓 / 隕落迷宮 全自动")
    ap.add_argument("which", choices=("pa", "la"), help="pa=星際開拓 la=隕落迷宮")
    ap.add_argument("-a", "--account", default="")
    ap.add_argument("-p", "--password", default="")
    ap.add_argument("--srv", default="")
    ap.add_argument("--channel", default="gjx")
    ap.add_argument("--floors", type=int, default=2)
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
    if a.which == "pa":
        pa_run(r, log=print, dry=a.dry, max_floors=a.floors)
    else:
        la_run(r, log=print, dry=a.dry)
    try:
        bot.close()
    except Exception:
        pass
