#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Legacy CLI adapter for free point-gold via 23606/23607.

ExchangeWindow sends 23606 to read the panel, then 23607 with its free id.
The shared runtime checks price=0, at most three free uses, and fresh counts.
16638 is treasure lottery; historical lottery income is not point-gold proof.
Use --dry or --check for a preview. Existing account data is unchanged.
"""
import sys
import time

sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)

CMD_TOUCH = 23607       # ExchangeWindow: {id=1}, after a verified free panel.

ACCOUNTS = []


def do_gold_touch(r, log=print, dry=False):
    """Use the same free-only, independently verified runtime as the GUI."""
    from daily_rewards_runtime import run_point_gold
    result = run_point_gold(r, {"dry_run": dry}, log=log)
    summary = result.replies[0]
    return {"ok": result.ok, "done": result.done, "detail": result.detail,
            "tiers": [row for row in result.replies[1:] if row.get("confirmed")],
            "expectedCoin": summary["expectedCoin"],
            "gold_before": None, "gold_after": None,
            "gems_before": None, "gems_after": None}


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


def run_one(acc, pwd, ch, srv, log=print, dry=False):
    import task_feature as TF
    out = {"account": acc, "ok": False, "err": "", "name": "",
           "tiers": [], "gold": 0, "gems": 0}
    ol, pick = login(acc, pwd, ch, srv)
    if not pick:
        out["err"] = "登录失败"
        return out
    out["name"] = pick.get("name")
    bot = ol.connect(pick)
    try:
        r = TF.make_r(bot, lambda s: None)
        res = do_gold_touch(r, log, dry=dry)
        out.update(res)
        out["gold"] = res["expectedCoin"]
        out["ok"] = res["ok"]
        if not res["ok"]:
            out["err"] = res["detail"]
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
    dry = "--dry" in sys.argv or "--check" in sys.argv
    for a in sys.argv[1:]:
        if not a.startswith("--"):
            only = a
    print("=" * 88)
    print("每日點金：仅领取面板明确标价为零的次数")
    print("  规则：每日刷新 3 次（0:00 / 9:00 / 19:00），每次重置次数")
    print("=" * 88)
    results = []
    for i, (acc, pwd, ch, srv) in enumerate(ACCOUNTS, 1):
        if only and only not in acc:
            continue
        print(f"\n[{i}/{len(ACCOUNTS)}] {acc}")
        res = run_one(acc, pwd, ch, srv, dry=dry)
        results.append(res)
        if res.get("ok"):
            print(f"    ⇒ {res.get('name')}  点 {len(res.get('tiers') or [])} 档  "
                  f"面板预计金币 {(res.get('gold') or 0):,}（非资产差额）")
        else:
            print(f"    ❌ {res.get('err')}")
        time.sleep(0.4)
    print()
    print("=" * 88)
    print("★ 汇总")
    print("=" * 88)
    print(f"  {'账号':<24} {'角色':<11} {'次数':<6} {'面板预计金币':>14}")
    print("  " + "-" * 72)
    tg = tgm = 0
    for x in results:
        if not x.get("ok"):
            print(f"  {x['account']:<24} ❌{(x.get('err') or '')[:10]}")
            continue
        tg += x.get("gold") or 0
        tgm += x.get("gems") or 0
        print(f"  {x['account']:<24} {str(x.get('name') or '')[:10]:<11} "
              f"{len(x.get('tiers') or []):<6} {(x.get('gold') or 0):>14,} "
              "（非资产差额）")
    print()
    print(f"  面板预计金币合计 {tg:,}；未将面板收益当作已测资产差额")


if __name__ == "__main__":
    main()
