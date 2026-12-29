#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""probe_realm"""
import argparse
import json
import os
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
if not getattr(sys, "frozen", False):
    sys.path.insert(0, HERE)
sys.stdout.reconfigure(encoding="utf-8")
from offline_login3 import OfflineLogin          # noqa: E402
from get_100 import R                            # noqa: E402

ACC = ""
PWD = ""
CH = "gjx"

# ---------------------------------------------------------------- 源码枚举
# PartnerConst.Fun_Form —— 赤壁之戰 type 1..5 的阵法槽
ELE_FT = {1: 12, 2: 13, 3: 14, 4: 15, 5: 16}
ELE_NAME = {1: "冰海軍秘境", 2: "熔岩團秘境", 3: "暴風隊秘境",
            4: "登神者秘境", 5: "異化魔秘境"}
# 每个 type 的 group 列表（config/element_temple_data.lua data_temple）
ELE_GROUPS = {1: (1, 2, 11, 12), 2: (3, 4, 13, 14), 3: (5, 6, 15, 16),
              4: (7, 8, 17, 18), 5: (9, 10, 19, 20)}
GUILD_DUN_AD = 4        # 聯盟副本的物攻陣
GUILD_SECRET_FT = 27    # 聯盟秘境boss

RANK_ELEMENT = 40
RANK_HEAVEN = 42
RANK_GUILD_SECRET = 47


def p(r, cmd, vals=None, label="", secs=8.0, trim=600):
    """发一个包，打印完整回包（超长截断但标注）。"""
    v = vals if vals is not None else {}
    d = r.send(cmd, v, secs=secs)
    txt = json.dumps(d, ensure_ascii=False) if d is not None else "无回包"
    if len(txt) > trim:
        txt = txt[:trim] + f"...(+{len(txt) - trim})"
    print(f"  [{cmd}] {label:<26} {json.dumps(v, ensure_ascii=False):<52} -> {txt}")
    return d


def verdict(d, ok_field="code"):
    """统一判据：flag/code == 1 视为成功。"""
    if not d:
        return "无回包"
    if not isinstance(d, dict):
        return "OK"
    v = d.get(ok_field)
    if v == 1:
        return "OK"
    return f"{ok_field}={v} msg={d.get('msg')!r}"


def fight(r, settle_cmds, deadline=100.0):
    """战斗握手：20027→20001 / 20002|20004|20020→20005 / 10957→10958，直到结算。"""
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
                      f"{json.dumps(d, ensure_ascii=False)[:500]}")
                return cmd, d
            elif cmd not in QUIET and n < 80:
                print(f"    [{el:5.1f}s] {cmd} {json.dumps(d, ensure_ascii=False)[:160]}")
    print(f"    [{deadline:.0f}s] 未拿到结算 {settle_cmds}")
    return None, None


def read_formation(r, ft):
    """读阵法槽 11213 {type_list:[{type}]}，返回 {formation_type, pos_info, hallows_id}。"""
    d = r.send(11213, {"type_list": [{"type": ft}]}, secs=6.0)
    if not d:
        return None
    for it in (d.get("info") or []):
        if it.get("type") == ft:
            return it
    return None


def pos_of(f):
    return [{"pos": x["pos"], "id": x["id"]} for x in ((f or {}).get("pos_info") or [])]


