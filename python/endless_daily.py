#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★★ 無盡試煉「每日自适应」框架 —— 自动抓当天开放的轮换类型。

## 用户要求（原话）
> 「无尽试炼每天都不一样的，你自己搞一个框架每天都抓抓或者咋的」

## 为什么需要框架
`無盡試煉`（`90018`）的类型**每天/每期由服务器轮换**：
```lua
-- endless_trail_event.lua
Endless_trailEvent.endless_type = {
  water = 1,      -- 水（冰海軍 camp=1）
  fire = 2,       -- 火（熔岩團 camp=2）
  wind = 3,       -- 風（暴風隊 camp=3）
  light_dark = 4, -- 神魔（登神者/異化魔 camp=4）
  old = 5,        -- ★老版（兼容值，只接受 code=1 但不进战斗）
}
```
`23900` 返回 `{type, select_type, next_type, next_time, ...}`：
- `select_type` = **当天该打的类型**（1~4）
- `type = 5` 常见（表示当前是老版兼容态）
- `next_type` + `next_time` = 下一期是什么、还有多久

## 权威依据（客户端原文）
- `endless_camp_panel.lua:202-213`：`select_type` 决定 `fun_form`
- `form_go_fight_panel.lua:1534-1552`：`fun_form` 决定 `23901.type`

## 框架做法
每天定时：
1. 逐号查 `23900`，记录 `{type, select_type, next_type, next_time, day_pass_round}`
2. 用 `endless_trail2.endless_fight`（已支持 select_type 自动适配 + 1~4 降级 + 换阵营）
3. 成功的号提交 `90018` + 领宝箱
4. 把当天快照存到 `endless_daily.json`（可查历史，看哪天开放了什么）
5. **失败的号记下来，下轮再试**（因为轮换有 `next_time`，可能几小时后换类型）

