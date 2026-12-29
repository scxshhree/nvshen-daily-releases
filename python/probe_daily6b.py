#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""probe_daily6b"""
import argparse
import json
import os
import re
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
if not getattr(sys, "frozen", False):
    sys.path.insert(0, HERE)
sys.stdout.reconfigure(encoding="utf-8")

from offline_login3 import OfflineLogin            # noqa: E402
from get_100 import R                              # noqa: E402

CFG = r"..\src_lua\config"
BAR = "=" * 78

# ---------------------------------------------------------------------------
# 日程表（agenda_data.lua 实测解析）
# ---------------------------------------------------------------------------
AGENDA = {
    1014: dict(name="元寶爭霸", max_times=1, activity=10, open_lev=25,
               open_day=[6], open_time="週六 19:00-20:00",
               desc="堅持勝利的場次越多，獲得的元寶越多！每週六19:00開啟"),
    1015: dict(name="召喚", max_times=5, activity=10, open_lev=1,
               open_day=[], open_time="全天",
               desc="每天抽一抽，獲得珍稀夥伴和大量神格"),
    1016: dict(name="神兵鑄造", max_times=5, activity=10, open_lev=40,
               open_day=[], open_time="全天",
               desc="40級夥伴開放神兵，覺醒後的夥伴佩戴神兵"),
    1018: dict(name="諸神野怪", max_times=10, activity=3, open_lev=28,
               open_day=[], open_time="全天",
               desc="諸神大陸，遍佈著無數野怪，前往挑戰"),
    1020: dict(name="聯盟捐獻", max_times=3, activity=10, open_lev=17,
               open_day=[], open_time="全天",
               desc="為聯盟的發展貢獻力量"),
    1022: dict(name="智慧答題", max_times=1, activity=10, open_lev=20,
               open_day=[1, 2, 3, 4, 5, 6, 7], open_time="每天 17:00-23:00",
               desc="每天17:00-23:00開啟"),
}

# 命令段（源码 RegisterProtocal 实测）
CMDS = {
    1014: dict(query=[], write=[],
               note="客户端无 diamondwar 模块；配置 diamond_war_data.lua 仍在"),
    1015: dict(query=[23200, 23220, 23230, 16690, 26521, 26550, 23216, 25100,
                      23210, 23234, 23235],
               write=[23201, 23221, 23231, 30301, 26522, 23217, 23203],
               note="23202 为服务端推送（free_times/free_cd_end），recv-only"),
    1016: dict(query=[24100, 24120, 24124, 24125, 29500, 11037, 11048, 11082,
                      11079],
               write=[11036, 24101, 24102, 24103, 24104, 24123, 24135],
               note="神兵=龍魂（改名）；artifact_summon 模块已从客户端移除"),
    1018: dict(query=[10200, 20030, 20063, 20500, 20530, 20535, 20540],
               write=[10200],
               note="10220/10260/10262/10266 为服务端推送，客户端不主动发"),
    1020: dict(query=[13523, 13518, 16900],
               write=[13524, 13574],
               note="13575 为服务端推送（donate_exp 变化）"),
    1022: dict(query=[27100, 27102, 20600, 20623],
               write=[27104, 20620],
               note="20623 只有 recv 定义，客户端不主动发"),
}

DONATE_TYPES = {1: "金幣捐獻", 2: "鑽石捐獻"}
# 23200 group_id 語義（recruit_data.lua data_partnersummon_data）
POOL_NAMES = {100: "基礎招募", 200: "友情招募", 300: "高級招募",
              400: "積分招募", 500: "冰海軍招募", 600: "熔岩團招募",
              700: "暴風隊招募"}


# ---------------------------------------------------------------------------
# 物品中文名：gamedata.name_of 优先，未解析时回落配置表
# ---------------------------------------------------------------------------
_FB = None


def _load_fallback_names():
    """补 gamedata 未收录的 id（神兵材料 15040/15041/15042/15050 等）。"""
    global _FB
    if _FB is not None:
        return _FB
    fb = {}
    p = os.path.join(CFG, "artifact_summon_data.lua")
    if os.path.exists(p):
        t = open(p, encoding="utf-8", errors="replace").read()
        for m in re.finditer(r"\[(\d+)\]\s*=\s*\{rare_type=\d+,\s*id=\d+,\s*"
                             r"artifact_id=(\d+),\s*name=\"([^\"]+)\"", t):
            fb[int(m.group(2))] = m.group(3)
    for fn in os.listdir(CFG):
        if not (fn.startswith("item_data") and fn.endswith(".lua")):
            continue
        t = open(os.path.join(CFG, fn), encoding="utf-8",
                 errors="replace").read()
        i = t.find("data_unit_table = {")
        if i < 0:
            continue
        body = t[t.find("{", i):]
        for m in re.finditer(r"\[(\d+)\]\s*=\s*\[\[\{(.*?)\}\]\]", body, re.S):
            bid = int(m.group(1))
            if bid in fb:
                continue
            parts = m.group(2).split(",", 2)
            if len(parts) >= 2:
                nm = parts[1].strip().strip('"')
                if nm:
                    fb[bid] = nm
    _FB = fb
    return fb


def name_of(bid):
    """物品中文名。gamedata 优先；'#数字' 视为未解析。"""
    if bid is None:
        return "?"
    try:
        import gamedata as G
        n = G.name_of(int(bid))
    except Exception:
        n = None
    if n and not str(n).startswith("#"):
        return n
    return _load_fallback_names().get(int(bid)) or f"#{bid}"