# ======================================================================
# ① 阵营秘境 = 赤壁之戰 = 元素聖殿（element 25000~25005）
# ======================================================================
def sec_element(r, write):
    print("\n" + "=" * 78)
    print("① 阵营秘境（赤壁之戰／元素聖殿，element 25000~25005）")
    print("=" * 78)
    base = p(r, 25000, {}, "基础数据", secs=8, trim=1500)
    if not base:
        print("  25000 无回包 —— 该玩法可能未开启（阵营秘境週一到週五輪流開，週末全開）")
        return
    print(f"  → day={base.get('day')} 剩余挑战={base.get('num')} "
          f"buy_num={base.get('buy_num')} pr_buy_num={base.get('pr_buy_num')} "
          f"refresh_time={base.get('refresh_time')}")
    for it in (base.get("list") or []):
        t = it.get("type")
        print(f"     type={t} ({ELE_NAME.get(t, '?')}) group={it.get('group')} "
              f"boss_id={it.get('boss_id')} endtime={it.get('endtime')}")

    p(r, 12900, {"type": RANK_ELEMENT, "start": 1, "num": 10, "is_cluster": 0},
      f"排行榜 type={RANK_ELEMENT}(赤壁之戰)", secs=8, trim=700)

    # 读各阵营阵法槽（源码 PartnerConst.Fun_Form）
    print("\n  -- 阵法槽 11213（ElementWater/Fire/Wind/Light/Dark = 12..16）--")
    forms = {}
    for t in (1, 2, 3, 4, 5):
        ft = ELE_FT[t]
        f = read_formation(r, ft)
        forms[t] = f
        print(f"     type={t} 阵法槽={ft} -> formation_type={(f or {}).get('formation_type')} "
              f"hallows={(f or {}).get('hallows_id')} 人数={len(pos_of(f))} "
              f"pos={[(x['pos'], x['id']) for x in ((f or {}).get('pos_info') or [])]}")
        time.sleep(0.3)

    # 负例
    print("\n  -- 负例（不消耗次数）--")
    p(r, 25001, {"type": 1, "boss_id": 0, "formation_type": 12,
                 "pos_info": [], "hallows_id": 0}, "空阵 boss_id=0", secs=8)
    p(r, 25001, {"type": 99, "boss_id": 1, "formation_type": 12,
                 "pos_info": [], "hallows_id": 0}, "非法 type=99", secs=8)
    p(r, 25002, {"type": 99, "boss_id": 1}, "扫荡 非法 type=99", secs=8)

    if not write:
        print("\n  [--dry] 跳过 25001 真挑战 / 25002 真扫荡 / 25003 购买")
        return

    print("\n  -- 真挑战（25001，带真实阵法）--")
    done = False
    for it in (base.get("list") or []):
        t = it.get("type")
        if done:
            break
        f = forms.get(t)
        if not f or not pos_of(f):
            print(f"     type={t} 阵法槽 {ELE_FT.get(t)} 无数据，跳过")
            continue
        nxt = (it.get("boss_id") or 0) + 1
        print(f"     --> type={t} ({ELE_NAME.get(t)}) 挑战 boss_id={nxt} "
              f"ft={f.get('formation_type')} 人数={len(pos_of(f))}")
        d = p(r, 25001, {"type": t, "boss_id": nxt,
                         "formation_type": f.get("formation_type"),
                         "pos_info": pos_of(f),
                         "hallows_id": f.get("hallows_id", 0)},
              f"挑战 type={t} boss={nxt}", secs=10, trim=300)
        print(f"        判据: {verdict(d)}")
        if d and d.get("code") == 1:
            fight(r, {25005, 25004, 20006, 13016}, deadline=100.0)
            done = True
            time.sleep(2)
            p(r, 25000, {}, "挑战后 基础数据", secs=8, trim=600)

    print("\n  -- 真扫荡（25002，只对已通关 boss 有效）--")
    b2 = p(r, 25000, {}, "扫荡前", secs=8, trim=400)
    for it in ((b2 or {}).get("list") or []):
        if (it.get("boss_id") or 0) > 0:
            d = p(r, 25002, {"type": it["type"], "boss_id": it["boss_id"]},
                  f"扫荡 type={it['type']} boss={it['boss_id']}", secs=10, trim=300)
            print(f"        判据: {verdict(d)}")
            time.sleep(0.6)
    p(r, 25003, {}, "购买挑战次数", secs=8)
    p(r, 25000, {}, "购买后", secs=8, trim=300)


# ======================================================================
# ② Boss秘境 = 公會秘境（guildsecretarea 26800~26810）
# ======================================================================
def sec_guild_secret(r, write):
    print("\n" + "=" * 78)
    print("② Boss秘境 = 公會秘境（guildsecretarea 26800~26810，討伐 Boss）")
    print("=" * 78)
    g = p(r, 26800, {}, "基础信息", secs=8, trim=1200)
    if not g:
        print("  26800 无回包 —— 未加入公会 或 公会等级不足"
              "（config/guild_secret_area_data.lua guild_secret_open_lev）")
        return
    print(f"  → count={g.get('count')} bid={g.get('bid')} "
          f"hp={g.get('hp')}/{g.get('max_hp')} dps={g.get('dps')} "
          f"end_time={g.get('end_time')} count_time={g.get('count_time')} "
          f"last_buy_time={g.get('last_buy_time')} button={g.get('button')} "
          f"is_reward={g.get('is_reward')}")
    print(f"     boss_list={json.dumps(g.get('boss_list'), ensure_ascii=False)}")
    print(f"     progress_reward={json.dumps(g.get('progress_reward'), ensure_ascii=False)}")
    print(f"     loss_list={json.dumps(g.get('loss_list'), ensure_ascii=False)}")

    p(r, 26807, {}, "讨伐开始弹窗(推送)", secs=6)
    p(r, 26810, {}, "活跃度", secs=6)
    bid = g.get("bid") or 0
    if bid:
        p(r, 26806, {"boss_id": bid, "num": 10}, "Boss伤害榜", secs=8, trim=700)
    else:
        print("  bid=0（本轮未设置 Boss）→ 26806 跳过")

    p(r, 12900, {"type": RANK_GUILD_SECRET, "start": 1, "num": 10, "is_cluster": 0},
      f"排行榜 type={RANK_GUILD_SECRET}(公會秘境)", secs=8, trim=500)

    print("\n  -- 负例 --")
    p(r, 26804, {"boss_id": bid, "number": 99}, "领阶段奖励 number=99", secs=8)
    p(r, 26805, {"boss_id": 0}, "扫荡 boss_id=0", secs=8)

    if not write:
        print("\n  [--dry] 跳过 26801 设置Boss / 26802 真挑战 / 26803 购买 / 26804 领奖 / 26805 扫荡")
        return

    f = read_formation(r, GUILD_SECRET_FT)
    print(f"\n  -- 阵法槽 {GUILD_SECRET_FT}(GuildSecretArea) 人数={len(pos_of(f))} "
          f"ft={(f or {}).get('formation_type')} --")
    if not bid and g.get("boss_list"):
        nb = g["boss_list"][0]["boss_id"]
        print(f"  -- 26801 设置 Boss {nb} --")
        d = p(r, 26801, {"boss_id": nb}, f"设置Boss {nb}", secs=8)
        print(f"      判据: {verdict(d, 'flag')}")
        time.sleep(1)
        g = p(r, 26800, {}, "设置后 基础信息", secs=8, trim=500) or g
        bid = g.get("bid") or nb

    if bid and pos_of(f):
        d = p(r, 26802, {"boss_id": bid, "formation_type": f.get("formation_type"),
                         "pos_info": pos_of(f), "hallows_id": f.get("hallows_id", 0)},
              f"挑战Boss {bid}", secs=10, trim=400)
        print(f"      判据: {verdict(d, 'flag')} combat_type={d.get('combat_type') if d else None}")
        if d and d.get("flag") == 1:
            fight(r, {26808, 26809, 20006}, deadline=110.0)
            time.sleep(2)
    else:
        print(f"  跳过 26802（bid={bid} 阵法人数={len(pos_of(f))}）")

    for n in (1, 2, 3):
        d = p(r, 26804, {"boss_id": bid, "number": n}, f"领阶段奖励 {n}", secs=8)
        print(f"      判据: {verdict(d, 'flag')}")
        time.sleep(0.4)
    d = p(r, 26805, {"boss_id": bid}, "扫荡Boss", secs=10)
    print(f"      判据: {verdict(d, 'flag')}")
    p(r, 26803, {"boss_id": bid}, "购买挑战次数", secs=8)
    p(r, 26800, {}, "最终 基础信息", secs=8, trim=500)


