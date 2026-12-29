#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""probe_interstellar"""
import json
import re
import sys
import time

sys.stdout.reconfigure(encoding="utf-8")
from offline_login3 import OfflineLogin
from get_100 import R

ACC = ""
PW = ""
CH = sys.argv[3] if len(sys.argv) > 3 else "gjx"
ROUNDS = int(sys.argv[4]) if len(sys.argv) > 4 else 20

PLANES_CFG = r"..\src_lua\config\planes_data.lua"

EVT_TYPE = {0: "空", 1: "怪物", 2: "守衛", 3: "回復泉水", 4: "復活祭壇",
            5: "租借武將", 6: "遺物buff", 7: "商人", 8: "礦點"}


def load_evt_names():
    s = open(PLANES_CFG, encoding="utf-8", errors="replace").read()
    out = {}
    for m in re.finditer(r"\[(\d+)\] = \{id=(\d+), name=\"([^\"]*)\", type=(\d+)", s):
        out[int(m.group(1))] = (m.group(3), int(m.group(4)))
    return out


EVT = load_evt_names()


def main():
    ol = OfflineLogin(ACC, PW, log=print, channel=CH)
    roles = ol.fetch_roles()
    if not roles:
        print("!! 无角色（账号被占用或渠道错误）")
        return
    role = max(roles, key=lambda x: x.get("lev") or 0)
    bot = ol.connect(role)
    r = R(bot, log=print)
    print(f"\n=== 星際開拓 | 进服 {role.get('name')} lev={role.get('lev')} ===\n")

    def q(cmd, vals=None, secs=8, label="", cap=400):
        d = r.send(cmd, vals or {}, secs=secs)
        print(f"  [{cmd}] {label} -> "
              f"{json.dumps(d, ensure_ascii=False)[:cap] if d else '无回包'}")
        time.sleep(0.3)
        return d

    def latest(cmd):
        """从帧历史里取最新一条指定命令的推送（可能是未解码的 bytes）。"""
        got = None
        for c, d in getattr(bot.cli, "frames", []):
            if c == cmd:
                got = d
        if isinstance(got, (bytes, bytearray)):
            try:
                got = bot.codec.decode(cmd, got)
            except Exception:
                got = None
        return got if isinstance(got, dict) else None

    # ---------------- 1. 查列表 ----------------
    print("### 1. 进入副本 + 查列表")
    q(28601, label="进入副本")
    q(28602, label="基础数据（重置时间）")
    mp = q(28603, secs=6, label="地图格子（查列表）", cap=120) or {}
    floor = mp.get("floor")
    tiles = mp.get("tile_list") or []
    print(f"    floor={floor} map_id={mp.get('map_id')} 起点=({mp.get('line')},{mp.get('index')}) "
          f"格数={len(tiles)} is_can_reward={mp.get('is_can_reward')} is_reward={mp.get('is_reward')}")

    # ---------------- 2. 组队 ----------------
    print("\n### 2. 组队（按 bid 去重，最多 6 人）")
    hero = q(28613, label="武将背包", cap=60)
    allp = [p for p in ((hero or {}).get("partners") or []) if p.get("flag") == 0]
    allp.sort(key=lambda x: -(x.get("power") or 0))
    seen, team = set(), []
    for p in allp:
        if p.get("bid") in seen:
            continue
        seen.add(p["bid"])
        team.append(p)
        if len(team) == 6:
            break
    form = q(28612, label="我方阵法", cap=150) or {}
    q(28610, {"partner_ids": [{"flag": 0, "id": p["partner_id"]} for p in team]},
      label="战力计算", cap=100)
    q(28611, {"formation_type": form.get("formation_type") or 1,
              "pos_info": [{"pos": i + 1, "id": p["partner_id"], "flag": 0}
                           for i, p in enumerate(team)],
              "hallows_id": form.get("hallows_id") or 0}, label="保存阵法")
    fight_ext = [{"type": 1, "val1": form.get("formation_type") or 1, "val2": 0},
                 {"type": 2, "val1": form.get("hallows_id") or 0, "val2": 0}]
    for i, p in enumerate(team):
        fight_ext.append({"type": 3, "val1": i + 1, "val2": p["partner_id"]})
    fight_ext.append({"type": 10, "val1": 0, "val2": 0})  # 跳过战斗
    print(f"    阵容 bids={[p['bid'] for p in team]}")

    # ---------------- 3. 探索循环 ----------------
    print("\n### 3. 探索循环（拾遗物 → 打守卫 → 打boss）")
    claimed = False
    stuck = 0
    for rnd in range(1, ROUNDS + 1):
        mp = q(28603, secs=6, label=f"[{rnd}] 地图", cap=80) or {}
        floor = mp.get("floor")
        can, done = mp.get("is_can_reward"), mp.get("is_reward")
        pline, pidx = mp.get("line") or 0, mp.get("index") or 0
        cells = {}
        for t in (mp.get("tile_list") or []):
            nm, ty = EVT.get(t.get("evt_id") or 0, ("", 0))
            cells.setdefault(ty, []).append((t["line"], t["index"], nm, t.get("evt_id")))
        print(f"    floor={floor} 玩家=({pline},{pidx}) can_reward={can} reward_done={done}")

        if can == 1 and done == 0:
            print("    ★ 通关宝箱可领 -> 28605")
            q(28605, {"floor": floor}, label="领通关宝箱")
            claimed = True
            continue
        if not cells.get(1) and not cells.get(2) and not cells.get(6):
            print("    本层已无事件 -> 尝试进入下一层")
            d = q(28604, {"floor": (floor or 1) + 1, "difficulty": 1}, label="进入下一层")
            if d and d.get("flag") == 1:
                break
            time.sleep(1.0)
            continue

        # 可达格子：只允许 下一行且 index±1（与客户端 is_black 规则一致）
        def reach(ty):
            out = []
            for ln, ix, nm, eid in cells.get(ty, []):
                if ln == pline + 1 and abs(ix - pidx) == 1:
                    out.append((ln, ix, nm, eid))
            return sorted(out)

        order = [6, 1, 2, 3, 4, 5, 7, 8]
        pick, pty = None, None
        for ty in order:
            cand = reach(ty)
            if cand:
                pick, pty = cand[0], ty
                break
        if pick is None:
            # 兜底：下一行任意格子
            for ty in order:
                cand = sorted([c for c in cells.get(ty, []) if c[0] == pline + 1])
                if cand:
                    pick, pty = cand[0], ty
                    break
        if pick is None:
            print("    没有可达格子")
            break
        ln, ix, nm, eid = pick
        print(f"    -> ({ln},{ix}) type={pty}({EVT_TYPE.get(pty)}) {nm} evt={eid}")

        # 3a) 拾取遗物
        if pty == 6:
            q(28600, {"line": ln, "index": ix, "action": 0, "ext_list": []},
              label="遗物 action=0 请求", cap=150)
            time.sleep(1.5)
            push = latest(28614) or {}
            bids = [e.get("val1") for e in (push.get("ext_list") or []) if e.get("type") == 1]
            if not bids:
                txt = open(PLANES_CFG, encoding="utf-8", errors="replace").read()
                m = re.search(r"\[%d\] = \{id=%d, name=\"[^\"]*\", type=6, ext=\{([\d,]+)\}" % (eid, eid), txt)
                bids = [int(x) for x in m.group(1).split(",")] if m else []
                print(f"       28614 未推 -> 用配置 ext={bids}")
            else:
                print(f"       28614 推送可选遗物={bids}")
            if bids:
                q(28600, {"line": ln, "index": ix, "action": 1,
                          "ext_list": [{"type": 5, "val1": bids[0], "val2": 0}]},
                  label=f"选遗物 bid={bids[0]}", cap=200)
            continue

        # 3b) 打敌人
        if pty in (1, 2):
            q(28600, {"line": ln, "index": ix, "action": 0, "ext_list": []},
              label="action=0 请求敌方阵容", cap=150)
            time.sleep(1.5)
            push = latest(28607)
            if push:
                print(f"       28607 敌方: name={push.get('name')} lev={push.get('lev')} "
                      f"power={push.get('power')} guards={len(push.get('guards') or [])}")
            q(28600, {"line": ln, "index": ix, "action": 1, "ext_list": fight_ext},
              label="action=1 开战", cap=200)
            t0 = time.time()
            while time.time() - t0 < 12:
                for c, d in bot.cli.pump(seconds=1.2):
                    if c in (28606, 28608, 28614):
                        print(f"       推送 {c} {json.dumps(d, ensure_ascii=False)[:200]}")
                        t0 = time.time() - 20
                        break
                if t0 > time.time():
                    break
            continue

        # 3c) 其它事件（泉水/租借/复活/商人）
        q(28600, {"line": ln, "index": ix, "action": 0, "ext_list": []},
          label=f"type{pty} action=0", cap=150)
        time.sleep(1.2)
        q(28600, {"line": ln, "index": ix, "action": 1, "ext_list": []},
          label=f"type{pty} action=1", cap=200)
        time.sleep(1.2)

    # ---------------- 4. 领奖 ----------------
    print("\n### 4. 领奖 / 下一层")
    if not claimed:
        q(28605, {"floor": floor}, label="领通关宝箱(再试)")
    for _ in range(3):
        d = q(28604, {"floor": (floor or 1) + 1, "difficulty": 1}, label="进入下一层")
        if d and d.get("flag") == 1:
            print("    ★ 已进入下一层")
            break
        time.sleep(1.5)
    q(28603, secs=6, label="下一层地图", cap=200)
    q(28625, label="今日已领奖励")
    q(28616, label="星际战令")
    q(28617, {"id": 0}, label="一键领取战令等级礼包")

    try:
        bot.close()
    except Exception:
        pass


if __name__ == "__main__":
    main()
