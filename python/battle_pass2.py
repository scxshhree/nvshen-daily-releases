#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""battle_pass2"""
import time


CMD_INFO = 29331         # {} -> {group_id, activity, junior_status, senior_status}
CMD_BUY_JUNIOR = 29332   # {group_id} -> 花钻石激活初级战令
CMD_CLAIM = 29333        # {group_id, reward_id} -> 领取

STATE_NOT_BOUGHT = 0
STATE_BOUGHT = 1

# reward_id 扫描上限（实测 440 活跃度只到 6；留余量）
MAX_REWARD_ID = 60


def _send(r, cmd, body=None, secs=9.0):
    try:
        return r.send(cmd, body or {}, secs=secs) or {}
    except Exception:
        return {}


def info(r):
    """读战令状态。"""
    d = _send(r, CMD_INFO, secs=9)
    if not d:
        return {}
    return d


def buy_junior(r, log=None, dry=False):
    """购买初级战令（钻石档）。

    Returns:
        {"ok", "msg", "group_id", "state"}
    """
    log = log or (lambda s: None)
    out = {"ok": False, "msg": "", "group_id": 0, "state": -1}
    d = info(r)
    if not d:
        out["msg"] = "29331 无回包"
        return out
    gid = int(d.get("group_id") or 0)
    state = int(d.get("junior_status") or 0)
    out["group_id"] = gid
    out["state"] = state
    act = int(d.get("activity") or 0)

    if gid == 0:
        out["msg"] = "group_id=0（战令未开启）"
        log("  · " + out["msg"])
        return out
    if state == STATE_BOUGHT:
        out["ok"] = True
        out["msg"] = f"初级战令已激活（group={gid} 活跃度={act}）"
        log("  ★ " + out["msg"])
        return out
    if dry:
        out["msg"] = f"[dry] 需购买初级战令 group={gid}"
        log("  " + out["msg"])
        return out

    rr = _send(r, CMD_BUY_JUNIOR, {"group_id": gid}, secs=10)
    code = (rr or {}).get("code")
    msg = str((rr or {}).get("msg") or "")
    if code == 1:
        out["ok"] = True
        out["state"] = STATE_BOUGHT
        out["msg"] = f"初级战令购买成功（group={gid}）"
        log("  ★★★ " + out["msg"])
        time.sleep(1.5)
    else:
        out["msg"] = f"购买失败：{msg[:24]}"
        log("  ✗ " + out["msg"])
    return out


def claim(r, log=None, max_id=None):
    """领取所有可领的战令奖励。

    Returns:
        {"ok", "got", "ids", "group_id", "activity"}
    """
    log = log or (lambda s: None)
    out = {"ok": False, "got": 0, "ids": [], "group_id": 0, "activity": 0}
    d = info(r)
    if not d:
        log("  ⛔ 29331 无回包")
        return out
    gid = int(d.get("group_id") or 0)
    act = int(d.get("activity") or 0)
    out["group_id"] = gid
    out["activity"] = act
    if gid == 0:
        log("  · group_id=0（战令未开启）")
        return out

    # reward_list 非空时优先用它（服务端只说哪些可领）
    rl = d.get("reward_list") or []
    ids = []
    if rl:
        for x in rl:
            if isinstance(x, dict):
                rid = int(x.get("reward_id") or x.get("id") or 0)
            else:
                rid = int(x or 0)
            if rid > 0:
                ids.append(rid)
        log(f"  reward_list 给了 {len(ids)} 个可领 id: {ids[:12]}")
    if not ids:
        # 扫一遍
        top = int(max_id or MAX_REWARD_ID)
        ids = list(range(1, top + 1))
        log(f"  reward_list 为空 ⇒ 扫 reward_id 1~{top}")

    for rid in ids:
        rr = _send(r, CMD_CLAIM, {"group_id": gid, "reward_id": rid}, secs=7)
        if (rr or {}).get("flag") == 1:
            out["got"] += 1
            out["ids"].append(rid)
            log(f"    ★ reward_id={rid} 领取成功")
        time.sleep(0.12)

    out["ok"] = out["got"] > 0
    log(f"  ⇒ 战令领取 {out['got']} 个（活跃度 {act}）")
    return out


def run_all(r, log=None, buy=True, dry=False):
    """★★★ 战令一条龙：买初级（如需）→ 领全部。

    Args:
        buy: False 则只领不买
        dry: True 只查状态

    Returns:
        {"ok", "bought", "claimed", "group_id", "activity",
         "junior_status", "senior_status", "msg"}
    """
    log = log or (lambda s: None)
    out = {"ok": False, "bought": False, "claimed": 0, "group_id": 0,
           "activity": 0, "junior_status": -1, "senior_status": -1,
           "msg": ""}

    d = info(r)
    if not d:
        out["msg"] = "29331 无回包"
        log("  ⛔ " + out["msg"])
        return out
    gid = int(d.get("group_id") or 0)
    act = int(d.get("activity") or 0)
    jr = int(d.get("junior_status") or 0)
    sr = int(d.get("senior_status") or 0)
    out.update({"group_id": gid, "activity": act,
                "junior_status": jr, "senior_status": sr})
    log(f"  29331 group={gid} 活跃度={act} 初级={jr} 高级={sr}")

    if gid == 0:
        out["msg"] = "战令未开启"
        log("  · " + out["msg"])
        return out

    # ① 买初级战令（钻石档）
    if buy and jr == STATE_NOT_BOUGHT:
        log("  初级战令未激活 ⇒ 花钻石购买")
        b = buy_junior(r, log=log, dry=dry)
        out["bought"] = bool(b.get("ok"))
        if not out["bought"]:
            log(f"  ⚠️ {b.get('msg')}")
    elif jr == STATE_BOUGHT:
        log("  初级战令已激活")
        out["bought"] = True

    # ② 领奖
    if not dry:
        c = claim(r, log=log)
        out["claimed"] = c.get("got") or 0

    # ③ 复查
    d2 = info(r)
    if d2:
        out["activity"] = int(d2.get("activity") or act)
        out["junior_status"] = int(d2.get("junior_status") or jr)
        out["senior_status"] = int(d2.get("senior_status") or sr)

    out["ok"] = (out["junior_status"] == STATE_BOUGHT
                 or out["claimed"] > 0)
    out["msg"] = (f"战令 活跃度{out['activity']} "
                  f"初级{'✓' if out['junior_status']==1 else '✗'} "
                  f"领取{out['claimed']}个")
    log("  ⇒ " + out["msg"])
    return out


if __name__ == "__main__":
    import sys
    import fast_runner as FR
    from offline_login3 import OfflineLogin
    import task_feature as TF
    FR.turbo(True, log=lambda s: None)
    ol = OfflineLogin("demo_user", "demo_user", log=lambda s: None,
                      channel="gjx")
    rs = ol.fetch_roles("ns_472")
    pick = None
    for x in rs:
        if str(x.get("srv_id")) == "ns_472":
            pick = x
            break
    bot = ol.connect(pick)
    r = TF.make_r(bot, lambda s: None)
    run_all(r, log=print)
    bot.close()