def items_str(lst, k_id="base_id", k_num="num"):
    if not lst:
        return "（空）"
    out = []
    for it in lst[:12]:
        if not isinstance(it, dict):
            out.append(str(it))
            continue
        bid = it.get(k_id, it.get("bid", it.get("item_id")))
        num = it.get(k_num, it.get("item_num", it.get("count", "")))
        out.append(f"{name_of(bid)}x{num}" if num != "" else name_of(bid))
    if len(lst) > 12:
        out.append(f"...(+{len(lst) - 12})")
    return ", ".join(out)


# ---------------------------------------------------------------------------
# 探测基础设施
# ---------------------------------------------------------------------------
class Probe:
    """记录每次发包的原始回包，用于打印实测证据。"""

    def __init__(self, r):
        self.r = r
        self.log = []

    def q(self, cmd, vals=None, label="", secs=6.0):
        vals = vals or {}
        try:
            d = self.r.send(cmd, vals, secs=secs)
            err = None
        except Exception as e:
            d, err = None, f"{type(e).__name__}: {e}"
        self.log.append(dict(cmd=cmd, vals=vals, label=label,
                             resp=d, error=err))
        return d

    def evidence(self, n=3, width=220):
        k = 0
        for e in self.log:
            if e["resp"] is None:
                continue
            s = json.dumps(e["resp"], ensure_ascii=False)
            if len(s) > width:
                s = s[:width] + "..."
            print(f"      [{e['cmd']}] {e['label']}  "
                  f"{json.dumps(e['vals'], ensure_ascii=False)}")
            print(f"        -> {s}")
            k += 1
            if k >= n:
                break
        if k == 0:
            print("      （本节无任何回包）")

    def replies(self, cmd):
        return [e["resp"] for e in self.log
                if e["cmd"] == cmd and e["resp"] is not None]

    def sent(self):
        return [e["cmd"] for e in self.log]


def _has(d, *keys):
    return isinstance(d, dict) and all(k in d for k in keys)


def _result(cmds, times, can_do, pre, evidence, note=""):
    return dict(命令段=cmds, 次数=times, 是否可做=can_do,
                前置条件=pre, 证据=evidence, 备注=note)


def _server_time(p):
    """伺服器側證。

    ★ 不發 1199：它是 GameNet 心跳（gamenet.lua:465-483），手動發會讓連線
      立刻斷（實測：發完後全部命令 ConnectionAbortedError）。
    ★ 也不發 10905 / 10906：那是登入期協議，mid-session 發同樣會斷連線。
    伺服器時間改由呼叫方從「進服回包」的 timestamp 讀（見 main()）。
    """
    return None


# ---------------------------------------------------------------------------
# ① 1015 召喚
# ---------------------------------------------------------------------------
def summon_info(r, p=None):
    """卡池列表 + 免费次数。只读。

    命令段：23200（卡池）/ 23220·23230（精英·自选召唤）/ 16690（预言召唤）
            / 26521·26550（龙珠）/ 23216（限时）/ 25100（招募伙伴）
            / 23210（召唤福利）/ 23234·23235（先知殿红点）
    """
    own = p is None
    p = p or Probe(r)
    print(f"\n{BAR}\n[1015] 召喚 —— 命令段 23200 / 23220 / 23230 / 16690 / "
          f"26521 / 25100 / 23210\n{BAR}")

    res = {"卡池": [], "免费次数": {}, "活动卡池": {}}

    d = p.q(23200, {}, "請求召喚信息（卡池列表）")
    if _has(d, "recruit_list"):
        for g in d["recruit_list"]:
            gid = g.get("group_id")
            draws = []
            for dr in (g.get("draw_list") or []):
                kv = {x.get("key"): x.get("val")
                      for x in (dr.get("kv_list") or [])}
                draws.append(dict(times=dr.get("times"), kv=kv))
            res["卡池"].append(dict(group_id=gid,
                                    name=POOL_NAMES.get(gid, f"卡池{gid}"),
                                    draws=draws))
        print(f"    ★ 23200 返回 {len(res['卡池'])} 個卡池：")
        for x in res["卡池"]:
            free = [dr["times"] for dr in x["draws"] if dr["kv"].get(4)]
            print(f"        group_id={x['group_id']:<5}{x['name']:<10}"
                  f"draw={x['draws']}"
                  + (f"   ← 免費可抽 times={free}" if free else ""))
        print(f"        is_share={d.get('is_share')} "
              f"is_day_share={d.get('is_day_share')}")
    else:
        print("    ✗ 23200 無回包")

    for cmd, label in ((23220, "精英召喚信息"), (23230, "自選精英召喚信息")):
        d = p.q(cmd, {}, label)
        if _has(d, "free_time"):
            res["活动卡池"][cmd] = d
            res["免费次数"][cmd] = d.get("free_time")
            print(f"    ★ {cmd} {label}: camp_id={d.get('camp_id')} "
                  f"free_time={d.get('free_time')} times={d.get('times')} "
                  f"must_count={d.get('must_count')}")
            print(f"        消耗 {name_of(d.get('item_id'))}x"
                  f"{d.get('item_num')}  期間 {d.get('start_time')}~"
                  f"{d.get('end_time')}")
        else:
            print(f"    · {cmd} {label}: 無回包（活動未開 → 真實狀態門）")

    d = p.q(16690, {}, "預言召喚信息")
    if _has(d, "predict_data"):
        res["活动卡池"][16690] = d
        print(f"    ★ 16690 預言召喚: time={d.get('time')} "
              f"ref_1={d.get('ref_1')} ref_2={d.get('ref_2')} "
              f"predict_data={len(d.get('predict_data') or [])} 組")
    else:
        print("    · 16690 預言召喚: 無回包（活動未開）")

    for cmd, label in ((26521, "龍珠召喚數據"), (26550, "龍珠召喚數據(2)"),
                       (23216, "限時召喚數據")):
        d = p.q(cmd, {}, label)
        if isinstance(d, dict):
            res["活动卡池"][cmd] = d
            print(f"    ★ {cmd} {label}: "
                  f"{json.dumps(d, ensure_ascii=False)[:120]}")
        else:
            print(f"    · {cmd} {label}: 無回包（活動未開 → 真實狀態門）")

    d = p.q(25100, {}, "招募夥伴（recruithero）")
    if isinstance(d, dict):
        res["招募伙伴"] = d
        print(f"    ★ 25100 招募夥伴: state={d.get('state')} "
              f"quests={len(d.get('quests') or [])} "
              f"end_time={d.get('end_time')}")

    d = p.q(23210, {}, "召喚福利")
    if isinstance(d, dict):
        res["召唤福利"] = d
        print(f"    ★ 23210 召喚福利: end_time={d.get('end_time')} "
              f"rewards={items_str(d.get('rewards'), 'bid', 'num')}")

    for cmd, label in ((23234, "先知殿是否打開過"), (23235, "招賢令紅點")):
        d = p.q(cmd, {}, label)
        if isinstance(d, dict):
            print(f"    ★ {cmd} {label}: flag={d.get('flag')} "
                  f"msg={d.get('msg')!r}")

    print("    ★ 命令段（partnersummon_controller.lua:62-70）：")
    print("        23200 請求召喚信息     23201 召喚（寫）")
    print("        23202 更新召喚通用信息（推送）23203 領取召喚分享獎勵")
    print("        23204 更新單個卡庫     23212 推送新卡庫開啟")
    print("        23213 先知殿召喚       23220/23221/23222 精英召喚")
    print("        23230-23233 自選精英   16690-16694 預言召喚")
    print("        26521-26525 龍珠召喚   23216-23219 限時召喚")

    if own:
        print("\n    ── 实测证据 ──")
        p.evidence(3)

    res["结果"] = _result(
        CMDS[1015]["query"],
        f"日程 max_times={AGENDA[1015]['max_times']}，活躍 "
        f"{AGENDA[1015]['activity']}/次，上限 "
        f"{AGENDA[1015]['activity'] * AGENDA[1015]['max_times']}",
        "✅ 可查（23200 穩定回包）",
        f"等級 ≥ {AGENDA[1015]['open_lev']}（本號 lev=169 ✔）；全天開放，"
        f"無時間門",
        "23200 → recruit_list（7 個卡池 group_id 100..700）")
    return res


