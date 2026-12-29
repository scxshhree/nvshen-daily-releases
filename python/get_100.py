#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""get_100"""
import json
import os
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
if not getattr(sys, "frozen", False):
    sys.path.insert(0, HERE)
sys.stdout.reconfigure(encoding="utf-8")
from offline_login3 import OfflineLogin


USER = ""
PW = ""
STEP = None
if "--step" in sys.argv:
    STEP = sys.argv[sys.argv.index("--step") + 1]

TARGET = 100
TASK_ACT = {90000: 5, 90001: 5, 90003: 10, 90005: 15, 90007: 15,
            90012: 10, 90013: 15, 90014: 10, 90018: 10, 90020: 10,
            90023: 10, 90024: 15, 90025: 5}


class R:
    """带健康检查的收发封装。"""

    def __init__(self, bot, log=print):
        self.bot = bot
        self.log = log

    def send(self, cmd, vals=None, secs=8.0, quiet=0.6):
        """发包并等回包。

        ★ 性能关键（2026-10-11 修）：
          原实现在收到目标回包后仍死等满 `secs`，导致多节点循环极慢
          （约会 37 节点 × 5 次 = 18 分钟还没跑完）。
          改为「首包到达后，静默 quiet 秒即返回」。
        """
        try:
            self.bot.cli.send(cmd, vals or {})
        except Exception as e:
            self.log(f"    发送 {cmd} 失败: {type(e).__name__}")
            return None
        rep = []
        t0 = time.time()
        last_hit = None
        while time.time() - t0 < secs:
            step = 0.25 if last_hit is None else min(0.25, quiet)
            got_any = False
            try:
                for c, d in self.bot.cli.pump(seconds=step, quiet_break=quiet):
                    got_any = True
                    if c == cmd:
                        rep.append(d)
                        last_hit = time.time()
            except Exception as e:
                self.log(f"    收包异常 {type(e).__name__}")
                break
            # 收到目标回包且静默期满 → 立刻返回
            if last_hit is not None and time.time() - last_hit >= quiet:
                break
            if not got_any and last_hit is None:
                # 没收到任何包，继续等（最多 secs）
                continue
        return rep[-1] if rep else None

    def send_multi(self, cmd, vals=None, secs=8.0, quiet=0.6, n=1):
        """发一次收多个回包（战斗类需要）。"""
        try:
            self.bot.cli.send(cmd, vals or {})
        except Exception:
            return []
        rep = []
        t0 = time.time()
        last = None
        while time.time() - t0 < secs:
            try:
                for c, d in self.bot.cli.pump(seconds=0.25, quiet_break=quiet):
                    if c == cmd:
                        rep.append(d)
                        last = time.time()
            except Exception:
                break
            if len(rep) >= n and last and time.time() - last >= quiet:
                break
            if last is None and time.time() - t0 > secs * 0.6 and not rep:
                break
        return rep

    def alive(self):
        """11025 有回包 = 连接健康（10905 不回包，不能用）。"""
        return self.send(11025, secs=5) is not None

    def assets(self, secs=2.5):
        """读资产。

        ★ 2026-10-11 修正两个认知错误：
          1. `10300` **不会**让服务端重推 `10302`（实测发 3 次，0 次推送）。
             只在**进服时**推一次，之后靠**业务操作触发**（如提交任务）。
          2. 因此不能依赖「发 10300 + 等推送」，必须**扫原始缓冲**
             `cli.frames` 取**最新**的那份 10302。

        原实现的两个 bug：
          · 发 10300 后死等 → 拿不到就返回 cached（进服时那份，陈旧）
          · cached 只在 connect() 里更新 → 后续提交任务导致的活跃度变化读不到
        结果：日常重置后明明提交了 7 条任务（+65），却一直显示 activity=0。
        """
        # 1) 先扫原始缓冲，取最新一份 10302（这是权威值）
        latest = None
        for c, d in self.bot.cli.frames:
            if c == 10302:
                latest = d
        if latest:
            try:
                latest = self.bot.codec.decode(10302, latest) \
                    if isinstance(latest, (bytes, bytearray)) else latest
            except Exception:
                latest = None
        # 2) 主动发 10300，万一服务端这次愿意推（有就更好）
        try:
            self.bot.cli.send(10300, {})
        except Exception:
            pass
        t0 = time.time()
        while time.time() - t0 < secs:
            try:
                for c, d in self.bot.cli.pump(seconds=0.25, quiet_break=0.5):
                    if c == 10302 and isinstance(d, dict):
                        latest = d
            except Exception:
                break
        if latest:
            self.bot.assets = latest
            return latest
        return getattr(self.bot, "assets", {}) or {}

    def quests(self):
        d = self.send(10400, secs=8)
        if not d:
            return {}
        out = {}
        for x in (d.get("quest_list") or []):
            pr = (x.get("progress") or [{}])[0]
            out[x.get("id")] = {"finish": x.get("finish"),
                                "value": pr.get("value"),
                                "target": pr.get("target_val")}
        return out

    def commit(self):
        added = 0
        for tid, v in self.quests().items():
            if tid in TASK_ACT and v.get("finish") == 1:
                d = self.send(10406, {"id": tid}, secs=6)
                ok = bool(d) and d.get("flag") == 1
                self.log(f"    ✔ 提交 {tid} (+{TASK_ACT[tid]}) {'成功' if ok else '失败'}")
                if ok:
                    added += TASK_ACT[tid]
                time.sleep(1.0)
        return added

    def act(self):
        return self.assets().get("activity") or 0


