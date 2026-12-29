#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★★ 星神殿「升級」（= 星神抽卡/升阶）—— 协议 30200 抓包实测。

## ★★★★★ 抓包来源（MuMu 模拟器 tcpdump）

点星神殿「升級」按钮时抓到：
```
→ 发 cmd=30200 (0x75f8)  total=2  空 body      ★★ 就是这个
→ 发 cmd=20060            （战斗状态查询）
→ 发 cmd=11021            （伙伴列表）
→ 发 cmd=10926            （别的）
```

## ★ 真服验证
```
30200 (空 body) -> {'code': 1, 'msg': '', 'dun_id': 0}    ★★★ code=1 成功！
```

## 界面语义（结合截图）
```
星神殿 等级=237
楼层：4階 —— 5階 —— 6階（当前所在）
全夥伴屬性加成：攻擊/生命/攻率/生命/速度
★ 星魂 19/30  → 点「升級」后变 10/30  （消耗了 9 个）
[升級] 按钮
★ 「升級」打开的是「獲取預覽」（升星奖励预览）
```
⇒ **「升級」就是星神抽卡**（消耗星魂，给伙伴升星）

## 三个星神相关协议
| 协议 | hex | 用途 | 请求 | 响应 |
|---|---|---|---|---|
| **30200** | `0x75f8` | ★ **星神殿升級（抽卡）** | 空 body | `{code, msg, dun_id}` |
| 30904 | `0x78b8` | 星神殿查詢 | 空 body | `{partner_list:[{bid,star}]}` |
| 11021 | `0x2b0d` | 伙伴列表（升级后刷）| 空 body | 伙伴 id 列表 |
"""
import os
import struct
import sys
import time

if not getattr(sys, "frozen", False):
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)

CMD_STAR_UPGRADE = 30200    # ★ 星神殿升級（抽卡）
CMD_STAR_INFO = 30904       # 星神殿查詢
CMD_PARTNERS = 11021        # 伙伴列表


def _cli(r):
    return getattr(r, "cli", None)


def _drain(cli, cmd, secs=8.0):
    """收推送（协议 30200 的成功可能走推送）。"""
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


def star_upgrade(r, log=None, dry=False):
    """★★★ 星神殿「升級」（星神抽卡/升阶）。

    ## 实测
    ```
    30200 空 body -> {'code': 1, 'msg': '', 'dun_id': 0}   ★ 成功
    ```

    Returns:
        `{"ok":, "code":, "msg":, "dun_id":, "raw":}`
    """
    log = log or (lambda s: None)
    out = {"ok": False, "code": None, "msg": "", "dun_id": None,
           "raw": None}
    cli = _cli(r)
    if cli is None:
        out["msg"] = "无 cli"
        return out
    if dry:
        log("  (dry) 将发 30200")
        return out
    try:
        cli._send_raw(CMD_STAR_UPGRADE, b"")
    except Exception as e:
        out["msg"] = f"{type(e).__name__}: {e}"
        return out
    got = _drain(cli, CMD_STAR_UPGRADE)
    out["raw"] = got
    if isinstance(got, dict):
        out["code"] = got.get("code")
        out["msg"] = got.get("msg") or ""
        out["dun_id"] = got.get("dun_id")
        out["ok"] = got.get("code") in (1, 256)
    log(f"  30200 星神升級 -> {got}")
    return out


def star_info(r, log=None):
    """★ 星神殿查詢（30904）— 返回升星伙伴列表。"""
    log = log or (lambda s: None)
    out = {"ok": False, "partner_list": [], "raw": None}
    cli = _cli(r)
    if cli is None:
        return out
    try:
        cli._send_raw(CMD_STAR_INFO, b"")
    except Exception:
        return out
    got = _drain(cli, CMD_STAR_INFO)
    out["raw"] = got
    if isinstance(got, dict):
        out["ok"] = True
        out["partner_list"] = got.get("partner_list") or []
    log(f"  30904 星神殿 -> {len(out['partner_list'])} 个伙伴")
    return out


def run_star_god(r, log=None, max_rounds=1, dry=False):
    """★★★ 星神殿一条龙：查詢 → 升級（抽卡）。

    Returns:
        `{"upgrades": N, "codes": [...], "before": [...], "after": [...]}`
    """
    log = log or (lambda s: None)
    out = {"upgrades": 0, "codes": [], "before": [], "after": []}
    b = star_info(r, log=log)
    out["before"] = b.get("partner_list") or []
    log(f"  升級前：{len(out['before'])} 个伙伴")
    for i in range(max(1, int(max_rounds))):
        u = star_upgrade(r, log=log, dry=dry)
        out["codes"].append(u.get("code"))
        if u.get("ok"):
            out["upgrades"] += 1
        else:
            log(f"  第 {i+1} 次升级失败（{u.get('msg')}）⇒ 停")
            break
        time.sleep(1.2)
    a = star_info(r, log=log)
    out["after"] = a.get("partner_list") or []
    log(f"  升級后：{len(out['after'])} 个伙伴，成功 {out['upgrades']} 次")
    return out


def main():
    if len(sys.argv) < 3:
        print("用法: python star_god_upgrade.py <账号> <密码> [channel]")
        print()
        print(f"  {CMD_STAR_UPGRADE} (0x{CMD_STAR_UPGRADE:04x})"
              f" = 星神殿升級（星神抽卡），空 body")
        print(f"  {CMD_STAR_INFO} (0x{CMD_STAR_INFO:04x})"
              f" = 星神殿查詢，空 body")
        return
    from offline_login3 import OfflineLogin
    acc, pwd = sys.argv[1], sys.argv[2]
    ch = sys.argv[3] if len(sys.argv) > 3 else "gjx"
    ol = OfflineLogin(acc, pwd, log=lambda s: print("   " + str(s)),
                      channel=ch)
    roles = ol.fetch_roles()
    if not roles:
        print("  登录失败")
        return
    bot = ol.connect(max(roles, key=lambda x: x.get("lev") or 0))
    print(f"  进服 {bot.role.get('name')}")

    class _R:
        cli = None

    _R.cli = bot.cli
    res = run_star_god(_R, log=print, max_rounds=1)
    print()
    print(f"  ⇒ 成功升级 {res['upgrades']} 次，code={res['codes']}")
    try:
        bot.close()
    except Exception:
        pass


if __name__ == "__main__":
    main()


def _mk_starup():
    """星神殿「升級」（星神抽卡）任务。"""
    try:
        import task_registry as REG
        Task, TaskResult = REG.Task, REG.TaskResult
    except Exception:
        from task_registry import Task, TaskResult

    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("stargodup") or {}
        dry = bool(ps.get("dry_run", False))
        rounds = int(ps.get("rounds", 1) or 1)

        class _R:
            cli = getattr(bot, "cli", None)

        res = run_star_god(_R, log=log, max_rounds=rounds, dry=dry)
        n = res.get("upgrades", 0)
        return TaskResult(True, n,
                          f"星神升級 {n} 次（伙伴 {len(res.get('after') or [])} 个）",
                          idle=(n == 0))

    return Task("stargodup", "星神降臨（抽卡升級）", "活动", run,
                probe=CMD_STAR_UPGRADE,
                desc="★ 协议 30200（MuMu 抓包实测）：空 body，"
                     "{code:1} = 成功。星神殿「升級」按鈕 = 星神抽卡（消耗星魂）。"
                     "另 30904 = 星神殿查詢。",
                need_team=False, default=False)