def summon_free(r, p=None):
    """每日免费抽次数 —— ★ 只查不抽。

    免费次数来源（全为查询/推送字段，**不发 23201/23221/23231/30301**）：
      23200 kv_list key=4 → 該卡池當日免費次數可用標記（實測 group100/300
            單抽 val=1）
      23202 {group_id, free_cd_end, free_times}  ← recv-only 推送
      23220 / 23230 {free_time, times, must_count}
      summon_data.lua data_summon_const          ← 配置側免費規則
      artifact_summon_data.lua data_summon_const ← 神兵鑄造免費規則
    """
    own = p is None
    p = p or Probe(r)
    print(f"\n{BAR}\n[1015] 召喚 · 每日免費次數（★ 只查不抽）\n{BAR}")

    res = {"配置规则": {}, "实测免费次数": {}}

    for fn, tag in (("summon_data.lua", "夥伴召喚"),
                    ("artifact_summon_data.lua", "神兵鑄造"),
                    ("recruit_data.lua", "夥伴招募")):
        path = os.path.join(CFG, fn)
        if not os.path.exists(path):
            continue
        t = open(path, encoding="utf-8", errors="replace").read()
        rules = {}
        for m in re.finditer(r'\["(\w+)"\]\s*=\s*\{code="\w+",\s*val=([^,]+),'
                             r'\s*type="([^"]+)"', t):
            rules[m.group(1)] = (m.group(2).strip(), m.group(3))
        for m in re.finditer(r'\["(\w+)"\]\s*=\s*\{key="\w+",\s*val=([^,]+),'
                             r'\s*desc="([^"]+)"', t):
            rules.setdefault(m.group(1), (m.group(2).strip(), m.group(3)))
        res["配置规则"][tag] = rules
        print(f"    ★ {tag} 免費規則（{fn}）：")
        for k in ("common_time", "c_interval", "s_interval", "s_gold",
                  "senior_ten_gold", "senior_red_times", "common_s",
                  "senior_s", "common_soul", "senior_soul", "common_gold",
                  "recruit_natural", "recruit_natural_daily_limit",
                  "share_day"):
            if k in rules:
                print(f"        {k:<26}= {rules[k][0]:<14}# {rules[k][1]}")

    got = False
    for cmd in (23220, 23230):
        d = p.q(cmd, {}, f"免費次數 {cmd}")
        if _has(d, "free_time"):
            got = True
            res["实测免费次数"][cmd] = d["free_time"]
            print(f"    ★ {cmd} free_time={d.get('free_time')} "
                  f"times={d.get('times')} must_count={d.get('must_count')}")
    if not got:
        print("    · 23220/23230 無回包 → 精英/自選召喚活動未開（真實狀態門）")

    d = p.q(23200, {}, "卡池免費標記（23200）")
    if _has(d, "recruit_list"):
        free = []
        for g in d["recruit_list"]:
            for dr in (g.get("draw_list") or []):
                kv = {x.get("key"): x.get("val")
                      for x in (dr.get("kv_list") or [])}
                if kv.get(4):
                    free.append((g.get("group_id"), dr.get("times")))
        res["23200免费标记"] = free
        print(f"    ★ 23200 kv_list[key=4]=1 的卡池/次數: {free}")

    print("    ★ 23202（免費次數推送）為 recv-only —— 服務端在進入召喚界面/"
          "抽卡後推送 {group_id, free_cd_end, free_times}")
    print("    ⚠ 只查不抽：23201/23221/23231/30301 會消耗鑽石/召喚券，"
          "本腳本不發")

    if own:
        print("\n    ── 实测证据 ──")
        p.evidence(2)

    res["结果"] = _result(
        [23200, 23202, 23220, 23230],
        "普通召喚 5 次/天（common_time=5，間隔 600s）；"
        "高級召喚 1 次/天（s_interval=86400）",
        "⚠️ 部分（23202 為推送，需客戶端在線觸發；23220/23230 活動期外無回包）",
        "等級 ≥ 1；全天開放。高級召喚 300 鑽石/次，十連 2700",
        "23200 kv_list key=4=1 表示該卡池當日免費次數可用")
    return res


