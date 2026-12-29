#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""probe_gem_realm"""
import argparse
import json
import os
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
if not getattr(sys, "frozen", False):
    sys.path.insert(0, HERE)
sys.stdout.reconfigure(encoding="utf-8")
from offline_login3 import OfflineLogin
from get_100 import R

ACC = ""
PWD = ""
CH = "gjx"

# 矿位等级：30700/30706 实测 name 取值为「高級守衛 / 中級守衛 / 普通守衛」
# （config/gemstone_secret_realm_data.lua 里叫 occupy_income_senior/middle/general）
LEVEL_NAME = {3: "高級守衛", 2: "中級守衛", 1: "普通守衛"}


def p(r, cmd, vals=None, label="", secs=8.0):
    """发一个包，打印完整回包。"""
    v = vals if vals is not None else {}
    d = r.send(cmd, v, secs=secs)
    print(f"  [{cmd}] {label:<22} {json.dumps(v, ensure_ascii=False):<44}"
          f" -> {json.dumps(d, ensure_ascii=False) if d else '无回包'}")
    return d


def fight(r, settle_cmds, deadline=90.0, tag="fight"):
    """战斗握手循环（20027->20001 / 20002|20004|20020->20005 / 10957->10958），
    直到出现 settle_cmds 之一。逻辑同 battle_modes.Bot.fight，但用 R 的 pump。"""
    ACK = {20002, 20004, 20020}
    QUIET = {20004, 20002, 20027, 13016, 10350, 11007, 1199}
    t0 = time.time()
    n = 0
    while time.time() - t0 < deadline:
        for cmd, d in r.bot.cli.pump(seconds=2.0):
            n += 1
            el = time.time() - t0
            if cmd == 20027:
                r.bot.cli.send(20001, {})
                print(f"    [{el:5.1f}s] 20027 combat_type={d.get('combat_type')} -> 20001")
            elif cmd in ACK:
                r.bot.cli.send(20005, {})
            elif cmd == 10957:
                r.bot.cli.send(10958, {"combat_msg": "[fight_type:0]"})
            elif cmd in settle_cmds:
                print(f"    [{el:5.1f}s] ★ 结算 {cmd}: "
                      f"{json.dumps(d, ensure_ascii=False)[:400]}")
                return d
            elif cmd not in QUIET and n < 60:
                print(f"    [{el:5.1f}s] {cmd} {json.dumps(d, ensure_ascii=False)[:150]}")
    print(f"    [{deadline:.0f}s] 未拿到结算 {settle_cmds}")
    return None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--dry", action="store_true", help="只读，不占坑/不退坑/不购买")
    ap.add_argument("--acc", default=ACC)
    ap.add_argument("--pwd", default=PWD)
    ap.add_argument("--ch", default=CH)
    ap.add_argument("--page", type=int, default=1, help="用于挑战的房间号")
    ap.add_argument("--hole", type=int, default=5, help="用于挑战的矿位号")
    a = ap.parse_args()

    ol = OfflineLogin(a.acc, a.pwd, log=print, channel=a.ch)
    roles = ol.fetch_roles()
    if not roles:
        print("登录失败/无角色")
        return
    role = max(roles, key=lambda x: x.get("lev") or 0)
    bot = ol.connect(role)
    r = R(bot, log=print)
    print(f"\n已进服 {role.get('name')} lev={role.get('lev')} @ {role.get('srv_id')}\n")

    # ---------------------------------------------------------------- ①
    print("=" * 78)
    print("① 查列表")
    print("=" * 78)
    mine = p(r, 30704, {}, "我的占坑信息")
    for pg in (1, 2, 3, 4, 5):
        d = p(r, 30700, {"page_id": pg}, f"房间{pg}坑位表")
        if d:
            lst = d.get("hole_List") or []
            dist = {}
            for h in lst:
                dist[h.get("name")] = dist.get(h.get("name"), 0) + 1
            print(f"        → {len(lst)} 个矿位，等级分布 {dist}")
    p(r, 30706, {"page_id": a.page, "hole_id": a.hole}, f"坑位详情 {a.page}-{a.hole}")
    free = p(r, 30707, {}, "空闲矿位(快速找坑)")
    if free:
        hl = free.get("hole_List") or []
        print(f"        → {len(hl)} 条空闲矿位: "
              f"{[(x['page_id'], x['hole_id'], x['name']) for x in hl]}")
    log = p(r, 30705, {}, "掠夺/防守日志")
    if log is not None:
        print(f"        → 日志 {len(log.get('log_list') or [])} 条")

    # ---------------------------------------------------------------- ②
    if not a.dry:
        print("\n" + "=" * 78)
        print("② 挑战（掠夺并占领 rob_type=2）")
        print("=" * 78)
        before = p(r, 30704, {}, "挑战前 我的占坑")
        cnt0 = (before or {}).get("rob_cnt")
        if not cnt0:
            print(f"  掠夺次数 rob_cnt={cnt0}，先购买一次（30701）")
            p(r, 30701, {}, "购买掠夺次数")
            time.sleep(1)
            before = p(r, 30704, {}, "购买后 我的占坑")
            cnt0 = (before or {}).get("rob_cnt")

        # rob_type: 1=只掠夺（抢收益不接管矿位）  2=掠夺并占领（客户端「占领」勾选框）
        # 先试 rob_type=1（不占坑），再试 rob_type=2
        d = p(r, 30703, {"page_id": a.page, "hole_id": a.hole, "rob_type": 1},
              f"掠夺不占领 {a.page}-{a.hole}", secs=10.0)
        if d and d.get("code") in (1, 256):
            # ★ 本玩法战斗服务端自动跳过（combat_type_data[30].is_skip="true"），
            #   所以不会有 20027 握手；结算直接推 30704（我的占坑刷新）。
            fight(r, {30704, 20006, 30705}, deadline=90.0, tag="gem")
            time.sleep(2)
            p(r, 30704, {}, "掠夺后 我的占坑")
        else:
            print(f"        → 服务端拒绝（{json.dumps(d, ensure_ascii=False) if d else '无回包'}）")
            print("           「寶石秘境重置中」= 当前处于每周日 23:00 ~ 周一 8:00 的关闭/重置窗口")
            print("           （config/gemstone_secret_realm_data.lua open_time = {{1,8,0},{7,23,0}}）")
            print("           ★ 注意服务器按 UTC+8 判定；北京时间周一 00:00~08:00 一定被拒。")

        d2 = p(r, 30703, {"page_id": a.page, "hole_id": a.hole, "rob_type": 2},
               f"掠夺并占领 {a.page}-{a.hole}", secs=10.0)
        if d2 and d2.get("code") in (1, 256):
            fight(r, {30704, 20006, 30705}, deadline=90.0, tag="gem")
            time.sleep(2)
            after = p(r, 30704, {}, "战斗后 我的占坑")
            print(f"        → rob_cnt {cnt0} -> {(after or {}).get('rob_cnt')}；"
                  f"occupy={((after or {}).get('occupy_page_id'), (after or {}).get('occupy_hole_id'))}")
            if (after or {}).get("occupy_hole_id"):
                p(r, 30706, {"page_id": after["occupy_page_id"],
                             "hole_id": after["occupy_hole_id"]}, "复查我占的坑")
        else:
            print(f"        → 服务端拒绝（{json.dumps(d2, ensure_ascii=False) if d2 else '无回包'}）")

        # 边界负例
        p(r, 30703, {"page_id": 6, "hole_id": 1, "rob_type": 1}, "非法房间6(负例)", secs=8)
        p(r, 30703, {"page_id": 1, "hole_id": 99, "rob_type": 1}, "非法矿位99(负例)", secs=8)

        # ------------------------------------------------------------ ③
        print("\n" + "=" * 78)
        print("③ 扫荡")
        print("=" * 78)
        print("  ⚠️ 宝石秘境无扫荡协议（30700~30707 里没有任何 sweep）。")
        print("     客户端唯一的「一键」是 30707 空闲矿位列表 → 上面 ① 已实测。")

        # ------------------------------------------------------------ ④
        print("\n" + "=" * 78)
        print("④ 领奖 / 结算（提前结束占领 → 收益结算）")
        print("=" * 78)
        cur = p(r, 30704, {}, "结束前 我的占坑")
        pg = (cur or {}).get("occupy_page_id")
        ho = (cur or {}).get("occupy_hole_id")
        if pg and ho:
            m0 = p(r, 10800, {}, "结算前 邮件列表")
            p(r, 30702, {"page_id": pg, "hole_id": ho}, f"提前结束占领 {pg}-{ho}")
            time.sleep(2)
            p(r, 30704, {}, "结束后 我的占坑")
            m1 = p(r, 10800, {}, "结算后 邮件列表")
            if m0 is not None and m1 is not None:
                n0 = len((m0.get("mail") or []))
                n1 = len((m1.get("mail") or []))
                print(f"        → 邮件数 {n0} -> {n1}")
                for m in (m1.get("mail") or [])[:3]:
                    print(f"          邮件 id={m.get('id')} 主题={m.get('subject')!r} "
                          f"附件={m.get('has_items')}")
        else:
            print("  当前未占领任何矿位，跳过（先跑 ② 挑战）")

        # ------------------------------------------------------------ ⑤
        print("\n" + "=" * 78)
        print("⑤ 附加：购买掠夺次数 30701")
        print("=" * 78)
        p(r, 30701, {}, "购买掠夺次数")

    print("\n完成。")
    try:
        bot.close()
    except Exception:
        pass


if __name__ == "__main__":
    main()