## 用法
```bash
# 后台常驻（每 30 分钟试一次，全成功就退出）
python endless_daily.py --watch

# 只跑一次
python endless_daily.py

# 看今天各号状态
python endless_daily.py --status

# 看历史快照
python endless_daily.py --history
```
"""
import json
import os
import sys
import time

sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)

HERE = os.path.dirname(os.path.abspath(__file__))
STATE = os.path.join(HERE, "endless_daily.json")
CHECK_SECS = 30 * 60

# ★ `endless_trail_event.lua` 的枚举（C 端原文）
TYPE_NAME = {1: "水(冰海軍)", 2: "火(熔岩團)", 3: "風(暴風隊)",
             4: "神魔(登神者/異化魔)", 5: "老版(兼容)"}

ACCOUNTS = []


def load_state():
    try:
        return json.load(open(STATE, encoding="utf-8"))
    except Exception:
        return {"snapshots": {}, "done": {}}


def save_state(st):
    try:
        json.dump(st, open(STATE, "w", encoding="utf-8"),
                  ensure_ascii=False, indent=1)
    except Exception:
        pass


def probe_one(acc, pwd, ch, srv, log=None, do_fight=False):
    """★ 查一个号的无尽状态（可选：直接打）。"""
    from offline_login3 import OfflineLogin
    import task_feature as TF
    log = log or (lambda s: None)
    out = {"account": acc, "ok": False, "err": "", "name": "",
           "type": None, "select_type": None, "next_type": None,
           "next_time": None, "day_pass": None, "current_round": None,
           "fight": None}
    ol = rs = None
    for i in range(5):
        try:
            ol = OfflineLogin(acc, pwd, log=lambda s: None, channel=ch)
            rs = ol.fetch_roles(srv)
            if rs:
                break
        except Exception:
            pass
        time.sleep(1.0)
    if not rs:
        out["err"] = "登录失败"
        return out
    pick = None
    for x in rs:
        if str(x.get("srv_id")) == srv:
            pick = x
            break
    pick = pick or max(rs, key=lambda x: x.get("lev") or 0)
    out["name"] = pick.get("name")
    bot = ol.connect(pick)
    try:
        r = TF.make_r(bot, lambda s: None)
        d = r.send(23900, {}, secs=10) or {}
        out["type"] = d.get("type")
        out["select_type"] = d.get("select_type")
        out["next_type"] = d.get("next_type")
        out["next_time"] = d.get("next_time")
        out["day_pass"] = d.get("day_pass_round")
        out["current_round"] = d.get("current_round")
        out["ok"] = True
        # ★ 打
        if do_fight:
            import endless_trail2 as ET2

            class _R:
                pass
            _R.cli = bot.cli
            _R._bot = bot
            res = ET2.endless_fight(_R, log=log, formation=1, want=5)
            out["fight"] = {"code": res.get("code"),
                            "msg": (res.get("msg") or "")[:40],
                            "used_type": res.get("used_type"),
                            "tried": res.get("tried")}
            # 成功后提交 + 领
            if res.get("code") in (1, 256):
                time.sleep(5)
                d2 = r.send(10400, {}, secs=10) or {}
                for q in (d2.get("quest_list") or []):
                    if (q.get("id") in TF.QUEST_ACT
                            and q.get("finish") == 1):
                        r.send(10406, {"id": q["id"]}, secs=8)
                act = TF._act_of_live(r)
                d0 = r.send(20300, {}, secs=8) or {}
                have = set(int(x["activity"]) for x in
                           (d0.get("activity_box") or [])
                           if isinstance(x, dict)
                           and x.get("activity") is not None)
                got = []
                for t in TF.ACT_TIERS:
                    if act >= t and t not in have:
                        rr = r.send(20301, {"activity": t}, secs=8)
                        if rr and (rr.get("code") in (1, 256)
                                   or rr.get("flag") == 1):
                            got.append(t)
                out["chests"] = got
                out["act"] = TF._act_of_live(r)
    except Exception as e:
        out["err"] = f"{type(e).__name__}: {str(e)[:50]}"
    finally:
        try:
            bot.close()
        except Exception:
            pass
    return out


def run_once(log=print, do_fight=True):
    st = load_state()
    today = time.strftime("%Y-%m-%d")
    snap = st.setdefault("snapshots", {}).setdefault(today, {})
    done = st.setdefault("done", {}).setdefault(today, {})
    log("=" * 92)
    log(f"★ 無盡試煉 每日自适应 · {today} · "
        f"{time.strftime('%H:%M:%S')}")
    log("=" * 92)
    log(f"  {'账号':<24} {'角色':<11} {'type':<6} {'select':<7} "
        f"{'next':<5} {'通关':<5} 结果")
    log("  " + "-" * 88)
    newly = []
    for acc, pwd, ch, srv in ACCOUNTS:
        already = done.get(acc)
        if already and not do_fight:
            log(f"  {acc:<24} {'':<11} {'':<6} {'':<7} {'':<5} {'':<5} "
                f"✅ 今日已完成")
            continue
        try:
            res = probe_one(acc, pwd, ch, srv, log=log,
                            do_fight=(do_fight and not already))
        except Exception as e:
            res = {"account": acc, "ok": False,
                   "err": f"{type(e).__name__}"}
        snap[acc] = {k: res.get(k) for k in
                     ("type", "select_type", "next_type", "next_time",
                      "day_pass", "current_round", "name", "err")}
        f = res.get("fight") or {}
        tag = ""
        if f.get("code") in (1, 256):
            tag = f"★ 打成功 type={f.get('used_type')}"
            done[acc] = time.strftime("%H:%M:%S")
            newly.append(acc)
        elif f:
            tag = f"✗ {f.get('msg') or f.get('code')}"
        elif res.get("err"):
            tag = f"❌ {res.get('err')}"
        elif already:
            tag = "（今日已成功过）"
        log(f"  {acc:<24} {str(res.get('name') or '')[:10]:<11} "
            f"{str(res.get('type')):<6} {str(res.get('select_type')):<7} "
            f"{str(res.get('next_type')):<5} "
            f"{str(res.get('day_pass')):<5} {tag}")
        time.sleep(0.4)
    left = [a[0] for a in ACCOUNTS if not done.get(a[0])]
    log()
    log(f"  ⇒ 今日完成 {len(done)}/{len(ACCOUNTS)}，剩 {len(left)}")
    if newly:
        log(f"  ★ 本次新成功: {newly}")
    # ★ 打印当天各号的类型分布
    types = {}
    for a, v in snap.items():
        t = v.get("select_type")
        types.setdefault(t, []).append(a)
    log()
    log("  ★ 今日 select_type 分布:")
    for t, accs in sorted(types.items(), key=lambda x: str(x[0])):
        log(f"     type={t} {TYPE_NAME.get(t, '?')} × {len(accs)} 号")
    if left:
        nt = None
        for v in snap.values():
            if v.get("next_type") is not None:
                nt = v
                break
        if nt:
            remain = (nt.get("next_time") or 0)
            log(f"  ⇒ 下期 next_type={nt.get('next_type')} "
                f"{TYPE_NAME.get(nt.get('next_type'), '?')}，"
                f"倒计时 {remain}s（{remain/3600:.1f}h）")
    save_state(st)
    return len(left)


def show_status():
    st = load_state()
    today = time.strftime("%Y-%m-%d")
    snap = (st.get("snapshots") or {}).get(today) or {}
    done = (st.get("done") or {}).get(today) or {}
    print("=" * 76)
    print(f"★ 無盡試煉 今日状态 ({today})")
    print("=" * 76)
    if not snap:
        print("  今日还没跑过。运行 `python endless_daily.py`")
        return
    print(f"  {'账号':<24} {'角色':<11} {'type':<6} {'select':<7} "
          f"{'next':<5} 完成")
    print("  " + "-" * 70)
    for acc, v in snap.items():
        print(f"  {acc:<24} {str(v.get('name') or '')[:10]:<11} "
              f"{str(v.get('type')):<6} {str(v.get('select_type')):<7} "
              f"{str(v.get('next_type')):<5} "
              f"{'✅ ' + done[acc] if acc in done else '—'}")
    print()
    print(f"  ⇒ 完成 {len(done)}/{len(snap)}")


def show_history():
    st = load_state()
    snaps = st.get("snapshots") or {}
    if not snaps:
        print("  还没有历史快照")
        return
    print("=" * 76)
    print("★ 無盡試煉 历史快照（每天的类型）")
    print("=" * 76)
    print(f"  {'日期':<12} {'select_type 分布':<40} 完成")
    print("  " + "-" * 70)
    for day in sorted(snaps):
        v = snaps[day]
        types = {}
        for a, d in v.items():
            t = d.get("select_type")
            types.setdefault(t, 0)
            types[t] += 1
        ts = " / ".join(f"type{t}×{n}" for t, n in
                        sorted(types.items(), key=lambda x: str(x[0])))
        dn = len((st.get("done") or {}).get(day) or {})
        print(f"  {day:<12} {ts:<40} {dn}/{len(v)}")


def main():
    if "--status" in sys.argv:
        show_status()
        return
    if "--history" in sys.argv:
        show_history()
        return
    watch = "--watch" in sys.argv
    if not watch:
        run_once()
        return
    secs = CHECK_SECS
    for i, a in enumerate(sys.argv):
        if a == "--secs" and i + 1 < len(sys.argv):
            secs = int(sys.argv[i + 1])
    print(f"★ 無盡試煉 每日自适应守护启动（每 {secs//60} 分钟试一次）")
    print("  自动适配当天轮换类型（water/fire/wind/light_dark）")
    print("  Ctrl+C 退出")
    print()
    while True:
        try:
            left = run_once()
            if left == 0:
                print("\n★★★ 今日全部完成，守护退出。")
                break
        except KeyboardInterrupt:
            print("\n  已退出")
            break
        except Exception as e:
            print(f"  本轮异常 {type(e).__name__}: {e}")
        time.sleep(secs)


if __name__ == "__main__":
    main()