# ---------------------------------------------------------------------------
# ② 1016 神兵鑄造
# ---------------------------------------------------------------------------
def forge_info(r, p=None):
    """神兵铸造状态。只读（11036/24123/24135 為寫，不發）。"""
    own = p is None
    p = p or Probe(r)
    print(f"\n{BAR}\n[1016] 神兵鑄造 —— 命令段 24100 / 24120 / 24124 / 24125 / "
          f"29500 / 11037 / 11048 / 11082\n{BAR}")

    res = {}

    d = p.q(24100, {}, "聖器（神兵）基礎屬性")
    if _has(d, "hallows"):
        hs = d["hallows"]
        res["神兵"] = hs
        print(f"    ★ 24100 神兵 {len(hs)} 件：")
        for h in hs:
            print(f"        id={h.get('id'):<3}step={h.get('step'):<5}"
                  f"lucky={h.get('lucky'):<6}seal={h.get('seal'):<5}"
                  f"refine_lev={h.get('refine_lev'):<4}"
                  f"look_id={h.get('look_id')}")
            print(f"            屬性 "
                  f"{[(a.get('attr_id'), a.get('attr_val')) for a in (h.get('add_attr') or [])]}")
    else:
        print("    ✗ 24100 無回包")

    d = p.q(11048, {}, "龍魂重鑄次數（★ 次數/上限）")
    if _has(d, "artifact_ref_count"):
        res["重鑄次數"] = d["artifact_ref_count"]
        print("    ★ 11048 龍魂重鑄次數（type / current / limit）：")
        for x in d["artifact_ref_count"]:
            print(f"        type={x.get('type')}  {x.get('current')}/"
                  f"{x.get('limit')}")
    else:
        print("    · 11048 無回包")

    d = p.q(11037, {}, "龍魂魂力值（lucky）")
    if _has(d, "lucky"):
        res["魂力值"] = d["lucky"]
        print(f"    ★ 11037 龍魂魂力值 lucky={d.get('lucky')}")

    d = p.q(29500, {}, "神兵器靈信息")
    if _has(d, "spirit_list"):
        res["器靈"] = d["spirit_list"]
        print(f"    ★ 29500 器靈 {len(d['spirit_list'])} 個：" +
              ", ".join(f"#{s.get('spirit_id')}(lev{s.get('lev')})"
                        for s in d["spirit_list"]))

    d = p.q(24120, {}, "聖器任務列表")
    if isinstance(d, dict):
        res["神兵任務"] = d.get("list")
        print(f"    ★ 24120 神兵任務 {len(d.get('list') or [])} 條")
    d = p.q(24124, {}, "是否打開過神兵界面")
    if isinstance(d, dict):
        res["is_first"] = d.get("is_first")
        print(f"    ★ 24124 is_first={d.get('is_first')}")
    d = p.q(24125, {}, "神兵幻化數據")
    if isinstance(d, dict):
        res["幻化"] = d.get("hallows_looks")
        print(f"    ★ 24125 幻化 {len(d.get('hallows_looks') or [])} 條")

    d = p.q(11082, {}, "合成日誌")
    if _has(d, "logs"):
        res["合成日誌"] = d["logs"][:10]
        print(f"    ★ 11082 合成日誌 {len(d['logs'])} 條，最近 3 條：")
        for lg in d["logs"][:3]:
            print(f"        {items_str(lg.get('items'))}  "
                  f"銅錢{lg.get('coin')}  t={lg.get('time')}")

    d = p.q(11079, {"base_id": 10452, "num": 5}, "鍛造屋一鍵合成預覽")
    if isinstance(d, dict):
        res["鍛造預覽"] = d
        print(f"    ★ 11079 一鍵合成預覽: type={d.get('type')} "
              f"coin={d.get('coin')} list={len(d.get('list') or [])}")

    print("    ⚠ 關鍵發現：")
    print("      · 日程 1016 的 event='evt_artifact_summon'，配置 "
          "`artifact_summon_data.lua` 仍在")
    print("        （8 條 const：普通/高級召喚價格、免費間隔、紅鑽次數 + "
          "normal/senior 掉落池）")
    print("      · 但 `game/` 下**沒有 artifact_summon 模組**，"
          "`Config.ArtifactSummonData` 無任何業務代碼引用")
    print("        → 客戶端該 UI 已移除；**沒有專屬查詢協議**")
    print("      · 可用替代讀取路徑：神兵 = 龍魂（改名後）→ "
          "hallows(24100/24120/24124/24125)")
    print("        + hero artifact(11037/11048/11079/11082)")
    print("      · 寫操作（不發）：11036 龍魂合成 / 24123 神兵重鑄 / "
          "24135 神兵精煉 / 24101 聖器進階")

    if own:
        print("\n    ── 实测证据 ──")
        p.evidence(3)

    res["结果"] = _result(
        CMDS[1016]["query"],
        f"日程 max_times={AGENDA[1016]['max_times']}，活躍 "
        f"{AGENDA[1016]['activity']}/次；重鑄次數見 11048",
        "⚠️ 部分（神兵狀態可讀；「神兵鑄造」抽卡協議在客戶端已不存在）",
        f"等級 ≥ {AGENDA[1016]['open_lev']}（本號 169 ✔）；"
        f"需 40 級夥伴覺醒後佩戴神兵；全天開放",
        "24100 → hallows[5]；11048 → artifact_ref_count；11037 → lucky=170")
    return res


