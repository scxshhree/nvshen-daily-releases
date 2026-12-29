#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""multi_run"""
import json
import os
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")
except Exception:
    pass

RESULT_FILE = os.path.join(HERE, "multi_result.json")
PWD_FILE = os.path.join(HERE, "account_list.json")


def load_pw():
    """★ 读密码（扁平 dict `{账号: 密码}`）。"""
    out = {}
    try:
        d = json.load(open(PWD_FILE, encoding="utf-8"))
        if isinstance(d, dict):
            for k, v in d.items():
                if isinstance(v, str):
                    out[k] = v
                elif isinstance(v, dict) and v.get("account"):
                    out[v["account"]] = v.get("password") or v.get("pwd")
    except Exception:
        pass
    # 兜底：账号库自带密码
    if not out:
        try:
            import account_dialog as AD
            for a in AD.load_accounts():
                if a.get("password"):
                    out[a["account"]] = a["password"]
        except Exception:
            pass
    return out


def load_accounts():
    """★ 取启用账号列表。"""
    try:
        import account_dialog as AD
        return [a for a in AD.load_accounts() if a.get("enabled", True)]
    except Exception:
        pw = load_pw()
        return [{"account": k, "password": v, "enabled": True}
                for k, v in pw.items()]


def load_result():
    try:
        d = json.load(open(RESULT_FILE, encoding="utf-8"))
        return d if isinstance(d, dict) else {}
    except Exception:
        return {}


def save_result(d):
    json.dump(d, open(RESULT_FILE, "w", encoding="utf-8"),
              ensure_ascii=False, indent=1)


def run_one(uid, pwd, cfg=None, log=None):
    """★ 跑一个号：活跃度一条龙 + 盛典。

    Returns:
        `{ok, name, lev, act_before, act_after, have, claim, festival,
          err}`
    """
    cfg = cfg or {}
    log = log or (lambda s: None)
    dry = bool(cfg.get("dry", False))
    out = {"acc": uid, "ok": False, "act_before": None, "act_after": None,
           "have": [], "claim": 0, "festival": None, "err": ""}
    try:
        from offline_login3 import OfflineLogin
        import task_runner as TR
        import task_config as TC
        import task_feature as TF
        import festival as F
    except Exception as e:
        out["err"] = f"import:{type(e).__name__}:{e}"
        return out

    bot = None
    try:
        ol = OfflineLogin(uid, pwd, log=lambda s: None)
        roles = ol.fetch_roles()
        if not roles:
            out["err"] = "登录失败"
            return out
        bot = ol.connect(max(roles, key=lambda x: x.get("lev") or 0))
        role = bot.role or {}
        out["name"] = role.get("name")
        out["lev"] = role.get("lev")
        out["srv"] = role.get("srv_id")
        log(f"  角色={role.get('name')} lev={role.get('lev')}")

        r = TF.make_r(bot, lambda s: None)
        act0 = TF._act_of_live(r)
        out["act_before"] = act0
        log(f"  活跃度(开始) = {act0}")

        # ---- ① 活跃度一条龙 ----
        all_tasks = TR.build_tasks()
        p = TC.load_params()
        p["actchain"] = {"do_gameplay": True, "dry_run": dry}
        runner = TR.Runner(bot, log=log, params=p)
        t = all_tasks.get("actchain")
        if t:
            try:
                rr = runner.run_task(t)
                log(f"    [actchain] {rr.status_text}  "
                    f"{str(rr.detail)[:80]}")
                out["claim"] = getattr(rr, "count", 0) or 0
            except Exception as e:
                log(f"    [actchain] 异常 {type(e).__name__}: {e}")
                out["err"] = f"actchain:{type(e).__name__}"

        # ---- ② 盛典活動 ----
        t2 = all_tasks.get("festival")
        if t2:
            try:
                p2 = TC.load_params()
                p2["festival"] = {"show_diamond": False, "max_claim": 60,
                                  "dry_run": dry}
                runner2 = TR.Runner(bot, log=log, params=p2)
                rr2 = runner2.run_task(t2)
                log(f"    [festival] {rr2.status_text}  "
                    f"{str(rr2.detail)[:80]}")
                out["festival"] = rr2.status_text
            except Exception as e:
                log(f"    [festival] 异常 {type(e).__name__}: {e}")

        # ---- ③ 复查 ----
        act1 = TF._act_of_live(r)
        out["act_after"] = act1
        d0 = r.send(20300, {}, secs=7) or {}
        have = set()
        for x in (d0.get("activity_box") or []):
            if isinstance(x, dict) and x.get("activity") is not None:
                have.add(int(x["activity"]))
        out["have"] = sorted(have)
        nxt = next((x for x in TF.ACT_TIERS if act1 < x), None)
        out["next_tier"] = nxt
        log(f"  活跃度 {act0} -> {act1}  已领档={sorted(have)}  "
            f"下一档={nxt}")
        out["ok"] = True
    except Exception as e:
        out["err"] = f"{type(e).__name__}:{str(e)[:80]}"
        log(f"  ❌ {out['err']}")
    finally:
        try:
            if bot:
                bot.close()
        except Exception:
            pass
    return out


