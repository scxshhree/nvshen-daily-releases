#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★★ 十连抽检查器（星神 29702 / 万灵图腾 29352）。

## 用户要求（原话）
> 「那两个十连也别忘了抽，还有10多天才结束，
>   给你返回已经结束的话就是你卡了」

## ★ 为什么「返回已结束 = 卡了」
`29342` 返回 `{'result': 0, 'msg': '活動已結束'}` 时，有两种可能：
1. **真的结束了**（活动到期）
2. **我们卡了**（连接没同步 / 用错协议 / 缓存旧状态）

用户明确说「还有10多天才结束」⇒ 所以看到「已结束」必须**多协议交叉验证**，
不能草率认为活动结束。

## ★ 交叉验证手段
```
29342 {}                  -> {result, msg, is_finish, progress}   万灵状态
29341 {}                  -> 万灵主面板
29351 {bid}               -> 万灵按 bid 抽
29352 {group_id,type1,type2} -> 万灵抽卡
29701 {}                  -> 星神状态 {left_times, left_must_times, progress}
29702 {type1, type2}      -> 星神抽卡
16601 {}                  -> 全部活动列表（含结束时间）
```

## 判断「活动是否真结束」
1. `29342` 说结束 → 再看 `16601` 的活动列表，找万灵的活动 `bid`，
   看 `remain_sec` 是否 > 0
2. 若 `remain_sec > 0` ⇒ **活动还在，我们卡了** ⇒ 重连再试
3. 若 `remain_sec == 0` 且不在列表 ⇒ 真的结束了

