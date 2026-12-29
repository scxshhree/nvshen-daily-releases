#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""totem_stargod"""
import os
import sys
import time

if not getattr(sys, "frozen", False):
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)

# ★ 抓包实测的协议号
CMD_TOTEM_DRAW = 29352      # 万灵图谱（图腾）抽卡
CMD_STAR_GOD = 30904        # 星神殿（伙伴列表）
# ★★★ 2026-10-19 真服破解（之前用 30904 只查不升）
#
#   ## 星神降临完整协议（`stargod_controller.lua:20-24`）
#   ```lua
#   30900 {}                    -- 信息查询 -> {star_god_level, star_zf_level, unget_item_cnt}
#   30901 {}                    -- 开窗自动领取 -> {result, msg, item_id, num}
#   30902 {}                    -- ★ 升级「星神」（空 body）-> {result, msg, star_god_level}
#   30903 {item_id, item_num}   -- ★ 升级「星阵」-> {result, msg, star_zf_level}
#   30904 {}                    -- 伙伴列表 -> {partner_list:[{bid,star}]}
#   ```
#
#   ## 两个升级分工（实测错误回包确认）
#   | 命令 | 升级对象 | 需要材料 |
#   |---|---|---|
#   | `30902 {}` | **星神** star_god_level | `206100100 輝光星石` |
#   | `30903 {id,num}` | **星阵** star_zf_level | `206100101 星神祝福` |
#
#   实测：
#     `30902 {}` -> {'result':0,'msg':'物品[輝光星石]不足'}
#     `30903 {206100100,10}` -> {'result':0,'msg':'物品[星神祝福]不足'}
#   ⇒ 两个材料完全不同，之前用 30903+輝光星石 所以永远失败。
#
#   ## 升级材料需求（`star_god_temple_data.lua` data_star_god_upgrade）
#   共 10 组 × 50 级 = 501 条，全部只要 `206100100 輝光星石`：
#     Lv   0- 50  组1  需 10~15 个
#     Lv  51-100  组2  需 15~20 个
#     Lv 101-150  组3  需 20~25 个
#     Lv 151-200  组4  需 25~30 个
#     Lv 201-250  组5  需 30~35 个
#     Lv 251-300  组6  需 35~40 个
#     Lv 301-350  组7  需 40~45 个
#     Lv 351-400  组8  需 45~50 个
#     Lv 401-450  组9  需 50~55 个
#     Lv 451-500  组10 需 55~60 个
CMD_STARGOD_INFO = 30900
CMD_STARGOD_CLAIM = 30901
CMD_STARGOD_UP = 30902       # ★ 升级星神（空 body）
CMD_STARGOD_ZF_UP = 30903    # ★ 升级星阵（item_id + item_num）
ITEM_HOLY_STONE = 206100100  # 輝光星石（升级星神用）
ITEM_STARGOD_BLESS = 206100101  # 星神祝福（升级星阵用）

# ★ 真服实测正确的 body（三个 uint32）
TOTEM_BODY = [10, 2, 2]

# 星魂/图腾相关的活动标识（从抓包 body 反推：第一个字段 10）
TOTEM_GROUP = 10


def totem_draw(r, log=None, times=10, group=TOTEM_GROUP, dry=True,
               use_type=1, allow_items=False, allow_diamonds=False,
               max_diamonds=0, stop=None):
    """Compatibility API using the same pinned engine as the ordinary GUI."""
    if type(group) is not int or group != TOTEM_GROUP:
        return {"ok": False, "msg": "萬靈圖譜卡池编号不符", "draws": 0}
    from summon_runtime import run_summon
    result = run_summon(r, "totem", {
        "times": times, "dry_run": dry, "use_type": use_type,
        "allow_items": allow_items, "allow_diamonds": allow_diamonds,
        "max_diamonds": max_diamonds}, log, stop)
    reply = next((row["reply"] for row in reversed(result.replies)
                  if row.get("cmd") == CMD_TOTEM_DRAW), None)
    return {"ok": result.ok, "draws": result.done, "msg": result.detail,
            "code": reply.get("code") if isinstance(reply, dict) else None,
            "left_cnt": reply.get("left_cnt") if isinstance(reply, dict) else None,
            "raw": reply, "replies": result.replies}


