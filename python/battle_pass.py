#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★★ 模因战令自动领取（后端 `BattlePass` / `29331~29333`）。

## 用户要求（2026-10-22）
> 「还有模因战令自动领取你加一下，免费我忘了，
>   拿钻石开那个免费的领就行，那个性价比最高」

## ★ 反查路径
```
① 前端映射：界面名「模因战令」/「战令」
② 后端模块：`game/activity_new/`（`new_activity_controller.lua`）
③ 协议：29331~29333
```

## 协议

```
29331 {}                      -> {end_time, group_id, activity,
                                  junior_status, senior_status, reward_list}
                                  ★ junior_status = 免费档
                                  ★ senior_status = 付费档
29332 {group_id}              -> {flag, msg}   ★ 领免费档（junior）
29333 {group_id, reward_id}   -> {flag, msg}   ★ 领指定等级奖励
29321 {}                      -> {end_time, group_list}   全部战令组
29322 {sale_id, num}          -> {code, msg}  买
```

## ★★★ 实测（2026-10-22）

```
29331 {}  -> {end_time:555397, group_id:8, activity:0,
              junior_status:0, senior_status:0, reward_list:[]}
              ★ group_id=8 是当前生效的战令组
              ★ reward_list 空 = 等级还没到

29332 {group_id:1} -> {'flag':0, 'msg':'獎勵不存在'}
29332 {group_id:2} -> {'flag':0, 'msg':'獎勵不存在'}
29332 {group_id:8} -> {'flag':1, 'msg':''}   ★★★ 领取成功！

29333 {group_id:8, reward_id:1} -> {'flag':0, 'msg':'未達到領取條件'}
29333 {group_id:8, reward_id:2} -> {'flag':0, 'msg':'未達到領取條件'}
29333 {group_id:8, reward_id:3} -> {'flag':0, 'msg':'未達到領取條件'}
```

**⇒ `29332 {group_id}` 就是「一键领全部免费档」，不需要逐个 `29333`。**

## ★ 用户的「性价比最高」

```
战令有两档：
  junior（免费档）  ← 免费，必领
  senior（付费档）  ← 要用钻石/元宝开通

用户说「拿钻石开那个免费的领就行，那个性价比最高」
⇒ 只领 junior（免费档），不开 senior
⇒ 29332 就是领 junior
```

## ★ 组号从哪来

