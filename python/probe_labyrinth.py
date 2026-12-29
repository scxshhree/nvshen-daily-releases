#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""probe_labyrinth"""
import json
import sys
import time

sys.stdout.reconfigure(encoding="utf-8")
from offline_login3 import OfflineLogin
from get_100 import R

ACC = ""
PW = ""
CH = sys.argv[3] if len(sys.argv) > 3 else "gjx"
ROUNDS = int(sys.argv[4]) if len(sys.argv) > 4 else 6

STATUS = {0: "未開始", 1: "可探索", 2: "探索中", 3: "已完成"}
# 20620 ext_list 类型（客户端 adventure_evt_challenge_window.lua 注释：2 跳過戰鬥 3 連續）
EXT_DESC = {2: "跳過戰鬥", 3: "連續挑戰", 4: "自動開啟"}


def main():
    ol = OfflineLogin(ACC, PW, log=print, channel=CH)
    roles = ol.fetch_roles()
    if not roles:
        print("!! 无角色（账号被占用或渠道错误）")
        return
    role = max(roles, key=lambda x: x.get("lev") or 0)
    bot = ol.connect(role)
    r = R(bot, log=print)
    print(f"\n=== 隕落迷宮 | 进服 {role.get('name')} lev={role.get('lev')} ===\n")

    def q(cmd, vals=None, secs=8, label="", cap=600):
        d = r.send(cmd, vals or {}, secs=secs)
        print(f"  [{cmd}] {label} -> "
              f"{json.dumps(d, ensure_ascii=False)[:cap] if d else '无回包'}")
        time.sleep(0.4)
        return d

    def latest(cmd):
        """取帧历史里最新一条指定命令（可能是未解码 bytes）。"""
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

    def drain(secs=2.5, want=()):
        out = []
        t0 = time.time()
        while time.time() - t0 < secs:
            for c, d in bot.cli.pump(seconds=0.8):
                if c in want:
                    out.append((c, d))
                    print(f"       推送 {c} {json.dumps(d, ensure_ascii=False)[:220]}")
        return out

    # ---------------- 1. 查列表 ----------------
    print("### 1. 查列表")
    base = q(20600, label="本轮进度（基本信息）") or {}
    print(f"    轮次pass_id={base.get('pass_id')} pass_num={base.get('pass_num')} "
          f"当前层 id={base.get('id')} map_id={base.get('map_id')} "
          f"room={base.get('room')} is_all_finish={base.get('is_all_finish')}")
    print(f"    本轮时间 {base.get('start_time')} ~ {base.get('end_time')}")
    rooms = q(20602, label="房间列表", cap=80) or {}
    rl = rooms.get("room_list") or []
    for x in rl:
        print(f"      room {x['id']:>2} status={x['status']}({STATUS.get(x['status'],'?')}) "
              f"lock={x['lock']} evt_id={x['evt_id']} res_id={x['res_id']}")
    q(20634, label="宝箱展示")
    q(20609, label="技能/药剂")

    # ---------------- 2. 上阵 ----------------
    print("\n### 2. 上阵（20605）")
    hero = q(11025, label="伙伴列表", cap=60)
    pids = [{"id": h["partner_id"]} for h in ((hero or {}).get("partners") or [])[:5]]
    print(f"    选 5 人: {pids}")
    d = q(20605, {"plist": pids}, label="设置上阵")
    if d and d.get("code") == 1 and d.get("msg"):
        print(f"    （{d.get('msg')} = 已配置过，无需重设）")
    q(20600, label="进度(复)")
    q(20604, label="出战伙伴", cap=250)

    # ---------------- 3. 挑战 / 秒杀 ----------------
    print("\n### 3. 挑战 + 秒杀")
    for rnd in range(1, ROUNDS + 1):
        rooms = q(20602, secs=6, label=f"[{rnd}] 房间列表", cap=60) or {}
        rl = rooms.get("room_list") or []
        opens = [x for x in rl if x.get("status") == 2]
        if not opens:
            print("    没有可操作房间")
            break
        # 怪物房（可秒杀）来自 20611
        shot = q(20611, secs=5, label="可秒杀怪物房", cap=200) or {}
        mons = {x["id"] for x in (shot.get("room_list") or [])}
        tgt = next((x for x in opens if x["id"] in mons), None)
        is_mon = tgt is not None
        if tgt is None:
            tgt = opens[0]
        print(f"    -> room={tgt['id']} evt_id={tgt['evt_id']} "
              f"{'怪物房' if is_mon else '普通事件房'}")

        # 3a) 先请求事件（action=0）
        q(20620, {"room_id": tgt["id"], "action": 0, "ext_list": []},
          label="action=0 请求事件", cap=200)
        drain(1.8, want=(20624, 20627, 20630, 20623, 20621, 20631, 20625, 20628))

        if is_mon:
            # 3b) 秒杀（驅魂藥劑 skill_id=2 + 房间id）
            sk = latest(20609) or q(20609, secs=5, label="药剂余量", cap=200) or {}
            num = next((s.get("num") for s in (sk.get("skill_list") or [])
                        if s.get("bid") == 2), 0)
            print(f"       驅魂藥劑余量={num}")
            if num <= 0:
                q(20636, {"num": 1}, label="补充购买药剂")
            q(20607, {"skill_id": 2, "val": tgt["id"]}, label="20607 秒杀", cap=200)
            drain(2.5, want=(20602, 20603, 20604, 20624, 20625, 20628, 20630))
        else:
            # 3c) 普通事件：handle 确认（code=1 完成 / code=2 进战斗）
            q(20620, {"room_id": tgt["id"], "action": 1, "ext_list": []},
              label="action=1 handle", cap=200)
            drain(2.0, want=(20602, 20603, 20625, 20627, 20628, 20630, 20623, 20621))

        # 3d) 宝箱进度
        box = q(20634, label="宝箱进度", cap=200) or {}
        print(f"       kill_mon={box.get('kill_mon')} "
              f"可领={[x['id'] for x in (box.get('list') or []) if x.get('status') == 1]}")
        for x in (box.get("list") or []):
            if x.get("status") == 1:
                q(20635, {"id": x["id"]}, label=f"领宝箱 {x['id']}")

    # ---------------- 4. 扫荡（实测不支持，留证） ----------------
    print("\n### 4. 扫荡验证（20620 action=3，客户端注释「掃蕩,只針對怪物」）")
    shot = q(20611, secs=5, label="可秒杀怪物房", cap=200) or {}
    mon_ids = [x["id"] for x in (shot.get("room_list") or [])]
    rid = mon_ids[0] if mon_ids else 1
    for e in ([], [{"type": 2, "val": 1}], [{"type": 3, "val": 1}], [{"type": 4, "val": 1}]):
        q(20620, {"room_id": rid, "action": 3, "ext_list": e},
          label=f"room={rid} action=3 ext={json.dumps(e)}", cap=150)
    print("    ⇒ 结论：本玩法服务端**不支持扫荡**（怪物房/普通房、四种 ext 全部「操作失敗」）；")
    print("      等价语义由 20607 skill_id=2 驅魂藥劑秒杀承担。")

    # ---------------- 5. 收尾 ----------------
    print("\n### 5. 收尾")
    q(20634, label="宝箱(终)")
    q(20609, label="技能(终)")
    q(20600, label="进度(终)")
    q(20602, label="房间(终)", cap=200)

    try:
        bot.close()
    except Exception:
        pass


if __name__ == "__main__":
    main()