def star_god_info(r, log=None):
    """★ 星神殿查询（协议 30904，空 body）。

    Returns:
        `{"ok":, "data":, "partner_list":, "raw":}`
    """
    log = log or (lambda s: None)
    out = {"ok": False, "data": None, "partner_list": [], "raw": None}
    cli = getattr(r, "cli", None)
    if cli is None:
        return out
    try:
        cli._send_raw(CMD_STAR_GOD, b"")
    except Exception as e:
        log(f"  30904 发送失败 {type(e).__name__}")
        return out
    got = None
    t0 = time.time()
    while time.time() - t0 < 8:
        try:
            for c, d in cli.pump(seconds=1.2):
                if c == CMD_STAR_GOD:
                    got = d
        except Exception:
            break
        if got is not None:
            break
    out["raw"] = got
    if isinstance(got, dict):
        out["ok"] = True
        out["data"] = got
        out["partner_list"] = got.get("partner_list") or []
    log(f"  30904 星神殿 -> {len(out['partner_list'])} 个伙伴")
    return out


def stargod_need(level):
    """★ 星神升级一次需要几个輝光星石。

    依据 `config/star_god_temple_data.lua` 的 `data_star_god_upgrade`（实测 501 条）：
        10 组 × 50 级，每组基数 +5，组内后半再 +5。
        组1(0-50)=10/15 组2(51-100)=15/20 ... 组10(451-500)=55/60

    Args:
        level: 当前 `star_god_level`

    Returns:
        需要的輝光星石个数
    """
    lv = max(0, int(level or 0))
    grp = min(10, lv // 50 + 1)
    base = 10 + (grp - 1) * 5
    in_grp = lv - (grp - 1) * 50
    return base if in_grp < 25 else base + 5


def _ask(r, cmd, body=None, secs=9.0):
    """★ 发包并等回包（用 r.send，它会编码 body）。"""
    try:
        return r.send(cmd, body or {}, secs=secs) or {}
    except Exception:
        return {}


def stargod_info(r, log=None):
    """★ 30900 -> {star_god_level, star_zf_level, unget_item_cnt}。"""
    log = log or (lambda s: None)
    d = _ask(r, CMD_STARGOD_INFO)
    log(f"  30900 星神信息 -> Lv{d.get('star_god_level')} "
        f"星阵Lv{d.get('star_zf_level')} 待领{d.get('unget_item_cnt')}")
    return d


def stargod_bag_count(r, bid=ITEM_HOLY_STONE, log=None):
    """★ 查道具库存（10500/10501/10502 三个背包合计）。"""
    log = log or (lambda s: None)
    n = 0
    for cmd in (10500, 10501, 10502):
        b = _ask(r, cmd, secs=7)
        for it in (b.get("item_list") or []):
            if it.get("base_id") == bid:
                n += (it.get("quantity") or 0)
        time.sleep(0.25)
    return n


def stargod_levelup(r, log=None, dry=False, max_times=60):
    """★★★ 星神降临——升级「星神」（30902 空 body 循环）。

    ## 为什么是空 body
    客户端 `stargod_main_window.lua:255`：
    ```lua
    if num >= config_cur.consume[1][2] then
        controller:SendProtocal(30902, {})   -- 材料够就发，不带任何参数
    end
    ```
    ⇒ 即使自己算错了，服务端也会拒（回 `物品[輝光星石]不足`），不会乱扣。

    Args:
        dry: 只查不升
        max_times: 安全上限

    Returns:
        `{"ok":, "ups":, "lv0":, "lv1":, "msg":}`
    """
    log = log or (lambda s: None)
    out = {"ok": False, "ups": 0, "lv0": None, "lv1": None, "msg": ""}
    d0 = stargod_info(r, log)
    lv = int(d0.get("star_god_level") or 0)
    out["lv0"] = lv
    have = stargod_bag_count(r, ITEM_HOLY_STONE, log)
    log(f"    辉光星石 {have} 个，Lv{lv} 升一级需 {stargod_need(lv)} 个")
    if dry:
        can = 0
        while can < max_times and have >= stargod_need(lv + can):
            have -= stargod_need(lv + can)
            can += 1
        out["msg"] = f"(dry) 可升 {can} 级"
        log("  " + out["msg"])
        out["ok"] = True
        out["lv1"] = lv
        return out
    n = 0
    while n < max_times:
        if have < stargod_need(lv):
            out["msg"] = (f"材料不足（有 {have} 个，"
                          f"Lv{lv} 需 {stargod_need(lv)} 个）")
            break
        d = _ask(r, CMD_STARGOD_UP, {}, secs=10)
        if d.get("result") == 1:
            n += 1
            have -= stargod_need(lv)
            lv = int(d.get("star_god_level") or (lv + 1))
            time.sleep(0.6)
        else:
            out["msg"] = str(d.get("msg") or "升级被拒")
            break
    d1 = stargod_info(r, log)
    out["lv1"] = int(d1.get("star_god_level") or lv)
    out["ups"] = n
    out["ok"] = n > 0
    if n and not out["msg"]:
        out["msg"] = f"升了 {n} 级"
    return out


def stargod_claim(r, log=None):
    """★ 30901 开窗领取（空 body）。实测回 `已全部領取` 表示今天没了。"""
    log = log or (lambda s: None)
    d = _ask(r, CMD_STARGOD_CLAIM, {}, secs=9)
    log(f"  30901 领取 -> {d.get('msg') or d.get('result')}")
    return d


def main():
    if len(sys.argv) < 3:
        print("用法: python totem_stargod.py <账号> <密码> [channel]")
        print()
        print(f"  协议 {CMD_TOTEM_DRAW} (0x{CMD_TOTEM_DRAW:04x}) = 万灵图谱抽卡")
        print(f"  协议 {CMD_STAR_GOD} (0x{CMD_STAR_GOD:04x}) = 星神殿查询")
        print(f"  抽卡 body = {TOTEM_BODY}（三个 uint32）")
        return
    acc, pwd = sys.argv[1], sys.argv[2]
    ch = sys.argv[3] if len(sys.argv) > 3 else "gjx"
    from offline_login3 import OfflineLogin
    ol = OfflineLogin(acc, pwd, log=lambda s: print("   " + str(s)),
                      channel=ch)
    roles = ol.fetch_roles()
    if not roles:
        print("  登录失败")
        return
    bot = ol.connect(max(roles, key=lambda x: x.get("lev") or 0))
    from task_feature import make_r
    r = make_r(bot)
    print(f"  进服 {bot.role.get('name')}")
    print()
    print("=== ① 星神殿查询（30904）===")
    sg = star_god_info(bot.cli and r)
    print(f"  ok={sg['ok']}  伙伴 {len(sg['partner_list'])} 个")
    for x in sg["partner_list"][:6]:
        print(f"    bid={x.get('bid')} star={x.get('star')}")
    print()
    print("=== ② 萬靈圖譜只读预览 ===")
    td = totem_draw(r)
    print(f"  ok={td['ok']} code={td['code']} msg={td['msg']!r} "
          f"left={td['left_cnt']}")
    try:
        bot.close()
    except Exception:
        pass


if __name__ == "__main__":
    main()


# ================================================================
# ★ 任务工厂（供 task_runner 注册）
# ================================================================
def _mk_totem():
    """万灵图谱（图腾）抽卡任务。"""
    try:
        import task_registry as REG
        Task, TaskResult = REG.Task, REG.TaskResult
    except Exception:
        from task_registry import Task, TaskResult

    def run(bot, ctx):
        log = ctx.get("log", print)
        from task_feature import make_r
        from summon_runtime import run_summon
        return run_summon(make_r(bot, log), "totem",
                          (ctx.get("params") or {}).get("totem"), log, ctx.get("stop"))

    return Task("totem", "萬靈圖譜", "活动", run,
                probe=None,
                desc="主題活動 → 萬靈圖譜；默认只读，图卡或鑽石须明确开启，兑换日不招募。",
                need_team=False, default=False)


def _mk_stargod():
    """Native temple rewards and explicit upgrades share a pinned engine."""
    try:
        import task_registry as REG
        Task, TaskResult = REG.Task, REG.TaskResult
    except Exception:
        from task_registry import Task, TaskResult

    def run(bot, ctx):
        log = ctx.get("log", print)
        from task_feature import make_r
        from stargod_runtime import run_stargod
        return run_stargod(make_r(bot, log), (ctx.get("params") or {}).get("stargodup"),
                           log, ctx.get("stop"))

    return Task("stargodup", "星神殿", "活动", run,
                probe=CMD_STARGOD_INFO,
                desc="30900 查询 → 30901 领已有輝光星石；30902 升级按原生材料消耗核验",
                need_team=False, default=False)


class _R:
    """把 `bot.cli` 包成 `r`。

    ★★★ 2026-10-19 修：原来 `send()` 直接 `return None`，
    导致所有需要回包的新函数（30900/30901/30902）全部拿不到数据。
    现在转调 `task_feature._ask`（它会正确编码 KV body）。
    """

    def __init__(self, bot):
        self.cli = getattr(bot, "cli", None)
        self._bot = bot

    def send(self, cmd, vals=None, secs=8.0, quiet=0.6):
        try:
            from task_feature import _ask as _TF_ASK
            return _TF_ASK(self.cli, cmd, vals or {}, secs=secs, quiet=quiet)
        except Exception:
            return None

    def assets(self, refresh=False):
        try:
            from task_feature import RShim
            return RShim(self.cli, lambda s: None).assets(refresh=refresh)
        except Exception:
            return {}