def run_all(cfg=None, log=None):
    """★ 逐个跑所有启用账号（串行 + 限流间隔）。

    Args:
        cfg: `{gap, dry, only, resume}` —— gap = 每号之间的等待秒数
    """
    cfg = cfg or {}
    log = log or print
    gap = float(cfg.get("gap", 35))
    only = cfg.get("only")
    resume = bool(cfg.get("resume", False))

    accs = load_accounts()
    pw = load_pw()
    # ★★★ 合并语义修正（真服踩坑）：
    #   `--one` 原来直接 `res = {}` ⇒ **把之前 11 个号的结果覆盖掉**。
    #   现在：`--one` / `--run` **都先读旧结果合并**，只更新本次跑的号。
    old = load_result()
    res = dict(old)
    if resume:
        pass                     # resume 语义不变（跳过已成功的）

    _mode = ("单个 " + str(only)) if only else "全部"
    log(f"★ 多账号逐个完善（{_mode}）：{len(accs)} 个启用账号，"
        f"间隔 {gap:.0f}s，{'dry' if cfg.get('dry') else '实跑'}")

    for i, a in enumerate(accs, 1):
        uid = a.get("account")
        if only and uid != only:
            continue
        log("")
        log("=" * 74)
        log(f"[{i}/{len(accs)}] {uid}")
        log("=" * 74)
        pwd = pw.get(uid) or a.get("password")
        if not pwd:
            log("  ⚠️ 无密码，跳过")
            res[uid] = {"acc": uid, "ok": False, "err": "无密码"}
            save_result(res)
            continue
        # ★ 断点续跑：已成功的跳过
        if resume and (res.get(uid) or {}).get("ok"):
            log("  （上次已成功，跳过）")
            continue
        out = run_one(uid, pwd, cfg, log=log)
        res[uid] = out
        save_result(res)
        if i < len(accs):
            log(f"  ⏳ 等 {gap:.0f}s（SDK 限流）...")
            time.sleep(gap)

    # 汇总
    log("")
    log("=" * 74)
    log("★ 汇总")
    log("=" * 74)
    log("  %-14s %-10s %-5s %-8s %-10s %s" % (
        "账号", "角色", "lev", "活跃", "已领档", "状态"))
    log("  " + "-" * 70)
    n_ok = 0
    for uid, x in sorted(res.items()):
        if x.get("ok"):
            n_ok += 1
            log("  %-14s %-10s %-5s %-8s %-10s %s" % (
                uid, (x.get("name") or "")[:8], x.get("lev"),
                f"{x.get('act_before')}->{x.get('act_after')}",
                str(x.get("have")), "✅"))
        else:
            log("  %-14s %-10s %-5s %-8s %-10s ⚠️ %s" % (
                uid, (x.get("name") or "")[:8], x.get("lev") or "-",
                "-", "-", (x.get("err") or "")[:30]))
    log("")
    log(f"  成功 {n_ok}/{len(res)} 个")
    return res


def main():
    args = sys.argv[1:]
    cfg = {"gap": 35, "dry": "--dry" in args}
    if "--run" in args or "--dry" in args:
        run_all(cfg)
    elif "--one" in args:
        i = args.index("--one")
        uid = args[i + 1] if i + 1 < len(args) else None
        if not uid:
            print("用法: --one <账号>")
            return
        cfg["only"] = uid
        run_all(cfg)
    elif "--resume" in args:
        cfg["resume"] = True
        run_all(cfg)
    elif "--report" in args:
        d = load_result()
        if not d:
            print("（没有结果文件）")
            return
        for uid, x in sorted(d.items()):
            st = "✅" if x.get("ok") else f"⚠️ {x.get('err')}"
            print(f"  {uid:<14} {x.get('name') or '':<10} "
                  f"lev={x.get('lev') or '-':<5} "
                  f"活跃={x.get('act_before')}->{x.get('act_after')}  {st}")
    else:
        print(__doc__)


if __name__ == "__main__":
    main()