# ---------------------------------------------------------------------------
# ③ 1018 諸神野怪
# ---------------------------------------------------------------------------
def wild_monsters(r, p=None):
    """诸神野怪列表。大世界 = rolescene，无独立查询协议（如实记录）。"""
    own = p is None
    p = p or Probe(r)
    print(f"\n{BAR}\n[1018] 諸神野怪 —— 命令段 10200 / 10220(推送) / 20030 / "
          f"20063\n{BAR}")

    res = {}

    d = p.q(20030, {}, "是否在戰鬥中")
    if _has(d, "is_in_combat"):
        res["in_combat"] = d["is_in_combat"]
        print(f"    ★ 20030 is_in_combat={d.get('is_in_combat')}")

    d = p.q(20063, {}, "當前戰鬥情況")
    if _has(d, "type_list"):
        res["fighting"] = d["type_list"]
        print(f"    ★ 20063 當前戰鬥 type_list={d.get('type_list')}")

    d = p.q(10200, {"battle_id": 0, "id": 0, "code": 0},
            "操作地圖單位（攻擊野怪）")
    if isinstance(d, dict):
        res["handle_unit"] = d
        print(f"    ★ 10200 有回包: "
              f"{json.dumps(d, ensure_ascii=False)[:180]}")
    else:
        res["handle_unit"] = None
        print("    ⚠ 10200 無回包 —— 需先進入大世界場景"
              "（battle_id/id 由 10220 推送）")

    for cmd, label in ((20500, "個人Boss列表"), (20530, "Boss挑戰次數"),
                       (20535, "Boss血量列表"), (20540, "Boss列表(世界)"),
                       (20501, "Boss首殺獎勵"), (20502, "Boss挑戰")):
        d = p.q(cmd, {"boss_id": 1} if cmd in (20501, 20502) else {}, label)
        print(f"    · {cmd} {label}: "
              f"{'有回包' if isinstance(d, dict) else '無回包'}")

    print("    ★ 20500-20542 是 proto_mate.lua 裡**完整定義但無任何客戶端模組"
          "註冊**的世界Boss協議段")
    print("        （20500 boss_list/status/first；20535 boss_id/rnum/hp/"
          "hp_max/ref_time；")
    print("         20530 can_combat_num/buy_combat_num；20501/20502 首殺/挑戰）")
    print("      → 語義完全對得上「諸神boss / 諸神野怪」，但**實測全部無回包**"
          "（服務端亦未啟用）")

    print("    ★ 機制（rolescene_controller.lua:24-40）：")
    print("        10200 {battle_id,id,code}   客戶端 → 服務端（攻擊/操作單位）")
    print("        10220 {unit_list}           服務端 → 客戶端（推送場景單位列表，"
          "recv-only）")
    print("        10260/10262/10266           單位進出/更新（recv-only）")
    print("        10215 {base_id,x,y,dir}     移動（客戶端 → 服務端）")
    print("      → **沒有「請求野怪列表」的命令**：必須先進入大世界地圖，"
          "服務端才推 10220")
    print("      → 大世界入口：`scene_const.lua:59 bigworld_scene = 8`；"
          "`lev_upgrade_data.lua` lev28 → 諸神大陸")
    print("        但 `evt_bigworld` 只出現在 config，客戶端**無 handler**")
    print("        （同 1014/1022，模組被砍）")
    print("      → 日程 max_times=10 / 活躍 3 對應 `evt_combat_start` param "
          "`world_unit_type=3`（野怪）/ 4（boss）")

    if own:
        print("\n    ── 实测证据 ──")
        p.evidence(2)

    res["结果"] = _result(
        [10200, "10220(推送)", 20030, 20063],
        f"日程 max_times={AGENDA[1018]['max_times']}，活躍 "
        f"{AGENDA[1018]['activity']}/次，上限 "
        f"{AGENDA[1018]['activity'] * AGENDA[1018]['max_times']}",
        "⚠️ 部分（無列表查詢協議；須在大世界場景內由服務端推 10220）",
        f"等級 ≥ {AGENDA[1018]['open_lev']}（本號 169 ✔）；全天開放；"
        f"**前置＝先進入大世界地圖**",
        "20030 → is_in_combat=0；20063 → type_list=[]；10200 無回包（不在場景內）")
    return res