# ======================================================================
# ③ 公会副本（联盟副本）Boss 21300/21308/21317 —— 草稿里混进来的对照项
# ======================================================================
def sec_guild_boss(r, write):
    print("\n" + "=" * 78)
    print("③ 对照项：公会副本(联盟副本) Boss 21300/21308/21317")
    print("=" * 78)
    d = p(r, 21300, {}, "基础信息", secs=8, trim=900)
    if not d:
        print("  21300 无回包")
        return
    print(f"  → fid={d.get('fid')} max_id={d.get('max_id')} count={d.get('count')} "
          f"buy_count={d.get('buy_count')} buff_lev={d.get('buff_lev')}")
    info = d.get("info") or []
    print(f"     info={json.dumps(info, ensure_ascii=False)}")
    if not info:
        print("  info 为空（本服无进行中 Boss）")
        return
    bid = info[0].get("boss_id")
    p(r, 21317, {"boss_id": bid}, "扫荡(负例/正常)", secs=10, trim=600)
    if write:
        f = read_formation(r, GUILD_DUN_AD)
        print(f"  -- 阵法槽 {GUILD_DUN_AD}(GuildDun_AD) 人数={len(pos_of(f))} --")
        if pos_of(f):
            dd = p(r, 21308, {"boss_id": bid, "formation_type": f.get("formation_type"),
                              "pos_info": pos_of(f), "hallows_id": f.get("hallows_id", 0)},
                   f"挑战Boss {bid}", secs=10, trim=300)
            print(f"      判据: {verdict(dd)}")
            if dd and dd.get("code") == 1:
                fight(r, {21309, 20006}, deadline=100.0)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--dry", action="store_true", default=True,
                    help="只读（默认）")
    ap.add_argument("--write", action="store_true",
                    help="允许写操作：挑战/扫荡/领奖/购买")
    ap.add_argument("--acc", default=ACC)
    ap.add_argument("--pwd", default=PWD)
    ap.add_argument("--ch", default=CH)
    ap.add_argument("--only", default="", help="只跑某一节：element|guildsecret|guildboss")
    a = ap.parse_args()
    write = bool(a.write)

    ol = OfflineLogin(a.acc, a.pwd, log=print, channel=a.ch)
    roles = ol.fetch_roles()
    if not roles:
        print("登录失败/无角色")
        return
    role = max(roles, key=lambda x: x.get("lev") or 0)
    bot = ol.connect(role)
    r = R(bot, log=print)
    print(f"\n已进服 {role.get('name')} lev={role.get('lev')} @ {role.get('srv_id')}")
    print(f"模式: {'★写操作' if write else '只读(--dry)'}\n")

    a_assets = r.assets() or {}
    print(f"资产: lev={a_assets.get('lev')} gid={a_assets.get('gid')} "
          f"guild={a_assets.get('guild_name')!r} guild_lev={a_assets.get('guild_lev')} "
          f"vip={a_assets.get('vip_lev')} power={a_assets.get('power')}")

    if a.only in ("", "element"):
        sec_element(r, write)
    if a.only in ("", "guildsecret"):
        sec_guild_secret(r, write)
    if a.only in ("", "guildboss"):
        sec_guild_boss(r, write)

    print("\n完成。")
    try:
        bot.close()
    except Exception:
        pass


if __name__ == "__main__":
    main()