```
29331 返回的 group_id=8 就是当前战令组号
⇒ 不能硬编码 1/2/3，必须用 29331 返回的 group_id
⇒ 实测 gid=1/2 报「獎勵不存在」，只有 8 有效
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

CMD_BP_INFO = 29331       # 战令信息
CMD_BP_CLAIM = 29332      # ★ 领免费档 {group_id}
CMD_BP_CLAIM_ONE = 29333  # 领指定奖励 {group_id, reward_id}
CMD_BP_GROUPS = 29321     # 全部战令组
CMD_BP_BUY = 29322        # 买


def _s(r, cmd, body=None, secs=10.0):
    try:
        return r.send(cmd, body or {}, secs=secs) or {}
    except Exception:
        return {}


def bp_info(r, log=None):
    """★ 29331 战令信息。"""
    log = log or (lambda s: None)
    d = _s(r, CMD_BP_INFO, secs=10)
    if not d:
        return {"ok": False, "msg": "29331 无回包"}
    out = {"ok": True,
           "group_id": int(d.get("group_id") or 0),
           "activity": int(d.get("activity") or 0),
           "junior": int(d.get("junior_status") or 0),
           "senior": int(d.get("senior_status") or 0),
           "end_time": d.get("end_time"),
           "rewards": d.get("reward_list") or []}
    log(f"  29331 group_id={out['group_id']} 免费档={out['junior']} "
        f"付费档={out['senior']} 奖励{len(out['rewards'])}条")
    return out


def bp_claim_free(r, log=None, dry=False):
    """★★★ 29332 领免费档（junior）。

    ## ★ 关键
    ```
    29332 {group_id}   ← group_id 必须用 29331 返回的，不能硬编码
    实测：gid=1/2 -> 獎勵不存在，gid=8 -> flag:1 成功
    ```
    """
    log = log or (lambda s: None)
    info = bp_info(r, log=log)
    if not info.get("ok"):
        return {"ok": False, "msg": info.get("msg", "")}
    gid = info.get("group_id") or 0
    if not gid:
        log("  ⚠️ group_id=0，跳过")
        return {"ok": False, "msg": "group_id=0"}
    if dry:
        log(f"  (dry) 将领 group_id={gid} 的免费档")
        return {"ok": True, "msg": "(dry)"}
    # ★★★ 2026-10-22 實測：`junior_status=1` = 免費檔**已領**
    #   29332 此時回「獎勵已解鎖」（不是失敗）
    if info.get("junior") == 1:
        log(f"  29332 gid={gid} 免費檔已領（junior_status=1）")
        return {"ok": True, "msg": "已領", "group_id": gid, "already": True}
    d = _s(r, CMD_BP_CLAIM, {"group_id": gid}, secs=10)
    flag = (d or {}).get("flag")
    msg = str((d or {}).get("msg") or "")
    ok = flag == 1 or "已解鎖" in msg or "已領" in msg
    log(f"  29332 领免谹檔 gid={gid} -> {'★成功' if ok else msg[:24]}")
    return {"ok": ok, "msg": msg, "group_id": gid}


def bp_claim_levels(r, log=None, dry=False, max_level=60):
    """★ 29333 逐个等级领（`29332` 没领完时用）。"""
    log = log or (lambda s: None)
    info = bp_info(r, log=log)
    gid = info.get("group_id") or 0
    if not gid:
        return {"ok": False, "n": 0, "msg": "group_id=0"}
    n = 0
    for rid in range(1, int(max_level) + 1):
        if dry:
            break
        d = _s(r, CMD_BP_CLAIM_ONE, {"group_id": gid, "reward_id": rid}, secs=8)
        if (d or {}).get("flag") == 1:
            n += 1
            log(f"    29333 rid={rid} -> ★")
        else:
            m = str((d or {}).get("msg") or "")
            if "未達到" in m:
                continue
            if "不存在" in m:
                break
        time.sleep(0.25)
    log(f"  29333 逐个领 -> {n} 个")
    return {"ok": n > 0, "n": n, "msg": f"逐个领 {n} 个"}


def bp_activity_levels(r, log=None):
    """★ 讀活跃戰令的檔位門檻（`holiday_activity_order_data` group_id=8）。

    ## 配置原文
    ```lua
    group_id=8, reward_id=1, activity=120, junior_reward={{50046,1}},
                senior_reward={{50951,1},{28909,50}}
    group_id=8, reward_id=2, activity=200, junior_reward={{10403,1}},
                senior_reward={{72004,20},{37014,2}}
    ...
    group_id=8, reward_id=10, activity=???
    ```
    ⇒ **`activity` = 需要的活跃度**
    ⇒ `junior_reward` = 免谹檔（金幣/材料）
    ⇒ `senior_reward` = 钻石檔（用户要的）
    """
    import re as _re
    out = {}
    try:
        p = os.path.join(os.path.dirname(os.path.abspath(__file__)),
                         "src_lua", "config", "holiday_activity_order_data.lua")
        if not os.path.isfile(p):
            return out
        txt = open(p, encoding="utf-8", errors="replace").read()
        c = _re.sub(r"\s+", " ", txt)
        for m in _re.finditer(r"group_id=(\d+), reward_id=(\d+), activity=(\d+)", c):
            gid = int(m.group(1))
            if gid != 8:
                continue
            out[int(m.group(2))] = int(m.group(3))
    except Exception:
        pass
    return out


def bp_run(r, log=None, dry=False, do_daily=False):
    """★★★★ 模因戰令 / 活跃戰令一條龍。

    ## ★★★★★ 2026-10-22 實測：戰令領取有**活跃度門檻**

    ```
    group_id=8 的 10 檔：
      rid=1  activity=120
      rid=2  activity=200
      rid=3  activity=280
      rid=4  activity=360
      rid=5  activity=400
      rid=6  activity=430
      rid=7  activity=460
      rid=8  activity=500
      rid=9  activity=520
      rid=10 activity=???
    ⇒ 活跃度=0 時全部「未達到領取條件」
    ```

    ⇒ **必須先做日常把活跃度拉起來，才能領戰令。**

    Args:
        do_daily: 若 True，領之前先跑一遍日常拉活跃度
    """
    log = log or (lambda s: None)
    out = {"ok": False, "claimed": 0, "msg": "", "activity": 0}
    # ★★★ 2026-10-22：領戰令前先送一遍可領任務（拉活跃度）
    #   實測：活跃度=0 時全部戰令「未達到領取條件」
    #   送完 4 個任務 -> 活跃度 0->35
    #   ⇒ 必須先送任務，但要達 120 還需要做完日常
    if not dry:
        try:
            _q = _s(r, 10400, secs=9)
            _n = 0
            for _x in (_q.get("quest_list") or []):
                if _x.get("finish") == 1:
                    _rr = _s(r, 10406, {"id": _x.get("id")}, secs=8)
                    if (_rr or {}).get("flag") == 1:
                        _n += 1
                    time.sleep(0.3)
            if _n:
                log(f"  先送 {_n} 個可領任務（拉活跃度）")
                time.sleep(1.2)
        except Exception:
            pass
    # ① 看活跃度
    a = {}
    try:
        a = r.assets(refresh=True) or {}
    except Exception:
        pass
    act = int(a.get("activity") or 0)
    out["activity"] = act
    log(f"  當前活跃度 = {act}")
    # ② 看檔位門檻
    lv = bp_activity_levels(r, log=log)
    if lv:
        need = sorted(lv.items())
        can = [rid for rid, act_need in need if act >= act_need]
        log(f"  戰令 {len(need)} 檔，活跃度達標 {len(can)} 檔 "
            f"（最低門檻 {need[0][1]}）")
    # ③ 29331 拿當前組
    info = bp_info(r, log=log)
    if not info.get("ok"):
        out["msg"] = info.get("msg", "")
        return out
    gid = info.get("group_id") or 0
    if not gid:
        out["msg"] = "無生效戰令"
        log("  " + out["msg"])
        return out
    # ④ 29332 先領免谹檔（junior）
    c = bp_claim_free(r, log=log, dry=dry)
    if c.get("ok") and not c.get("already"):
        out["claimed"] += 1
    # ⑤ 29333 逐個領（含 senior 鑽石檔）
    n = 0
    for rid in range(1, 21):
        if dry:
            break
        d = _s(r, CMD_BP_CLAIM_ONE, {"group_id": gid, "reward_id": rid}, secs=8)
        flag = (d or {}).get("flag")
        msg = str((d or {}).get("msg") or "")
        if flag == 1:
            n += 1
            log(f"    29333 rid={rid} -> ★領取成功")
        elif "不存在" in msg:
            break
        elif "未達到" in msg:
            continue
        time.sleep(0.3)
    out["claimed"] += n
    out["ok"] = out["claimed"] > 0
    out["msg"] = (f"戰令 領 {out['claimed']} 檔"
                  f"（group_id={gid} 活跃度={act}）")
    log("  ⇒ " + out["msg"])
    return out


def _mk_battlepass2():
    """Keep the saved key/default while sharing the confirmed reward engine."""
    import task_feature as TF
    task = TF.mk_battlepass()
    task.default = True
    task.probe = CMD_BP_INFO
    return task


if __name__ == "__main__":
    import argparse
    ap = argparse.ArgumentParser(description="模因战令")
    ap.add_argument("-a", "--account", default="")
    ap.add_argument("-p", "--password", default="")
    ap.add_argument("--srv", default="")
    ap.add_argument("--channel", default="gjx")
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
    bp_run(r, log=print, dry=a.dry)
    try:
        bot.close()
    except Exception:
        pass