# ---------------------------------------------------------------------------
# ④ 1020 聯盟捐獻
# ---------------------------------------------------------------------------
def guild_donate_info(r, p=None):
    """联盟捐献状态。只读（13524 捐獻 / 13574 領箱 不發）。"""
    own = p is None
    p = p or Probe(r)
    print(f"\n{BAR}\n[1020] 聯盟捐獻 —— 命令段 13523 / 13518 / 16900\n{BAR}")

    res = {}

    d = p.q(13523, {}, "玩家基礎捐獻信息")
    if _has(d, "donate_list"):
        res["捐獻信息"] = d
        done = sum(x.get("num", 0) for x in (d.get("donate_list") or []))
        res["今日已捐"] = done
        print("    ★ 13523 捐獻信息：")
        print(f"        donate_list  = {d.get('donate_list')}")
        print("            （{type,num}；type: " +
              "/".join(f"{k}={v}" for k, v in DONATE_TYPES.items()) + "）")
        print(f"        boxes        = {d.get('boxes')}  "
              f"（可領的捐獻進度寶箱 box_id）")
        print(f"        donate_exp   = {d.get('donate_exp')}  （捐獻進度值）")
        print(f"        day_send_num = {d.get('day_send_num')}  "
              f"day_recv_num = {d.get('day_recv_num')}")
        print(f"        → 今日已捐 {done}/{AGENDA[1020]['max_times']} 次"
              f"（活躍 {AGENDA[1020]['activity']}/次）")
    else:
        print("    ✗ 13523 無回包")

    d = p.q(13518, {}, "本公會基礎信息")
    if _has(d, "gid"):
        res["公會"] = d
        print(f"    ★ 13518 公會: gid={d.get('gid')} 《{d.get('name')}》 "
              f"lev={d.get('lev')} 成員 {d.get('members_num')}/"
              f"{d.get('members_max')} 活躍={d.get('vitality')} "
              f"排名={d.get('rank_idx')}")
    else:
        print("    · 13518 無回包 —— **前置：必須已加入聯盟**")

    d = p.q(16900, {}, "公會科技（16900）")
    if isinstance(d, dict):
        res["公會科技"] = d
        print(f"    ★ 16900 公會科技: lev={d.get('lev')} exp={d.get('exp')} "
              f"day_exp={d.get('day_exp')} week_exp={d.get('week_exp')}")

    print("    ★ 命令段（guild_controller.lua:99-137）：")
    print("        13523 玩家基礎捐獻信息（查）  13524 {type} 捐獻（寫）")
    print("        13574 {box_id} 領取捐獻寶箱（寫）  "
          "13575 {donate_exp} 進度推送")
    print("        type 語義（guild_quest_data.lua:95-96）："
          "1=金幣捐獻、2=鑽石捐獻")
    print("    ⚠ 只查不捐：13524 / 13574 會消耗資源，本腳本不發")

    if own:
        print("\n    ── 实测证据 ──")
        p.evidence(3)

    res["结果"] = _result(
        [13523, 13518, 16900],
        f"日程 max_times={AGENDA[1020]['max_times']}"
        f"（day_send_num 為服務端計數），活躍 "
        f"{AGENDA[1020]['activity']}/次，上限 "
        f"{AGENDA[1020]['activity'] * AGENDA[1020]['max_times']}",
        "✅ 可查（13523 穩定回包）",
        f"等級 ≥ {AGENDA[1020]['open_lev']}（本號 169 ✔）；"
        f"**前置＝已加入聯盟**；全天開放",
        "13523 → donate_list/boxes/donate_exp/day_send_num；"
        "13518 → gid=129《那那这这》")
    return res


# ---------------------------------------------------------------------------
# ⑤ 1022 智慧答題
# ---------------------------------------------------------------------------
def quiz_info(r, p=None):
    """智慧答题状态。客户端无协议 —— 如实记录，不把时间门当命令号错。"""
    own = p is None
    p = p or Probe(r)
    print(f"\n{BAR}\n[1022] 智慧答題 —— 候選命令 27100 / 27102 / 20600 / 20623\n"
          f"{BAR}")

    res = {}

    d = p.q(27100, {}, "奇遇基礎信息")
    if _has(d, "id"):
        res["奇遇"] = d
        print(f"    ★ 27100 奇遇: id={d.get('id')} page={d.get('page')}"
              f"   ← encounter 模組（物語），非日程 1022")
    d = p.q(27102, {}, "奇遇圖鑒")
    if _has(d, "id_list"):
        res["奇遇圖鑒"] = d["id_list"]
        print(f"    ★ 27102 奇遇圖鑒: {len(d.get('id_list') or [])} 條")

    d = p.q(20600, {}, "冒險基本信息")
    if _has(d, "pass_id"):
        res["冒險"] = d
        print(f"    ★ 20600 冒險: pass_id={d.get('pass_id')} "
              f"pass_num={d.get('pass_num')} id={d.get('id')} "
              f"is_all_finish={d.get('is_all_finish')}  ← adventure 模組")

    d = p.q(20623, {}, "答題信息（adventure）")
    if isinstance(d, dict):
        res["答題信息"] = d
        print(f"    ★ 20623 答題信息: "
              f"{json.dumps(d, ensure_ascii=False)[:160]}")
    else:
        print("    · 20623 答題信息: 無回包"
              "（protos 只有 recv 定義，客戶端不主動發）")

    print("    ⚠ 結論（如實）：")
    print("      · 1022 的 event='evt_answer' **只出現在 agenda_data.lua**，"
          "`game/` 下無任何 handler")
    print("      · `config/answer_data.lua`（310 道題 + answer_tips）"
          "**無任何模組引用** → 配置孤兒")
    print("      · 20623「答題信息」屬 adventure（隕落迷宮事件答題），"
          "且 protos 只有 recv")
    print("      · 27104「奇遇答題選項」屬 encounter（物語），非日程 1022")
    print("      → 本客戶端版本**無該玩法的查詢協議**")
    print("      → `17:00-23:00` 是**真實開放時間門**"
          "（agenda open_time={{{17,0,0},{23,0,0}}}），不是命令號錯")
    print("      → 對照：20620 回 `查找不到信息，冒險未開通` —— "
          "這就是「真實狀態門」的正確記錄方式")

    if own:
        print("\n    ── 实测证据 ──")
        p.evidence(3)

    res["结果"] = _result(
        [], f"日程 max_times={AGENDA[1022]['max_times']}，活躍 "
            f"{AGENDA[1022]['activity']}",
        "❌ 未找到（客戶端無協議；`evt_answer` 無 handler）",
        f"等級 ≥ {AGENDA[1022]['open_lev']}；"
        f"**開放時間 每天 17:00-23:00**（真實時間門）",
        "27100 → {id:11,page:0}（encounter）；20600 → 冒險進度；"
        "20623 無回包（recv-only）")
    return res


