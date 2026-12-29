#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""BOSS秘境任务入口。当前使用 bossrealm_runtime 的原生协议和状态复查。

以下为历史调查记录；_legacy_ 函数不供任务、预览或 CLI 调用。

## ★★★ 我的三次找错（这条教训要记住）

```
第 1 次：我以为 25300 段是 BOSS秘境
         ⇒ 实际是 orderaction（新订单活动）
第 2 次：我按配置特征（unit_id/combat_time/buy_time）反查到 28215
         ⇒ 实际是 actionyearmonster（年獸）！
         ⇒ 整段 28200~28224 都回「活動沒開始」
第 3 次：我从界面文件名反查
         `boss_sr_main_window.lua` / `boss_sr_info_window.lua`
         ⇒ 里面硬编码 `SendProtocal(31000, {})` / `SendProtocal(31002, {})`
         ⇒ ★ **310xx 才是真的 BOSS秘境**
```

**★ 教训：`protos.json` 是旧版抓的，热更新新增的协议不在里面。
   界面文件名（`xxx_main_window.lua`）里硬编码的协议号才是最可靠的。**

## 协议（`hot_proto_mate.lua` 的 schema）

```lua
[31000] = {}                    -- 基础数据（空 body）
[31001] = { { type="uint8", name="id" } }   -- 查某个秘境详情/进战斗
[31002] = {}                    -- 挑战
[31003] = {}                    -- ?
[31004] = { { type="uint8", name="id" } }   -- 领通关奖励
[31005] = {}                    -- ?
```

## 实测（2026-10-19 周三）

```
31000 {}        -> 74 字节，含 unit_id 88801/88802/88803（3 个 BOSS）
31001 {id:1}    -> 「今日無法挑戰該秘鏡」  （物理秘境，周一二开）
31001 {id:2}    -> 「相關類型戰鬥正在進行中」（異能秘境，今天开！有战斗锁）
31001 {id:3}    -> 「今日無法挑戰該秘鏡」  （均衡秘境，周五末开）
31002 {}        -> 「當前挑戰次數已滿」    （今天已打满 2 次）
31004 {id:1/2}  -> 「該通關獎勵暫時無法領取」（要先通关）
```

**⇒ BOSS秘境一直是开着的，每天 2 次，按星期切换 3 个秘境。**

## 配置（`config_boss_secret_realm_data.lua`）