# ============================================================
def step_arena(r, times=2):
    """90005 竞技场：20203 用 rid+srv_id+is_auto（★ 正确参数）。"""
    import battle_modes as BM
    r.log(f"  [竞技场] 打 {times} 场")
    for i in range(times):
        if not r.alive():
            r.log("    连接不健康，停止")
            return False
        r.log(f"    --- 第 {i+1} 场 ---")
        d = r.send(20201, secs=6)
        if not d:
            r.log("    20201 无回包")
            return False
        fl = d.get("f_list") or []
        if not fl:
            r.log("    对手列表为空")
            return False
        tgt = min(fl, key=lambda x: x.get("power") or 0)
        r.log(f"    目标 {tgt.get('name')} rid={tgt.get('rid')} "
              f"srv={tgt.get('srv_id')} power={tgt.get('power')}")
        # ★ 用 rid + srv_id + is_auto（照 battle_modes.cmd_arena）
        d2 = r.send(20203, {"rid": tgt["rid"], "srv_id": tgt.get("srv_id", ""),
                            "is_auto": 1}, secs=6)
        r.log(f"    20203 -> {json.dumps(d2, ensure_ascii=False) if d2 else '无回包'}")
        if not d2 or d2.get("code") not in (1, 256):
            r.log("    未接受")
            continue
        # 战斗应答 + 等结算
        try:
            r.bot.fight({20210, 20006}, deadline=90.0, tag="arena")
        except Exception as e:
            r.log(f"    fight 异常 {type(e).__name__}")
        time.sleep(2)
        for p in (20200, 20222):
            dd = r.send(p, secs=4)
            if dd:
                r.log(f"    补查 {p} -> {json.dumps(dd, ensure_ascii=False)[:150]}")
        time.sleep(3)
    return True


def step_recruit(r):
    """90003 招募：高招(300)×1 + 普招(100)×2，免费优先。"""
    r.log("  [招募] 高招 1 次 + 普招 2 次")
    plan = [(300, 1, "高招"), (100, 1, "普招#1"), (100, 1, "普招#2")]
    for gid, times, name in plan:
        if not r.alive():
            r.log("    连接不健康，停止")
            return False
        ok = False
        for rt in (1, 3):
            d = r.send(23201, {"group_id": gid, "times": times,
                               "recruit_type": rt}, secs=8)
            # ★ 判据：有 rewards/partner_bids 就算成功（flag 恒为 0）
            good = bool(d) and (d.get("rewards") or d.get("partner_bids"))
            r.log(f"    {name} rt={rt} -> {'✅' if good else '❌'} "
                  f"{json.dumps(d, ensure_ascii=False)[:170] if d else '无回包'}")
            if good:
                ok = True
                break
            time.sleep(1.5)
        time.sleep(2.5)
    return True


def step_fast(r, times=5):
    """90007 快速作战。"""
    r.log("  [快速作战] 查命令")
    # 先看 13005 的字段定义与附近命令
    for cmd in (13000, 13001, 13002, 13003, 13004):
        d = r.send(cmd, secs=4)
        if d:
            r.log(f"    {cmd} -> {json.dumps(d, ensure_ascii=False)[:160]}")
    d = r.send(13005, {"num": 1}, secs=8)
    r.log(f"    13005 {{num:1}} -> {json.dumps(d, ensure_ascii=False)[:200] if d else '无回包'}")
    return True