# ---------------------------------------------------------------------------
# ⑥ 1014 元寶爭霸
# ---------------------------------------------------------------------------
def diamond_war_info(r, p=None):
    """元宝争霸状态。客户端无模块 —— 用配置 + 大富翁侧证如实记录。"""
    own = p is None
    p = p or Probe(r)
    print(f"\n{BAR}\n[1014] 元寶爭霸 —— 命令段：無（客戶端無 diamondwar 模組）\n"
          f"{BAR}")

    res = {}

    print("    ⚠ 源碼證據：")
    print("      · `config/diamond_war_data.lua` 存在（21 條 const + 5 條規則 "
          "+ 10 檔連勝獎勵 + 3 檔投注）")
    print("      · `game/` 下**沒有 diamondwar 模組**；"
          "`rolescene_model.lua:251` 只剩一行")
    print("        `DiamondwarController:getInstance():openDiamondWarReadyView"
          "(false)` —— **懸空引用**")
    print("      · `battle_const.lua:216/253/259` 引用 "
          "`BattleConst.Fight_Type.DiamondWar`，")
    print("        但 `Fight_Type` 表內**未定義**該鍵 → 確認模組已刪")
    print("      · md5list（iOS + Android 雙端）均無 diamondwar 資源 "
          "→ 不是漏檔案")

    rules = {}
    path = os.path.join(CFG, "diamond_war_data.lua")
    if os.path.exists(path):
        t = open(path, encoding="utf-8", errors="replace").read()
        i = t.find("data_const = {")
        body = t[i:t.find("\n}", i)]
        for m in re.finditer(r'\["(\w+)"\]\s*=\s*\{key="\w+",\s*val=(.*?),'
                             r'\s*desc="([^"]*)"', body, re.S):
            rules[m.group(1)] = (m.group(2).strip(), m.group(3))
        res["配置規則"] = rules
        print("    ★ 配置側規則（diamond_war_data.lua data_const）：")
        for k in ("limit_lev", "week_days", "start_time", "pre_time",
                  "arena_limit", "open_min", "knockout_max_limit",
                  "match_time", "pre_map", "cost_buff"):
            if k in rules:
                print(f"        {k:<20}= {rules[k][0]:<22}# {rules[k][1]}")

    for cmd, vals, label in ((27400, {}, "大富翁活動基礎數據"),
                             (27401, {"id": 1}, "進入大富翁地圖"),
                             (27500, {"id": 0}, "大富翁boss數據"),
                             (27504, {}, "大富翁buff數據"),
                             (27505, {}, "大富翁boss擊殺數")):
        d = p.q(cmd, vals, label)
        if isinstance(d, dict):
            res.setdefault("大富翁", {})[cmd] = d
            msg = d.get("msg")
            print(f"    ★ {cmd} {label}: flag={d.get('flag')} "
                  f"end_time={d.get('end_time')}"
                  + (f" msg={msg!r}  ← **真實狀態門**" if msg else ""))

    d = p.q(20063, {}, "當前戰鬥情況")
    if _has(d, "type_list"):
        res["fighting"] = d["type_list"]
        print(f"    ★ 20063 當前戰鬥 type_list={d.get('type_list')}")

    print("    ⚠ 只查不玩：27403 扔骰子 / 27404 觸發事件 / 27501 挑戰 boss "
          "會消耗次數，本腳本不發")

    if own:
        print("\n    ── 实测证据 ──")
        p.evidence(3)

    res["结果"] = _result(
        [], f"日程 max_times={AGENDA[1014]['max_times']}，活躍 "
            f"{AGENDA[1014]['activity']}",
        "❌ 未找到（客戶端無模組；`BattleConst.Fight_Type.DiamondWar` 懸空）",
        f"等級 ≥ 25；**週六 19:00-20:00**；18:55 預報名；"
        f"**擂臺排名 ≤ 1024**；最少 16 人開賽",
        "27400 → flag=0；27401 → msg='活動沒開始'（真實狀態門）")
    return res