```lua
data_const = {
  join_lev       = 120,     -- 指挥官 120 级
  refresh_time   = 86400,   -- 每天刷新
  refresh_number = 2,       -- ★ 每天 2 次
}
data_base = {
  {id=1, name="物理秘境",  open_day={1,2},   career_type=3},
  {id=2, name="異能秘境",  open_day={3,4},   career_type=2},
  {id=3, name="均衡秘境",  open_day={5,6,7}, career_type=0},
}
data_customs = {
  {group=1, unit_id=88801, power=3000000, limit_desc="物理夥伴傷害翻倍"},
  {group=2, unit_id=88802, power=4500000, limit_desc="異能夥伴傷害翻倍"},
  {group=3, unit_id=88803, power=6000000, limit_desc="輸出夥伴傷害翻倍"},
}
data_buy_count = { {cost=50, num=1}, {cost=100, num=2} }
data_award = {  -- 排名奖励 14001/10403/金币
  {min=1,max=1,...}, {min=2,max=2,...}, {min=3,max=3,...},
  {min=4,max=10,...}, {min=11,max=20,...}, {min=21,max=100,...},
}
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

# ★ 热更新协议（protos.json 里没有，必须用 _send_raw）
CMD_BSR_INFO = 31000      # {} 基础数据
CMD_BSR_FIGHT = 31001     # ★ {id:uint8} 进战斗（空回包 = 成功开战）
CMD_BSR_BUY = 31002       # ★ {} 買次數（实测回「購買成功」）
CMD_BSR_31003 = 31003
CMD_BSR_AWARD = 31004     # {id:uint8} 领通关奖励
CMD_BSR_31005 = 31005

# ★ 3 个秘境（data_base 原文）
REALMS = {
    1: {"name": "物理秘境", "open_day": (1, 2), "career_type": 3,
        "group": 1, "unit_id": 88801, "power": 3000000,
        "desc": "周一、周二開啟", "limit_desc": "物理夥伴傷害翻倍"},
    2: {"name": "異能秘境", "open_day": (3, 4), "career_type": 2,
        "group": 2, "unit_id": 88802, "power": 4500000,
        "desc": "周三、周四開啟", "limit_desc": "異能夥伴傷害翻倍"},
    3: {"name": "均衡秘境", "open_day": (5, 6, 7), "career_type": 0,
        "group": 3, "unit_id": 88803, "power": 6000000,
        "desc": "周五、周末開啟", "limit_desc": "輸出夥伴傷害翻倍"},
}

JOIN_LEV = 120
REFRESH_NUMBER = 2
BUY_TIERS = ((50, 1), (100, 2))


def _raw_send(r, cmd, body=b"", secs=8.0):
    """★ 发热更新协议（`protos.json` 没有 schema，必须走 `_send_raw`）。

    Returns:
        `{"raw": bytes, "text": str}` 或 None
    """
    cli = getattr(r, "cli", None)
    if cli is None:
        return None
    try:
        cli._send_raw(cmd, body)
    except Exception:
        return None
    got = None
    t0 = time.time()
    while time.time() - t0 < secs:
        try:
            for c, d in cli.pump(seconds=0.6):
                if c == cmd:
                    got = d
        except Exception:
            break
        if got is not None:
            break
    if got is None:
        return None
    raw = b""
    if isinstance(got, dict):
        h = got.get("_raw")
        if isinstance(h, str):
            try:
                raw = bytes.fromhex(h)
            except Exception:
                raw = b""
    return {"raw": raw, "text": _decode(raw), "body": got}


def _decode(b):
    """★ 从原始字节里解出 UTF-8 文本（跳过前面的长度头）。"""
    if not b:
        return ""
    for skip in (0, 2, 4, 6, 8):
        try:
            s = b[skip:].decode("utf-8")
            if s and s.strip():
                # 过滤掉纯控制字符
                if sum(1 for ch in s if ch.isprintable() or ch == "\n") >= len(s) * 0.8:
                    return s.strip()
        except Exception:
            continue
    return ""


def _legacy_bsr_info(r, log=None):
    """★ 31000 基础数据。"""
    log = log or (lambda s: None)
    res = _raw_send(r, CMD_BSR_INFO, b"", secs=9)
    out = {"ok": False, "raw_len": 0, "units": [], "msg": ""}
    if not res:
        out["msg"] = "31000 无回包"
        log("  " + out["msg"])
        return out
    b = res["raw"]
    out["ok"] = True
    out["raw_len"] = len(b)
    for rid, info in REALMS.items():
        ub = int(info["unit_id"]).to_bytes(4, "big")
        if ub in b:
            out["units"].append(rid)
    log(f"  31000 {len(b)} 字节，含秘境 {out['units']}")
    return out


def _legacy_bsr_probe_stage(r, log=None, realm=None):
    """★ 31001 {id} 查某个秘境今天能不能打。"""
    log = log or (lambda s: None)
    rid = int(realm or 0) or today_open()
    if not rid:
        return {"ok": False, "msg": "今天没有开放的秘境"}
    res = _raw_send(r, CMD_BSR_FIGHT, bytes([rid]), secs=9)
    if not res:
        return {"ok": False, "rid": rid, "msg": "31001 无回包"}
    txt = res["text"]
    info = REALMS.get(rid) or {}
    ok = not txt   # ★ 空文本 = 可以打
    log(f"  31001 id={rid}（{info.get('name')}）-> "
        f"{txt[:30] if txt else '★可打'}")
    return {"ok": ok, "rid": rid, "msg": txt, "raw": res["raw"]}


def _legacy_bsr_fight(r, log=None, realm=None, dry=False):
    """boss_secret_realm"""
    log = log or (lambda s: None)
    out = {"ok": False, "rid": 0, "msg": "", "text": "",
           "result": None, "rewards": []}
    rid = int(realm or 0) or today_open()
    if not rid:
        out["msg"] = "今天没有开放的秘境"
        log("  " + out["msg"])
        return out
    info = REALMS.get(rid) or {}
    log(f"  目標：{info.get('name')}（{info.get('desc')}）")
    if dry:
        log(f"  (dry) 将挑戰 {info.get('name')}")
        out["ok"] = True
        out["msg"] = "(dry)"
        return out
    cli = getattr(r, "cli", None)
    if cli is None:
        out["msg"] = "无 cli"
        return out
    t0 = time.time()
    try:
        cli._send_raw(CMD_BSR_FIGHT, bytes([rid]))
    except Exception as e:
        out["msg"] = f"{type(e).__name__}: {str(e)[:40]}"
        log("  " + out["msg"])
        return out
    got = []
    seen = False
    while time.time() - t0 < 25:
        try:
            for c, dd in cli.pump(seconds=0.5):
                got.append((c, dd))
                if c == 20002 and not seen:
                    seen = True
                    try:
                        cli.send(20062, {})
                        log(f"    ★ 20002（{time.time()-t0:.1f}s）⇒ 20062 跳過")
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
    if out["result"] is None:
        for c, dd in got:
            if c == CMD_BSR_FIGHT and isinstance(dd, dict):
                raw = dd.get("_raw", "")
                if raw:
                    try:
                        out["text"] = _decode(bytes.fromhex(raw))
                    except Exception:
                        pass
        out["msg"] = out["text"][:30] or "未收到結算"
        log(f"  31001 -> {out['msg']}")
        return out
    out["ok"] = out["result"] == 1
    out["msg"] = (f"{info.get('name')} "
                  + ("戰勝" if out["ok"]
                     else f"戰敗(result={out['result']})"))
    log("  " + ("★ " if out["ok"] else "") + out["msg"])
    return out


def _legacy_bsr_award(r, log=None, realm=None, dry=False):
    """★ 31004 {id} 领通关奖励。"""
    log = log or (lambda s: None)
    rid = int(realm or 0) or today_open()
    if not rid:
        return {"ok": False, "msg": "今天没有开放的秘境"}
    if dry:
        log(f"  (dry) 将领 id={rid} 奖励")
        return {"ok": True, "msg": "(dry)"}
    res = _raw_send(r, CMD_BSR_AWARD, bytes([rid]), secs=9)
    if not res:
        return {"ok": False, "msg": "31004 无回包"}
    txt = res["text"]
    ok = not txt
    log(f"  31004 id={rid} -> {txt[:30] if txt else '★领取成功'}")
    return {"ok": ok, "msg": txt}


def _legacy_bsr_buy(r, log=None, dry=False):
    """★ 31002 買次數（实测回「購買成功」）。

    配置：`data_buy_count = { {cost=50,num=1}, {cost=100,num=2} }`
    """
    log = log or (lambda s: None)
    if dry:
        log("  (dry) 将買次數")
        return {"ok": True, "msg": "(dry)"}
    res = _raw_send(r, CMD_BSR_BUY, b"", secs=9)
    if not res:
        return {"ok": False, "msg": "31002 无回包"}
    txt = res["text"]
    ok = ("購買成功" in txt) or ("成功" in txt) or (not txt)
    log(f"  31002 買次數 -> {txt[:30] if txt else '★成功'}")
    return {"ok": ok, "msg": txt}


def today_open(day=None):
    """★ 今天开哪个秘境。"""
    import datetime
    if day is None:
        day = datetime.datetime.now().isoweekday()
    for rid, v in REALMS.items():
        if day in v["open_day"]:
            return rid
    return 0


def _mk_bossrealm():
    """注册成任务。"""
    try:
        from task_registry import Task, TaskResult
    except Exception:
        from task_registry import Task, TaskResult

    def run(bot, ctx):
        log = ctx.get("log", print)
        import task_feature as TF
        from bossrealm_runtime import run_bossrealm
        return run_bossrealm(TF.make_r(bot, log), (ctx.get("params") or {}).get("bossrealm"),
                             log, ctx.get("stop"))

    return Task("bossrealm", "BOSS秘境", "活动", run, probe=CMD_BSR_INFO,
                desc="查询原生状态 → 使用现有剧情阵容和次数挑战 → 专用结算及状态复查；"
                     "预览不挑战，不购买次数或自动换阵",
                need_team=False, default=False)


if __name__ == "__main__":
    import argparse
    ap = argparse.ArgumentParser(description="BOSS秘境")
    ap.add_argument("-a", "--account", default="")
    ap.add_argument("-p", "--password", default="")
    ap.add_argument("--srv", default="")
    ap.add_argument("--channel", default="gjx")
    ap.add_argument("--realm", type=int, default=0)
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
    result = _mk_bossrealm().run(bot, {"log": print, "params": {"bossrealm": {
        "realm": a.realm, "dry_run": a.dry or a.probe}}})
    print(result.detail)
    try:
        bot.close()
    except Exception:
        pass
