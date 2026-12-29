#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""把「公会副本竞态」接入 GUI 任务列表（用户要求打包进来）。

## 背景

ROUND13 已实测：`21317` 单 TCP 段塞 N 帧可让多个请求通过检查，
净扣 1 次但得多份奖励（N=8 时约 4-5 个通过）。

现在把它做成正式任务，参数走 `task_config`。

用法（作为模块被 task_runner 调用）：
    见 task_runner._mk_guildrace
"""
from task_registry import _LiveCli   # ★ 动态 cli 代理（重连安全）
import os
import struct
import sys
import time

try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录，可写）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
except Exception:
    pass

from task_registry import Task, TaskResult  # noqa: E402



def _race_once(bot, cli, frames=6, wait_ms=25000, log=None, boss_id=0):
    """★ 单轮竞态（一段塞 N 帧，读-改-写）。返回 `(命中数, 结算列表)`。

    ★★★ 修正（真服实测）：`21317` 的 body **必须带 `boss_id`**！
        原来用空 body ⇒ **0 命中、次数不消耗**。
        权威依据：
          `protos.json`: `21317 send = [{boss_id: uint32}]`
          `guildboss_controller.lua:627`:
            ```lua
            local protocal = {}
            protocal.boss_id = boss_id
            self:SendProtocal(21317, protocal)
            ```
        ⇒ 现在按 4 字节 `boss_id` 编码（**真正的读-改-写竞态**）。
    """
    log = log or (lambda s: None)
    bid = int(boss_id or 0)
    body = struct.pack(">I", bid) if bid else b""   # ★ 带 boss_id
    buf = b""
    for _ in range(int(frames)):
        buf += (struct.pack(">I", len(body) + 2)
                + struct.pack(">H", 21317) + body)
    try:
        cli.send_prev(21317)
    except Exception:
        pass
    try:
        cli.sock.sendall(buf)
    except Exception as e:
        log(f"      发送失败 {type(e).__name__}: {e}")
        return 0, []
    hits = []
    t0 = time.time()
    while time.time() - t0 < wait_ms / 1000.0:
        try:
            for c, d in cli.pump(seconds=1.0):
                if c in (21317, 21309):
                    hits.append(d)
        except Exception:
            break
        if hits:
            break
    return len(hits), hits


def run_guild_race(bot, ctx):
    """执行公会副本扫荡竞态。

    ctx 需含：
        params["guildrace"] = {frames, rounds, wait_ms}
        log
    返回 (通过次数, 收到的结算列表)。
    """
    log = ctx.get("log", print)
    ps = (ctx.get("params") or {}).get("guildrace") or {}
    n_frames = int(ps.get("frames", 8) or 8)
    rounds = int(ps.get("rounds", 1) or 1)
    wait_ms = int(ps.get("wait_ms", 25000) or 25000)

    cli = _LiveCli(bot)      # ★ 动态代理（重连安全）
    # 先查状态
    try:
        cli.send(21300, {})
    except Exception:
        pass
    info = None
    t0 = time.time()
    while time.time() - t0 < 6:
        for c, d in cli.pump(seconds=1.2):
            if c == 21300 and isinstance(d, dict):
                info = d
    if info:
        log(f"  21300: count={info.get('count')} buy={info.get('buy_count')} "
            f"boss={[(x.get('boss_id'), x.get('hp')) for x in (info.get('info') or [])][:1]} "
            f"dps={[(x.get('boss_id'), x.get('dps')) for x in (info.get('combat_info') or [])][:1]}")
        if (info.get("count") or 0) <= 0:
            # 次数为 0 时竞态最有价值（可能仍能通过检查）
            log("  挑战次数为 0 —— 正是竞态的目标场景")

    total_hits = 0
    all_hits = []
    for r_i in range(rounds):
        # 构造 n 帧
        body = struct.pack(">H", 0)          # 21317 空 body
        frames = b""
        for _ in range(n_frames):
            frames += (struct.pack(">I", len(body) + 2)
                       + struct.pack(">H", 21317) + body)
        log(f"  第{r_i+1}/{rounds}轮：一段塞 {n_frames} 帧（{len(frames)} 字节）")
        # 签名前置包
        try:
            cli.send_prev(21317)
        except Exception:
            pass
        try:
            cli.sock.sendall(frames)
        except Exception as e:
            log(f"    发送失败 {type(e).__name__}: {e}")
            break

        hits = []
        t0 = time.time()
        while time.time() - t0 < wait_ms / 1000.0:
            for c, d in cli.pump(seconds=1.2):
                if c == 21317:
                    hits.append(d)
                elif c in (20002, 20004, 20020):
                    try:
                        cli.send(20005, {})
                    except Exception:
                        pass
                elif c == 20027:
                    try:
                        cli.send(20001, {})
                    except Exception:
                        pass
                elif c == 20006:
                    hits.append(d)
        log(f"    收到 {len(hits)} 个结算")
        for h in hits[:4]:
            log(f"      {str(h)[:150]}")
        total_hits += len(hits)
        all_hits.extend(hits)
        if len(hits) == 0:
            break
        time.sleep(1.5)

    return total_hits, all_hits


def _mk_guildrace():
    """公会副本扫荡竞态任务（★ 默认走「日常逻辑」）。"""
    def run(bot, ctx):
        log = ctx.get("log", print)
        # ★★★ 默认走「**日常逻辑**」（用户指令原文）：
        #   「默认竞态2次打2x6，如果已经把免费的2次用掉了，
        #     就去花20钻石买一次次数，再竞态打一个1x6知道吧」
        try:
            res = run_guild_race_daily(bot, ctx)
            n = int(res.get("hits") or 0)
            det = (f"竞态 {res.get('races')} 轮，命中 {n} 份"
                   f"（买次数={'是' if res.get('bought') else '否'}"
                   f"，花 {res.get('cost')} 钻，"
                   f"count {res.get('count_before')}→"
                   f"{res.get('count_after')}）")
            if res.get("stopped"):
                det += f"；{res['stopped']}"
            return TaskResult(True, n, det,
                              [{"replies": str(res)[:200]}],
                              idle=(n == 0 and not res.get("bought")))
        except Exception as e:
            log(f"  （日常逻辑失败，退回普通竞态: {type(e).__name__}: {e}）")
        # 退回原来的普通竞态
        try:
            n, hits = run_guild_race(bot, ctx)
        except Exception as e:
            return TaskResult(False, 0, f"{type(e).__name__}: {e}")
        if n == 0:
            return TaskResult(True, 0, "无结算（可能次数不足 / 需先挑战）",
                              skipped=True)
        return TaskResult(True, n, f"竞态得到 {n} 份结算",
                          [{"replies": hits[:6]}])

    return Task("guildrace", "公會副本", "战斗", run,
                desc="★ 日常逻辑：免费 2 次 → 竞态 2×6；"
                     "次数用尽 → 花 20 钻买 1 次 → 竞态 1×6"
                     "（21312 买次数 / 21317 读-改-写竞态）",
                need_team=False, default=False)


if __name__ == "__main__":
    # 独立测试用
    import json
    from offline_login3 import OfflineLogin
    from get_100 import R

    acc = sys.argv[1] if len(sys.argv) > 1 else "demo_user"
    pw = sys.argv[2] if len(sys.argv) > 2 else "demo_user"
    ol = OfflineLogin(acc, pw, log=print)
    roles = ol.fetch_roles()
    if not roles:
        sys.exit(1)
    role = max(roles, key=lambda r: r.get("lev") or 0)
    bot = ol.connect(role)
    if not bot:
        sys.exit(1)
    r = R(bot, log=print)
    n, hits = run_guild_race(bot, {"log": print,
                                   "params": {"guildrace": {"frames": 8,
                                                            "rounds": 1}}})
    print(f"\n合计 {n} 个结算")
    try:
        bot.close()
    except Exception:
        pass


# ★ 买次数的费用档位（`config/guild_dun_data.lua`）
#   [1] = {count=1, expend={15,20}}  ← ★ 首次 20（物品15 = 藍（紅）鑽）
BUY_TIERS = [
    {"count": 1, "item": 15, "cost": 20},
    {"count": 2, "item": 15, "cost": 30},
    {"count": 3, "item": 15, "cost": 40},
    {"count": 4, "item": 15, "cost": 60},
]


def run_guild_race_daily(bot, ctx):
    """★★★ 公会竞态「**默认日常逻辑**」（按用户指令）。

    ## 用户指令（原话）
    > 「默认竞态2次打2x6，如果已经把免费的2次用掉了，
    >   就去花20钻石买一次次数，再竞态打一个1x6知道吧」

    ## 流程
    ```
    ① 查 21300：count（剩余挑战次数）
    ② count >= 2  ⇒ 竞态 **2 次 × 6 帧**（用完免费的 2 次）
       count == 1  ⇒ 竞态 **1 次 × 6 帧**
       count == 0  ⇒ **花 20 钻买 1 次**（21312），再竞态 **1 次 × 6 帧**
    ③ 每轮后复查，失败就停；**不重复买**（只买 1 次）
    ```

    ## ★ 权威依据
    - 买次数：`21312 {type}`，费用见 `GuildDunData.data_buy_count`
      `[1] = {count=1, expend={15,20}}` ⇒ **首次 20 钻**
    - 前置：`guildboss_controller.lua` 原文
      「挑戰次數為0時可購買」⇒ **必须 count==0 才能买**

    Returns:
        `{"races": N, "hits": M, "bought": bool, "cost": N,
          "count_before": N, "count_after": N, "stopped": str}`
    """
    log = ctx.get("log", print)
    ps = (ctx.get("params") or {}).get("guildrace") or {}
    frames = int(ps.get("frames", 6) or 6)        # ★ 默认 6（用户说 2x6/1x6）
    wait_ms = int(ps.get("wait_ms", 25000) or 25000)
    allow_buy = bool(ps.get("allow_buy", True))
    max_buy = int(ps.get("max_buy", 1) or 1)      # ★ 只买 1 次
    dry = bool(ps.get("dry_run", False))

    cli = _LiveCli(bot)
    out = {"races": 0, "hits": 0, "bought": False, "cost": 0,
           "count_before": None, "count_after": None, "stopped": ""}

    # ---- ① 查 21300 ----
    try:
        cli.send(21300, {})
    except Exception as e:
        out["stopped"] = f"21300 发包失败 {type(e).__name__}"
        return out
    info = None
    t0 = time.time()
    while time.time() - t0 < 6:
        try:
            for c, d in cli.pump(seconds=1.2):
                if c == 21300 and isinstance(d, dict):
                    info = d
        except Exception:
            break
    if not info:
        out["stopped"] = "21300 无回包"
        return out
    cnt = int(info.get("count") or 0)
    buy_cnt = int(info.get("buy_count") or 0)
    out["count_before"] = cnt
    log(f"  21300 count={cnt} buy_count={buy_cnt}")

    # ---- ② 决定竞态几轮 ----
    races = 0
    if cnt >= 2:
        races = 2                     # ★ 2x6
        log(f"  免费次数 {cnt} ≥ 2 ⇒ 竞态 **2 次 × {frames} 帧**")
    elif cnt == 1:
        races = 1                     # 1x6
        log(f"  免费次数 {cnt} ⇒ 竞态 **1 次 × {frames} 帧**")
    else:
        # ---- ③ count==0 ⇒ 花 20 钻买 1 次 ----
        if not allow_buy:
            out["stopped"] = "次数为 0 且不允许购买"
            log(f"  ⛔ {out['stopped']}")
            return out
        if buy_cnt >= max_buy:
            out["stopped"] = f"已买过 {buy_cnt} 次（上限 {max_buy}）"
            log(f"  ⛔ {out['stopped']}")
            return out
        tier = BUY_TIERS[min(buy_cnt, len(BUY_TIERS) - 1)]
        log(f"  次数 0 ⇒ 买 1 次（第 {buy_cnt + 1} 档，"
            f"花 {tier['cost']} 钻，物品 {tier['item']}）")
        if dry:
            log(f"  (dry) 将买次数")
            return out
        rr = None
        try:
            # ★ 21312 {type}：type=1 是「買挑戰次數」（客户端 buy_type）
            for _bt in (1, 0, 2):
                for c, d in cli.pump(seconds=0.1):
                    pass
                cli.send(21312, {"type": _bt})
                t1 = time.time()
                while time.time() - t1 < 6:
                    for c, d in cli.pump(seconds=1.0):
                        if c == 21312 and isinstance(d, dict):
                            rr = d
                if rr and rr.get("code") in (1, 256):
                    log(f"    21312 type={_bt} -> {rr}")
                    break
                log(f"    21312 type={_bt} -> {rr}")
                time.sleep(1.0)
        except Exception as e:
            out["stopped"] = f"21312 异常 {type(e).__name__}: {e}"
            log(f"  ⛔ {out['stopped']}")
            return out
        if not (rr and rr.get("code") in (1, 256)):
            out["stopped"] = f"买次数失败（{(rr or {}).get('msg')}）"
            log(f"  ⛔ {out['stopped']}")
            return out
        out["bought"] = True
        out["cost"] = tier["cost"]
        cnt = int(rr.get("count") or 0)
        log(f"    ★ 买成功：count={cnt} buy_count={rr.get('buy_count')}"
            f"（花 {tier['cost']} 钻）")
        races = 1                     # ★ 买完打 1x6

    if races <= 0:
        out["stopped"] = "无需竞态"
        return out
    if dry:
        log(f"  (dry) 将竞态 {races} 次 × {frames} 帧")
        return out

    # ---- ④ 竞态 ----
    # ★ 取 boss_id（竞态 body 必须带）
    boss_id = 0
    _bi = info.get("info") or []
    if _bi and isinstance(_bi[0], dict):
        boss_id = _bi[0].get("boss_id") or 0
    log(f"  boss_id = {boss_id}（竞态 body 用它）")
    for i in range(races):
        n, hits = _race_once(bot, cli, frames=frames, wait_ms=wait_ms,
                             log=log, boss_id=boss_id)
        out["races"] += 1
        out["hits"] += n
        log(f"    竞态第{i+1}/{races}轮：{n} 个结算")
        if n == 0 and i == 0:
            log("    第一轮就 0 命中 ⇒ 停止（避免瞎试）")
            out["stopped"] = "竞态 0 命中"
            break

    # ---- ④b ★★★ 竞态后**补真挑战**（21308）----
    #
    #   用户质疑：
    #   > 「90013 公會Boss 不是默认走竞态吗，竞态打一次应该也会算满次数的吧？」
    #
    #   实测答案：**竞态不算次数**（count 不减、90013 不涨），
    #   只有 `21308` 才推进 90013 ⇒ 竞态后**必须补 21308**。
    # ★★★ 2026-10-18 真服实测修正（推翻旧结论）
    #
    #   **`21308` 成功时不消耗次数！**（实测 count=2 → 2）
    #   **`21308` 确实推进 90013**（实测 (0,0,3) → (0,1,3)）
    #
    #   之前判定「21308 不推进」是因为：
    #     ① `pos_info` 没传 ⇒ 服务端拒绝
    #     ② 连打太快 ⇒ `{'code':0,'msg':'戰鬥中，不能再戰鬥'}`
    #
    #   ⇒ 正确做法：**重试直到 90013 满 3 次**，每次成功后等结算。
    # ★★★★ 2026-10-22 用戶：「以後日常就不走竞態了…竞態改成手動觸発」
    #   ⇒ 竞態只負責「抢結算」，**不再補 90013**
    #   ⇒ 90013 交給日常的 guildboss（連發掃蕩）
    #   ⇒ 加 `real_challenge` 開關（默認 False）
    _do_real = bool(ps.get("real_challenge", False))
    try:
        if not dry and _do_real:
            import task_feature as _TF
            # ★★ 2026-10-22 修 bug：這裡用了未定義的 `r`
            #   ⇒ NameError: name 'r' is not defined
            #   ⇒ 改成自己建 r shim
            r = _TF.make_r(bot, log)
            _q = _TF.quest_progress(r, 90013) or (0, 0, 3)
            _need = max(0, 3 - (_q[1] or 0))
            _done = 0
            log(f"    90013 进度 {_q[1]}/3 ⇒ 还需 {_need} 次")
            while _done < _need and _done < 8:
                rc = real_challenge(bot, r, log=log, frames=1, want=1)
                _n = rc.get("challenges") or 0
                if _n:
                    _done += _n
                    log(f"    ✔ 真挑战 +{_n}（累计 {_done}/{_need}）")
                _msg = str(rc.get("msg") or "")
                q2 = _TF.quest_progress(r, 90013) or (0, 0, 3)
                log(f"    90013 现在 {q2[1]}/3")
                if (_q2 := q2[1] or 0) >= 3:
                    log("    ★★★ 90013 已满 3/3")
                    break
                # ★ 「戰鬥中」⇒ 等结算再试（服务端队列慢）
                if "戰鬥中" in _msg or "進行中" in _msg or not _n:
                    time.sleep(12)
                else:
                    time.sleep(4)
                _need = max(0, 3 - (_q2 or 0))
            out["real_challenges"] = _done
            out["real_msg"] = "90013 %s/3" % ((_TF.quest_progress(r, 90013)
                                               or (0, 0, 3))[1])
    except Exception as e:
        log(f"    （真挑战补跑失败 {type(e).__name__}: {e}）")

    # ---- ⑤ 复查 ----
    try:
        cli.send(21300, {})
    except Exception:
        pass
    t2 = time.time()
    while time.time() - t2 < 5:
        try:
            for c, d in cli.pump(seconds=1.0):
                if c == 21300 and isinstance(d, dict):
                    out["count_after"] = int(d.get("count") or 0)
        except Exception:
            break
    log(f"  复查 count={out['count_after']}")
    return out

def real_challenge(bot, r, log=None, formation=1, want=5,
                   frames=None):
    """guild_race"""
    log = log or (lambda s: None)
    out = {"ok": False, "code": None, "msg": "", "boss_id": None,
           "challenges": 0}
    cli = getattr(r, "cli", None)
    if cli is None:
        out["msg"] = "无 cli"
        return out
    # ① 查基础信息（拿 boss_id + 剩余次数）
    d = r.send(21300, {}, secs=8) or {}
    info = d.get("info") or []
    boss_id = (info[0].get("boss_id") if info and isinstance(info[0], dict)
               else None)
    out["boss_id"] = boss_id
    cnt = int(d.get("count") or 0)
    log(f"  21300 count={cnt} boss_id={boss_id}")
    if not boss_id:
        out["msg"] = "拿不到 boss_id"
        return out
    if cnt <= 0:
        # ★★★ 次数用完 -> **花 20 钻买 1 次**（用户要求「花一丢丢钻石拿活跃度」）
        #
        #   权威：`guild_dun_data.lua` `data_buy_count[1] = {count=1, expend={15,20}}`

        #     `21312 {type:1}` -> {'code':1, 'msg':'購買挑戰次數成功！', 'count':1}
        #     再 `21308` 真挑战 -> `90013` 2/3 → **3/3**
        #     活跃 **95 → 110**，并领到 **100 档宝箱**  ★★★
        log("    次数 0 ⇒ 花 20 钻买 1 次（21312 type=1）")
        _b = None
        try:
            cli.send(21312, {"type": 1})
            t0 = time.time()
            while time.time() - t0 < 6:
                for c, dd in cli.pump(seconds=1.0):
                    if c == 21312:
                        _b = dd
                if _b:
                    break
        except Exception as e:
            log(f"    21312 异常 {type(e).__name__}")
        log(f"    21312 -> {_b}")
        if isinstance(_b, dict) and _b.get("code") in (1, 256):
            out["bought"] = True
            cnt = int(_b.get("count") or 1)
        else:
            out["msg"] = "挑战次数为 0（购买失败）"
            log(f"  ⛔ {out['msg']}")
            return out
    # ② 拿伙伴（按战力降序取前 N）
    try:
        import probe_dispatch as PD
        dp = PD.Dispatch(r, lambda s: None)
        ps = dp.partners() or {}
        top = sorted(ps.values(),
                     key=lambda p: -(p.get("power") or 0))[:max(1, want)]
    except Exception as e:
        log(f"  取伙伴失败 {type(e).__name__}")
        top = []
    pos = [{"pos": i + 1, "id": p.get("partner_id")}
           for i, p in enumerate(top)]
    if not pos:
        out["msg"] = "没有可用伙伴"
        return out
    # ③ 逐个挑战（最多 cnt 次，等于把次数用满）
    for i in range(cnt):
        try:
            cli.send(21308, {"boss_id": boss_id, "formation_type": formation,
                             "pos_info": pos, "hallows_id": 0})
        except Exception as e:
            out["msg"] = f"{type(e).__name__}: {e}"
            break
        rr = None
        t0 = time.time()
        while time.time() - t0 < 6:
            for c, dd in cli.pump(seconds=1.0):
                if c == 21308:
                    rr = dd
            if rr:
                break
        code = (rr or {}).get("code")
        log(f"    21308 挑战#{i+1} -> {rr}")
        if code in (1, 256):
            out["challenges"] += 1
            out["ok"] = True
            out["code"] = code
            # ★ 等战斗结束（给服务端时间结算）
            t1 = time.time()
            while time.time() - t1 < 8:
                try:
                    for c, dd in cli.pump(seconds=1.5):
                        pass
                except Exception:
                    break
        else:
            out["msg"] = (rr or {}).get("msg") or "挑战失败"
            break
        time.sleep(1.0)
    return out