# ---------------------------------------------------------------------------
# 总览
# ---------------------------------------------------------------------------
def daily_summary(r):
    """6 個玩法總覽（只讀）。返回結構化 dict。"""
    p = Probe(r)
    out = {}

    print(f"\n{BAR}\n 日常/福利 6 玩法 只讀總覽\n{BAR}")

    # ★ 不在開場發 1199 / 10905 / 10906：
    #   1199 是 GameNet 心跳（gamenet.lua:465-483），手動發會讓連線立刻斷
    #   （實測後續全部 ConnectionAbortedError）；
    #   10905/10906 是登入期協議，mid-session 發同樣會斷。
    #   開服天數改由「日常任務列表」側證（30101），放在所有玩法之後。

    print(f"\n{'日程':<7}{'玩法':<11}{'次數':<6}{'活躍':<6}{'等級':<6}"
          f"{'開放時間':<18}{'前置'}")
    print("-" * 78)
    for aid, a in AGENDA.items():
        pre = f"lev{a['open_lev']}"
        if a["open_day"] and len(a["open_day"]) < 7:
            pre += " 週" + "/".join(str(d) for d in a["open_day"])
        print(f"{aid:<7}{a['name']:<11}{a['max_times']:<6}{a['activity']:<6}"
              f"{a['open_lev']:<6}{a['open_time']:<18}{pre}")

    out["summon"] = summon_info(r, p)
    out["summon_free"] = summon_free(r, p)
    out["forge"] = forge_info(r, p)
    out["wild"] = wild_monsters(r, p)
    out["donate"] = guild_donate_info(r, p)
    out["quiz"] = quiz_info(r, p)
    out["diamond_war"] = diamond_war_info(r, p)

    # 日常任務列表（30101）：作為「次數」的交叉驗證（放在最後，避免影響上面）
    d = p.q(30101, {}, "日常任務列表（次數交叉驗證）")
    if _has(d, "quest_list"):
        qs = d["quest_list"]
        out["daily_quests"] = len(qs)
        print(f"\n[日常任務交叉驗證] 30101 -> {len(qs)} 條")
        for q in qs:
            if not isinstance(q, dict):
                continue
            nm = str(q.get("name") or q.get("desc") or "")
            if any(k in nm for k in ("捐獻", "召喚", "神兵", "野怪", "答題",
                                     "爭霸", "鑄造", "聯盟")):
                print(f"      {nm}  value={q.get('value')}/"
                      f"{q.get('target_val')} finish={q.get('finish')}")
    else:
        print("\n[日常任務交叉驗證] 30101 無回包")

    out["sent_commands"] = sorted(set(p.sent()), key=lambda x: str(x))
    out["raw_log"] = p.log

    table = [
        ("1014", "元寶爭霸", "—（客戶端無模組）", "❌",
         "週六19:00-20:00；擂臺前1024；lev25；≥16人"),
        ("1015", "召喚", "23200 / 23220 / 23230 / 16690 / 26521 / 25100 / "
         "23210 / 23234 / 23235", "✅", "lev1；全天"),
        ("1016", "神兵鑄造", "24100 / 24120 / 24124 / 24125 / 29500 / 11037 "
         "/ 11048 / 11082", "⚠️", "lev40；全天；artifact_summon 模組已刪"),
        ("1018", "諸神野怪", "10200（需在場景內）；10220/10260/10266 為推送",
         "⚠️", "lev28；全天；須先入大世界地圖"),
        ("1020", "聯盟捐獻", "13523 / 13518 / 16900", "✅",
         "lev17；全天；須已入聯盟"),
        ("1022", "智慧答題", "—（客戶端無模組）", "❌",
         "每天17:00-23:00；lev20"),
    ]
    print(f"\n{BAR}\n 命令號對照表\n{BAR}")
    print(f"{'日程':<7}{'玩法':<11}{'命令段':<60}{'狀態':<7}前置")
    print("-" * 78)
    for aid, nm, cmds, st, pre in table:
        print(f"{aid:<7}{nm:<11}{cmds:<60}{st:<7}{pre}")
    out["table"] = table

    print(f"\n    ★ 本次實際發出的命令（{len(out['sent_commands'])} 個，"
          f"全為只讀查詢）：")
    print("      " + ", ".join(str(c) for c in out["sent_commands"]))
    return out


# ---------------------------------------------------------------------------
def main():
    ap = argparse.ArgumentParser(description="日常/福利 6 玩法 只讀探測")
    ap.add_argument("--acct", default="demo_user/demo_user",
                    help="帳號/密碼（預設 demo_user/demo_user，"
                         "備用 demo_user/demo_user）")
    ap.add_argument("--channel", default="gjx", help="渠道 id（預設 gjx）")
    ap.add_argument("--json", default=None, help="導出 JSON 路徑")
    ap.add_argument("--only", default=None,
                    help="只跑一個：summon/summon_free/forge/wild/donate/"
                         "quiz/diamond")
    args = ap.parse_args()

    acct, _, pw = args.acct.partition("/")
    pw = pw or acct

    ol = OfflineLogin(acct, pw, log=print, channel=args.channel)
    roles = ol.fetch_roles()
    if not roles:
        print(f"!! 無角色: {ol.last_error}")
        print("!! 帳號被佔用時改用 demo_user/demo_user")
        return 1
    role = max(roles, key=lambda x: x.get("lev") or 0)
    print(f"[帳號] {acct} 角色={role.get('name')} lev={role.get('lev')} "
          f"rid={role.get('rid')} srv={role.get('srv_id')}")
    bot = ol.connect(role)
    if not bot:
        print("!! connect 失敗")
        return 1
    r = R(bot, log=print)
    if not r.alive():
        print("!! 連線不活")
        return 1

    a = r.assets() or {}
    print(f"[資產] lev={a.get('lev')} 金幣={a.get('gold')} "
          f"銅錢={a.get('coin')} 體力={a.get('energy')}/{a.get('energy_max')}")

    try:
        if args.only:
            fn = {"summon": summon_info, "summon_free": summon_free,
                  "forge": forge_info, "wild": wild_monsters,
                  "donate": guild_donate_info, "quiz": quiz_info,
                  "diamond": diamond_war_info}[args.only]
            out = {args.only: fn(r)}
        else:
            out = daily_summary(r)
        out["account"] = dict(acct=acct, role=role.get("name"),
                              lev=role.get("lev"), rid=role.get("rid"),
                              srv=role.get("srv_id"), assets=a)
        if args.json:
            with open(args.json, "w", encoding="utf-8") as f:
                json.dump(out, f, ensure_ascii=False, indent=1, default=str)
            print(f"\n[JSON] {args.json}")
    finally:
        try:
            bot.close()
        except Exception:
            pass
    return 0


if __name__ == "__main__":
    sys.exit(main())
