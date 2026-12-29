#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""probe_heaven2"""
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
HEAVEN_WAR = 27          # BattleConst.Fight_Type.HeavenWar
# ★ 修正：天界阵型不走 11211，走 25210/25211，type 1=普通关 / 2=Boss关
#   （PartnerConst.Fun_Form.Heaven=98 / HeavenBoss=97，见 form_go_fight_panel.lua:2306）
HEAVEN_FORM_NORMAL = 1   # 25210/25211 的 type 参数（不是 Fun_Form 值！）
HEAVEN_FORM_BOSS = 2


def p(r, cmd, vals=None, label="", secs=8.0, trim=400):
    v = vals if vals is not None else {}
    d = r.send(cmd, v, secs=secs)
    txt = json.dumps(d, ensure_ascii=False) if d else "无回包"
    if len(txt) > trim:
        txt = txt[:trim] + f"...(+{len(txt)-trim})"
    print(f"  [{cmd}] {label:<24} {json.dumps(v, ensure_ascii=False):<40} -> {txt}")
    return d


def fight(r, settle_cmds, deadline=90.0):
    """战斗握手循环：20027->20001 / 20002|20004|20020->20005 / 10957->10958。"""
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
                return d
            elif cmd not in QUIET and n < 60:
                print(f"    [{el:5.1f}s] {cmd} {json.dumps(d, ensure_ascii=False)[:160]}")
    print(f"    [{deadline:.0f}s] 未拿到结算 {settle_cmds}")
    return None


