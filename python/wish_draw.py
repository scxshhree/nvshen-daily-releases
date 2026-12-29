#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""wish_draw"""
import os
import struct
import sys
import time

if not getattr(sys, "frozen", False):
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)

CMD_WISH_DRAW = 29702      # ★ 星神降臨（星願召喚）抽卡
CMD_WISH_RESULT = 29701    # 抽卡结果


def _cli(r):
    return getattr(r, "cli", None)


def _drain(cli, cmd, secs=8.0):
    got = None
    t0 = time.time()
    while time.time() - t0 < secs:
        try:
            for c, d in cli.pump(seconds=1.2):
                if c == cmd:
                    got = d
        except Exception:
            break
        if got is not None:
            break
    return got


def wish_draw(r, log=None, times=1, dry=True, use_type=1,
              allow_items=False, allow_diamonds=False, max_diamonds=0, stop=None):
    """One batch through the shared, budgeted GUI implementation."""
    out = run_wish(r, log, times, 1, dry, use_type, allow_items,
                   allow_diamonds, max_diamonds, stop)
    return dict(out, times=times, raw=out["replies"], result=out["results"])


def run_wish(r, log=None, times=1, rounds=1, dry=True, use_type=1,
             allow_items=False, allow_diamonds=False, max_diamonds=0, stop=None):
    """Compatibility API; draws counts actual draws, not successful batches."""
    from summon_runtime import run_summon
    result = run_summon(r, "wish", {
        "times": times, "rounds": rounds, "dry_run": dry, "use_type": use_type,
        "allow_items": allow_items, "allow_diamonds": allow_diamonds,
        "max_diamonds": max_diamonds}, log, stop)
    return {"ok": result.ok, "draws": result.done, "msg": result.detail,
            "replies": result.replies, "results": [
                row["reply"] for row in result.replies if row.get("cmd") == CMD_WISH_DRAW]}


def _mk_wish():
    """星神降臨（星願召喚）抽卡任务。"""
    try:
        import task_registry as REG
        Task, TaskResult = REG.Task, REG.TaskResult
    except Exception:
        from task_registry import Task, TaskResult

    def run(bot, ctx):
        log = ctx.get("log", print)
        from task_feature import make_r
        from summon_runtime import run_summon
        return run_summon(make_r(bot, log), "wish",
                          (ctx.get("params") or {}).get("wish"), log, ctx.get("stop"))

    return Task("wish", "模因祈願", "活动", run,
                probe=CMD_WISH_RESULT,
                desc="模因祈願；默认只读，抽取须明确开启消耗；"
                     "原生抽取回包、进度和背包共同确认。",
                need_team=False, default=False)


def main():
    if len(sys.argv) < 3:
        print("用法: python wish_draw.py <账号> <密码> [channel] [times]")
        print()
        print(f"  {CMD_WISH_DRAW} (0x{CMD_WISH_DRAW:04x})"
              f" = 星神降臨（星願召喚）抽卡，body = u32 次数")
        print(f"  {CMD_WISH_RESULT} (0x{CMD_WISH_RESULT:04x}) = 抽卡结果")
        return
    from offline_login3 import OfflineLogin
    acc, pwd = sys.argv[1], sys.argv[2]
    ch = sys.argv[3] if len(sys.argv) > 3 else "gjx"
    times = int(sys.argv[4]) if len(sys.argv) > 4 else 1
    ol = OfflineLogin(acc, pwd, log=lambda s: print("   " + str(s)),
                      channel=ch)
    roles = ol.fetch_roles()
    if not roles:
        print("  登录失败")
        return
    bot = ol.connect(max(roles, key=lambda x: x.get("lev") or 0))
    print(f"  进服 {bot.role.get('name')}")

    from task_feature import make_r
    res = run_wish(make_r(bot), log=print, times=times)
    print(f"  ⇒ 确认抽取 {res['draws']} 次；{res['msg']}")
    try:
        bot.close()
    except Exception:
        pass


if __name__ == "__main__":
    main()