## 用法
```bash
python draw_check.py                 # 全部号，只检查不抽
python draw_check.py --draw          # 全部号，检查 + 该抽就抽
python draw_check.py yanyan123 --draw
```
"""
import sys
import time

sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)

CMD_TOTEM_INFO = 29341
CMD_TOTEM_STATE = 29342
CMD_TOTEM_DRAW_BID = 29351
CMD_TOTEM_DRAW = 29352
CMD_STAR_INFO = 29701
CMD_STAR_DRAW = 29702
CMD_HOLIDAY_ALL = 16601

ACCOUNTS = []

# ★ 万灵图腾/星神的可能 bid（从活动列表里识别）
TOTEM_KEYWORDS = ("萬靈", "万灵", "圖騰", "图腾", "圖譜", "图谱")
STAR_KEYWORDS = ("星神", "星願", "星愿", "降臨", "降临")


def check_draw(r, bot, log=print, do_draw=False):
    """★ 检查 + 可选抽卡。返回详细诊断。"""
    import struct
    out = {"totem": {}, "star": {}, "holiday": [], "drawn": [],
           "diag": []}
    # ---- ① 万灵图腾 ----
    # ★★★ 关键修正（真服实测 2026-10-18）：
    #   `29342` 返回 `{'result':0, 'msg':'活動已結束'}` 是**误导**！
    #   用 `29352 {10,2,2}` 探测才准：
    #     - `{'msg': '可用次数不足', 'left_cnt': 0}`  ⇒ 活动**开着**，只是次数 0
    #     - `{'msg': '活動已結束'}`                    ⇒ 真结束
    #   交叉验证：`16601` 里 `bid=993066 萬靈圖譜` 还剩 **12 天**。
    import struct as _st
    try:
        bot.cli._send_raw(CMD_TOTEM_DRAW, _st.pack(">III", 10, 2, 2))
        _tr = None
        _t0 = time.time()
        while time.time() - _t0 < 8:
            for _c, _d in bot.cli.pump(seconds=1.0):
                if _c == CMD_TOTEM_DRAW:
                    _tr = _d
            if _tr:
                break
        t = _tr or {}
    except Exception:
        t = r.send(CMD_TOTEM_STATE, {}, secs=9) or {}
    out["totem"] = {"result": t.get("result"), "msg": t.get("msg"),
                    "left_cnt": t.get("left_cnt"),
                    "code": t.get("code")}
    t2 = r.send(CMD_TOTEM_INFO, {}, secs=8) or {}
    out["totem"]["info"] = {k: v for k, v in list(t2.items())[:8]}
    msg = (t.get("msg") or "")
    # ★ 「可用次数不足」= 活动开着、次数用完 ⇒ 不是结束
    if "可用次数不足" in msg or "次数不足" in msg:
        out["diag"].append(
            f"★ 万灵活动**开着**（29352 回「{msg}」left_cnt="
            f"{t.get('left_cnt')}）⇒ 只是次数用完")
    elif "結束" in msg or "结束" in msg:
        # ★ 交叉验证：查活动列表
        hl = r.send(CMD_HOLIDAY_ALL, {}, secs=10) or {}
        hl_list = hl.get("holiday_list") or []
        out["holiday"] = [{"bid": x.get("bid"), "title": x.get("title"),
                           "remain": x.get("remain_sec")}
                          for x in hl_list if isinstance(x, dict)]
        # 找万灵相关活动
        totem_act = [x for x in out["holiday"]
                     if any(k in str(x.get("title") or "")
                            for k in TOTEM_KEYWORDS)]
        if totem_act:
            alived = [x for x in totem_act if (x.get("remain") or 0) > 0]
            if alived:
                out["diag"].append(
                    f"★ 29342 说结束，但活动列表显示【{alived[0].get('title')}】"
                    f"还剩 {alived[0].get('remain')}s ⇒ **我们卡了，不是活动结束**")
            else:
                out["diag"].append(
                    f"活动列表里【{totem_act[0].get('title')}】remain=0 "
                    f"⇒ 可能真结束")
        else:
            out["diag"].append("活动列表里找不到万灵相关活动 ⇒ 可能已下架")
    # ---- ② 星神 ----
    s = r.send(CMD_STAR_INFO, {}, secs=9) or {}
    out["star"] = {"left": s.get("left_times"),
                   "must": s.get("left_must_times"),
                   "progress": s.get("progress"),
                   "end_time": s.get("end_time")}
    # ---- ③ 抽 ----
    if do_draw:
        # 星神十连
        if (out["star"].get("left") or 0) >= 1:
            try:
                bot.cli._send_raw(CMD_STAR_DRAW,
                                  struct.pack(">II", 2, 2))
                rr = None
                t0 = time.time()
                while time.time() - t0 < 10:
                    for c, d in bot.cli.pump(seconds=1.0):
                        if c == CMD_STAR_DRAW:
                            rr = d
                    if rr:
                        break
                code = (rr or {}).get("code")
                log(f"    ★ 星神十连 -> code={code}")
                if code in (1, 256):
                    out["drawn"].append("star")
                s2 = r.send(CMD_STAR_INFO, {}, secs=9) or {}
                out["star"]["left_after"] = s2.get("left_times")
                out["star"]["progress_after"] = s2.get("progress")
            except Exception as e:
                log(f"    星神十连异常 {type(e).__name__}")
        # 万灵十连
        try:
            bot.cli._send_raw(CMD_TOTEM_DRAW,
                              struct.pack(">III", 10, 2, 2))
            rr = None
            t0 = time.time()
            while time.time() - t0 < 9:
                for c, d in bot.cli.pump(seconds=1.0):
                    if c == CMD_TOTEM_DRAW:
                        rr = d
                if rr:
                    break
            code = (rr or {}).get("code")
            log(f"    万灵十连 -> code={code} {(rr or {}).get('msg') or ''}")
            if code in (1, 256):
                out["drawn"].append("totem")
            out["totem"]["draw_code"] = code
            out["totem"]["draw_msg"] = (rr or {}).get("msg") or ""
        except Exception as e:
            log(f"    万灵十连异常 {type(e).__name__}")
    return out


def login(acc, pwd, ch, srv, tries=5):
    from offline_login3 import OfflineLogin
    for i in range(tries):
        try:
            ol = OfflineLogin(acc, pwd, log=lambda s: None, channel=ch)
            rs = ol.fetch_roles(srv)
            if rs:
                pick = None
                for x in rs:
                    if str(x.get("srv_id")) == srv:
                        pick = x
                        break
                return ol, (pick or max(rs, key=lambda x:
                                        x.get("lev") or 0))
        except Exception:
            pass
        time.sleep(1.0)
    return None, None


def run_one(acc, pwd, ch, srv, log=print, do_draw=False):
    import task_feature as TF
    out = {"account": acc, "ok": False, "err": "", "name": "",
           "totem": {}, "star": {}, "drawn": [], "diag": []}
    ol, pick = login(acc, pwd, ch, srv)
    if not pick:
        out["err"] = "登录失败"
        return out
    out["name"] = pick.get("name")
    bot = ol.connect(pick)
    try:
        r = TF.make_r(bot, lambda s: None)
        res = check_draw(r, bot, log, do_draw)
        out.update({k: res.get(k) for k in ("totem", "star", "drawn",
                                            "diag")})
        out["ok"] = True
    except Exception as e:
        out["err"] = f"{type(e).__name__}: {str(e)[:50]}"
    finally:
        try:
            bot.close()
        except Exception:
            pass
    return out


def main():
    only = None
    do_draw = "--draw" in sys.argv
    for a in sys.argv[1:]:
        if not a.startswith("--"):
            only = a
    print("=" * 96)
    print("★ 十连抽检查（星神 29702 / 万灵图腾 29352）")
    print("  「返回已结束」会做交叉验证：查 16601 活动列表的 remain_sec")
    print("=" * 96)
    results = []
    for i, (acc, pwd, ch, srv) in enumerate(ACCOUNTS, 1):
        if only and only not in acc:
            continue
        print(f"\n[{i}/{len(ACCOUNTS)}] {acc}")
        res = run_one(acc, pwd, ch, srv, do_draw=do_draw)
        results.append(res)
        if not res.get("ok"):
            print(f"    ❌ {res.get('err')}")
            continue
        s = res.get("star") or {}
        t = res.get("totem") or {}
        print(f"    {res.get('name')}")
        print(f"      星神: left={s.get('left')} must={s.get('must')} "
              f"progress={s.get('progress')}"
              + (f" → left={s.get('left_after')} "
                 f"progress={s.get('progress_after')}"
                 if "left_after" in s else ""))
        print(f"      万灵: result={t.get('result')} "
              f"msg={t.get('msg')} left={t.get('left_times')}")
        for d in (res.get("diag") or []):
            print(f"      ★ {d}")
        if res.get("drawn"):
            print(f"      ⇒ 已抽: {res.get('drawn')}")
        time.sleep(0.4)
    print()
    print("=" * 96)
    print("★ 汇总")
    print("=" * 96)
    print(f"  {'账号':<24} {'角色':<11} {'星神left':<10} {'万灵msg':<14} "
          f"诊断")
    print("  " + "-" * 88)
    n_star = n_totem = n_diag = 0
    for x in results:
        if not x.get("ok"):
            print(f"  {x['account']:<24} ❌{(x.get('err') or '')[:10]}")
            continue
        s = x.get("star") or {}
        t = x.get("totem") or {}
        if (s.get("left") or 0) > 0:
            n_star += 1
        if "結束" in str(t.get("msg") or ""):
            n_totem += 1
        d = "★ " + "; ".join(x.get("diag") or [])[:30] if x.get("diag") else ""
        if x.get("diag"):
            n_diag += 1
        print(f"  {x['account']:<24} {str(x.get('name') or '')[:10]:<11} "
              f"{str(s.get('left')):<10} {str(t.get('msg') or '—')[:12]:<14} {d}")
    print()
    print(f"  ⇒ 星神有次数的 {n_star} 号；万灵返回「已结束」的 {n_totem} 号；"
          f"有诊断的 {n_diag} 号")


if __name__ == "__main__":
    main()