def pick_levels(r, chapters):
    """挑出：一个 3 星关（可扫荡）、一个 2 星关（扫荡应被拒）、一个可挑战关。"""
    out = {"three": None, "two": None, "duns": {}}
    for cid in chapters[:3] + chapters[-3:]:
        st = p(r, 25201, {"id": cid}, f"章{cid} 关卡表", secs=6, trim=200)
        if not st:
            continue
        duns = st.get("dun_info") or []
        out["duns"][cid] = duns
        for x in duns:
            if out["three"] is None and x.get("star") == 3 and x.get("state") == 2:
                out["three"] = (cid, x["id"])
            if out["two"] is None and x.get("star") in (1, 2) and x.get("state") == 2:
                out["two"] = (cid, x["id"])
        if out["three"] and out["two"]:
            break
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--dry", action="store_true")
    ap.add_argument("--acc", default=ACC)
    ap.add_argument("--pwd", default=PWD)
    ap.add_argument("--ch", default=CH)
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

    # 清掉可能残留的战斗状态
    try:
        r.bot.cli.send(20008, {})
        r.bot.cli.pump(seconds=1.5)
    except Exception:
        pass

    # ---------------------------------------------------------------- ①
    print("=" * 78)
    print("① 查列表")
    print("=" * 78)
    base = p(r, 25200, {}, "章节基础数据", secs=7, trim=260)
    if not base:
        print("25200 无回包，终止")
        bot.close()
        return
    chs = [c["id"] for c in (base.get("chapter_info") or [])]
    print(f"  → 剩余挑战次数 count={base.get('count')} 今日已购 buy_count={base.get('buy_count')} "
          f"最大通关副本 max_dun_id={base.get('max_dun_id')} 章节数={len(chs)}")
    claimable = [(c["id"], aw["id"]) for c in (base.get("chapter_info") or [])
                 for aw in (c.get("award_info") or []) if aw.get("flag") == 1]
    print(f"  → 可领奖章节(award_info.flag==1): {claimable}")
    lv = pick_levels(r, chs)
    print(f"  → 3星关(可扫荡)={lv['three']}  非3星关(扫荡应被拒)={lv['two']}")

    p(r, 25210, {"type": HEAVEN_FORM_NORMAL}, "天界阵型 type=1", secs=6, trim=300)
    p(r, 25210, {"type": HEAVEN_FORM_BOSS}, "天界阵型 type=2(Boss)", secs=6, trim=300)
    p(r, 25216, {}, "是否有未完成战斗(推送协议,预期无回包)", secs=6)
    p(r, 25219, {}, "神装祈愿数据", secs=6, trim=500)
    p(r, 25232, {}, "战力前五神装评分", secs=6)

    # ---------------------------------------------------------------- ②
    if not a.dry:
        print("\n" + "=" * 78)
        print("② 挑战（读阵型 → 存阵型 → 25205 → 战斗 → 结算）")
        print("=" * 78)
        f = p(r, 25210, {"type": HEAVEN_FORM_NORMAL}, "读天界阵型(type=1 普通)", secs=6, trim=400)
        if f:
            forms = []
            for x in (f.get("formations") or []):
                forms.append({"order": x.get("order", 1),
                              "formation_type": x.get("formation_type", 11),
                              "pos_info": [{"pos": q["pos"], "id": q["id"]}
                                           for q in (x.get("pos_info") or [])],
                              "hallows_id": x.get("hallows_id", 0)})
            print(f"  → 读到 {len(forms)} 套阵型，"
                  f"人数={[len(x['pos_info']) for x in forms]}")
            if forms:
                # ★ 修正：25211 请求体必须包一层 formations 数组（protos.json 权威）
                p(r, 25211, {"type": HEAVEN_FORM_NORMAL, "formations": forms},
                  "保存天界阵型", secs=8)
                rb = p(r, 25210, {"type": HEAVEN_FORM_NORMAL}, "回读天界阵型", secs=6, trim=200)
                print(f"  → 回读 formations 数={len((rb or {}).get('formations') or [])}")

        c0 = (p(r, 25200, {}, "挑战前 count", secs=6, trim=120) or {}).get("count")
        # 选一个已通关但非 3 星的关（补星），Boss 关用 type=2
        tgt = lv["two"] or lv["three"] or (chs[0], 1)
        d = p(r, 25205, {"id": tgt[0], "order_id": tgt[1]},
              f"挑战 章{tgt[0]}-{tgt[1]}", secs=10)
        if d and d.get("code") in (1, 256):
            fight(r, {20006, 25206}, deadline=100.0)
            time.sleep(2)
            try:
                r.bot.cli.send(20008, {})
                r.bot.cli.pump(seconds=2.0)
            except Exception:
                pass
        c1 = (p(r, 25200, {}, "挑战后 count", secs=6, trim=120) or {}).get("count")
        print(f"  → 次数 {c0} -> {c1}")
        p(r, 25205, {"id": tgt[0], "order_id": 99}, "挑战 非法关99(负例)", secs=8)
        p(r, 25205, {"id": 999, "order_id": 1}, "挑战 非法章节999(负例)", secs=8)

        # ------------------------------------------------------------ ③
        print("\n" + "=" * 78)
        print("③ 扫荡（只对 3 星关开放）")
        print("=" * 78)
        if lv["two"]:
            p(r, 25208, {"id": lv["two"][0], "order_id": lv["two"][1]},
              f"扫荡非3星 章{lv['two'][0]}-{lv['two'][1]}", secs=8)
        if lv["three"]:
            s0 = (p(r, 25200, {}, "扫荡前 count", secs=6, trim=120) or {}).get("count")
            d = p(r, 25208, {"id": lv["three"][0], "order_id": lv["three"][1]},
                  f"扫荡3星 章{lv['three'][0]}-{lv['three'][1]}", secs=10)
            time.sleep(1)
            s1 = (p(r, 25200, {}, "扫荡后 count", secs=6, trim=120) or {}).get("count")
            print(f"  → 次数 {s0} -> {s1}")

        # ------------------------------------------------------------ ④
        print("\n" + "=" * 78)
        print("④ 领奖（章节星级奖励 25215）")
        print("=" * 78)
        if claimable:
            for cid, aid in claimable[:3]:
                p(r, 25215, {"id": cid, "award_id": aid}, f"领 章{cid} 档{aid}", secs=8)
                time.sleep(1)
        else:
            print("  当前没有 flag==1 的可领奖章节（本账号上一轮已领完），改测负例：")
        p(r, 25215, {"id": chs[0], "award_id": 1}, "重复领(flag=2)", secs=8)
        p(r, 25215, {"id": 999, "award_id": 1}, "非法章节999", secs=8)
        p(r, 25200, {}, "领奖后章节表", secs=6, trim=200)

        # ------------------------------------------------------------ ⑤
        print("\n" + "=" * 78)
        print("⑤ 购买挑战次数 25207（count=0 时才允许）")
        print("=" * 78)
        p(r, 25207, {}, "购买挑战次数", secs=8)
        p(r, 25200, {}, "购买后 count", secs=6, trim=140)

    # ---------------------------------------------------------------- ⑥
    print("\n" + "=" * 78)
    print("⑥ 神装祈愿（25217 抽 / 25218 记录 / 25219 数据 / 25230 许愿 / 25231 保底 / 25232 评分）")
    print("=" * 78)
    p(r, 25218, {"type": 1, "group_id": 1}, "个人抽奖记录", secs=6, trim=300)
    p(r, 25218, {"type": 2, "group_id": 1}, "全服抽奖记录", secs=6, trim=300)
    dial = p(r, 25219, {}, "神装数据(抽前)", secs=6, trim=500)
    free = None
    for it in ((dial or {}).get("recruit_list") or []):
        if it.get("free_times", 0) >= 1 and it.get("is_open") == 1:
            free = it["group_id"]
            break
    if not a.dry and free:
        p(r, 25217, {"group_id": free, "times": 1, "recruit_type": 1},
          f"免费抽 group{free}", secs=10, trim=300)
        p(r, 25219, {}, "神装数据(抽后)", secs=6, trim=500)
    elif free:
        print(f"  → 有免费次数 group={free}，但当前是 --dry 只读模式，跳过抽奖"
              f"（去掉 --dry 即可实测；recruit_type=3 为元宝抽）")
    else:
        print("  → 无免费次数（recruit_list 里 free_times>=1 且 is_open==1 的项为空），"
              "跳过抽奖；如需实测可改 recruit_type=3(元宝抽)")
    p(r, 25230, {"group_id": 1, "lucky_holy_eqm": [{"pos": 1, "lucky_holy_eqm": 901}]},
      "设置许愿(负例/正常)", secs=8)
    p(r, 25231, {"group_id": 1, "id": 1}, "领保底礼包", secs=8)
    p(r, 25232, {}, "神装总评分", secs=6)

    print("\n完成。")
    try:
        bot.close()
    except Exception:
        pass


if __name__ == "__main__":
    main()