def step_endless(r):
    """90018 无尽试炼。"""
    import battle_modes as BM
    r.log("  [无尽试炼] 用 cmd_endless")
    try:
        BM.cmd_endless(r.bot)
    except Exception as e:
        r.log(f"    异常 {type(e).__name__}: {e}")
    return True


def step_stargod(r):
    """星神副本（用户要求扫荡）。"""
    r.log("  [星神副本] 探测命令")
    for cmd in (30900, 30901, 30902, 30903, 30904, 30905, 30906, 30910):
        d = r.send(cmd, secs=4)
        r.log(f"    {cmd} -> {json.dumps(d, ensure_ascii=False)[:180] if d else '无回包'}")
    return True


def step_unknown(r):
    """90020 派遣 / 90024 合成 / 90025 约会。"""
    r.log("  [90020 派遣]")
    for cmd in (25830, 25831, 25832):
        d = r.send(cmd, secs=4)
        r.log(f"    {cmd} -> {json.dumps(d, ensure_ascii=False)[:180] if d else '无回包'}")
    r.log("  [90024 装备合成 / 战争工厂]")
    for cmd in (24100, 24101, 24102, 24103, 24120, 24121):
        d = r.send(cmd, secs=4)
        r.log(f"    {cmd} -> {json.dumps(d, ensure_ascii=False)[:180] if d else '无回包'}")
    r.log("  [90025 酒店约会]")
    for cmd in (27200, 27201, 27202, 27215, 27220):
        d = r.send(cmd, secs=4)
        r.log(f"    {cmd} -> {json.dumps(d, ensure_ascii=False)[:180] if d else '无回包'}")
    return True


STEPS = {
    "arena": ("竞技场", lambda r: step_arena(r, 2)),
    "recruit": ("招募", step_recruit),
    "fast": ("快速作战", step_fast),
    "endless": ("无尽试炼", step_endless),
    "stargod": ("星神副本", step_stargod),
    "unknown": ("派遣/合成/约会", step_unknown),
}


def main():
    ol = OfflineLogin(USER, PW, log=print)
    roles = ol.fetch_roles()
    if not roles:
        return
    top = max(roles, key=lambda r2: r2.get("lev") or 0)
    bot = ol.connect(top)
    if not bot:
        return
    r = R(bot, log=print)
    print(f"\n已进服 {top['name']} lev={top['lev']}\n")

    cur = r.act()
    print(f"起始活跃度 = {cur}")
    r.commit()
    cur = r.act()
    print(f"补交后 = {cur}")

    order = ["arena", "recruit", "fast", "endless", "stargod", "unknown"]
    if STEP:
        order = [STEP]

    for key in order:
        if cur >= TARGET:
            break
        name, fn = STEPS[key]
        print("\n" + "=" * 70)
        print(f"[{key}] {name}   活跃度={cur}")
        print("=" * 70)
        if not r.alive():
            print("  ⚠️ 连接不健康，跳过")
            continue
        try:
            fn(r)
        except Exception as e:
            print(f"  ⚠️ {type(e).__name__}: {e}")
        time.sleep(2)
        r.commit()
        cur = r.act()
        print(f"  ⇒ 活跃度 = {cur}")

    print("\n" + "=" * 74)
    print(f"最终活跃度 = {cur}   还需 {max(0, TARGET-cur)}")
    print("=" * 74)
    for tid, v in sorted(r.quests().items()):
        if tid in TASK_ACT:
            st = {0: "进行中", 1: "可提交", 2: "已提交", 3: "已过期"}.get(
                v["finish"], str(v["finish"]))
            print(f"  {tid} act={TASK_ACT[tid]:>3} {st:6} {v['value']}/{v['target']}")

    if cur >= TARGET:
        print(f"\n★ 领 {TARGET} 活跃度宝箱")
        for v in (100, 90, 80, 70, 60, 50):
            if cur < v:
                continue
            d = r.send(20301, {"activity": v}, secs=6)
            print(f"  20301 {v} -> {json.dumps(d, ensure_ascii=False) if d else '无'}")
            if d and d.get("code") == 1:
                print(f"  ★★ 领取成功（档位 {v}）")
                break
            time.sleep(0.5)
        d = r.send(20300, secs=5)
        print(f"  20300 -> {json.dumps(d, ensure_ascii=False) if d else '无'}")

    json.dump({"final_activity": cur},
              open(os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                "get_100_result.json"), "w", encoding="utf-8"),
              ensure_ascii=False, indent=1, default=str)
    print("\n已写 get_100_result.json")
    try:
        bot.close()
    except Exception:
        pass


if __name__ == "__main__":
    main()
