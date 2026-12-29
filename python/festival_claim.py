#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""festival_claim"""
import sys
import time

sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)

CMD_LIST = 24810        # 任务列表
CMD_DETAIL = 24811      # 单条详情
CMD_CLAIM = 24812       # ★ 领取
CMD_LIST2 = 24813
CMD_CLAIM2 = 24814
CMD_LIST3 = 24815

ACCOUNTS = []


def claim_all(r, log=print):
    """★ 领完所有可领的盛典任务。返回 {claimed, failed, gems_before, gems_after}。"""
    out = {"claimed": [], "failed": [], "gems_before": None,
           "gems_after": None}
    try:
        a = r.assets(refresh=True) or {}
        out["gems_before"] = a.get("gold")
    except Exception:
        pass
    # 三组列表都试（24810 / 24813 / 24815）
    for list_cmd, claim_cmd, tag in ((CMD_LIST, CMD_CLAIM, "①"),
                                     (CMD_LIST2, CMD_CLAIM2, "②"),
                                     (CMD_LIST3, CMD_CLAIM2, "③")):
        try:
            d = r.send(list_cmd, {}, secs=10) or {}
        except Exception:
            continue
        ql = d.get("quest_list") or []
        if not ql:
            continue
        todo = [q.get("id") for q in ql
                if isinstance(q, dict) and q.get("finish") == 1]
        if not todo:
            continue
        log(f"    {tag} {list_cmd}: {len(ql)} 条，可领 {len(todo)}")
        for qid in todo:
            try:
                rr = r.send(claim_cmd, {"id": qid}, secs=9)
            except Exception as e:
                out["failed"].append(f"{qid}:{type(e).__name__}")
                continue
            if rr and rr.get("code") in (1, 256):
                out["claimed"].append(qid)
            else:
                out["failed"].append(f"{qid}:{str(rr)[:30]}")
            time.sleep(0.6)
    try:
        a = r.assets(refresh=True) or {}
        out["gems_after"] = a.get("gold")
    except Exception:
        pass
    return out


def run_one(acc, pwd, ch, srv, log=print):
    from offline_login3 import OfflineLogin
    import task_feature as TF
    out = {"account": acc, "ok": False, "err": "", "name": "",
           "claimed": [], "failed": [], "gems": None}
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
        res = claim_all(r, log)
        out.update(res)
        out["ok"] = True
        gb, ga = res.get("gems_before"), res.get("gems_after")
        if gb is not None and ga is not None:
            out["gems"] = ga - gb
    except Exception as e:
        out["err"] = f"{type(e).__name__}: {str(e)[:50]}"
    finally:
        try:
            bot.close()
        except Exception:
            pass
    return out


def main():
    only = sys.argv[1] if len(sys.argv) > 1 else None
    print("=" * 96)
    print("★ 盛典活躍挑戰领奖（24810 查 / 24812 领）")
    print("=" * 96)
    results = []
    for i, (acc, pwd, ch, srv) in enumerate(ACCOUNTS, 1):
        if only and only not in acc:
            continue
        print(f"\n[{i}/{len(ACCOUNTS)}] {acc}")
        res = run_one(acc, pwd, ch, srv)
        results.append(res)
        if res.get("ok"):
            print(f"    ⇒ {res.get('name')}  领 {len(res.get('claimed') or [])} 条  "
                  f"钻 {res.get('gems') or 0:+d}")
        else:
            print(f"    ❌ {res.get('err')}")
        time.sleep(0.5)
    print()
    print("=" * 96)
    print("★ 汇总")
    print("=" * 96)
    print(f"  {'账号':<24} {'角色':<11} {'领取':<8} {'钻石'}")
    print("  " + "-" * 60)
    tot = 0
    for x in results:
        if not x.get("ok"):
            print(f"  {x['account']:<24} ❌{(x.get('err') or '')[:10]}")
            continue
        n = len(x.get("claimed") or [])
        tot += n
        print(f"  {x['account']:<24} {str(x.get('name') or '')[:10]:<11} "
              f"{n} 条    {x.get('gems') or 0:+d}")
    print()
    print(f"  ⇒ 共领到 {tot} 条盛典任务奖励")


if __name__ == "__main__":
    main()
