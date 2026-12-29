#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""probe_battle"""
import argparse
import json
import os
import re
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
if not getattr(sys, "frozen", False):
    sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")
except Exception:
    pass

SRC_LUA = os.environ.get("NVSHEN_SRC_LUA", r"..\src_lua")
CFG_DIR = os.path.join(SRC_LUA, "config")

# ------------------------------------------------------------------ 常量
# 战斗类型名（battle_const.lua: BattleConst.Fight_Type）—— 源码权威
FIGHT_TYPE_NAME = {
    0: "Nil（假戰鬥/家戰鬥）", 1: "Default", 2: "Arena 擂臺",
    3: "Darma 劇情副本", 4: "SingleBoss 個人Boss", 5: "WorldBoss 世界Boss",
    6: "Adventrue 官渡探險/隕落迷宮", 7: "StarTower 星命塔", 8: "PK 切磋",
    9: "GuildDun 聯盟副本", 10: "Champion 冠軍聯賽", 11: "Endless 神將試煉",
    12: "SandybeachBossFight 沙灘爭奪戰", 13: "Escort 護送",
    14: "DungeonStone 寶石副本", 15: "Godbattle 眾神戰場",
    16: "GuildWar 聯盟戰", 17: "PrimusWar 榮耀神殿戰",
    18: "LadderWar 天梯爭霸", 21: "ExpeditFight 遠征",
    22: "YuanZhenFight 元宵活動", 23: "EliteMatchWar 精英賽",
    24: "EliteKingMatchWar 王者賽", 25: "ElementWar 赤壁之戰",
    26: "HeroTestWar 武將試玩", 27: "HeavenWar 祁山之戰",
    28: "CrossArenaWar 跨服競技", 29: "LimitExercise 試煉之境",
    30: "AdventrueMine 秘礦冒險", 31: "CrossChampion 跨服冠軍賽",
    32: "TermBegins 開學季關卡", 33: "TermBeginsBoss 開學季boss",
    34: "GuildSecretArea 聯盟秘境", 35: "Arean_Team 合縱連橫/組隊競技場",
    36: "Training_Camp 新手訓練營", 37: "Arenapeakchampion 巔峰對決",
    39: "YearMonsterWar 年獸活動", 40: "PlanesWar 位面戰鬥",
    41: "WhiteDayWar 女神試煉", 42: "AreanManyPeople 多人擂臺",
    43: "PractiseTower 演武場試練塔",
    101: "MonopolyWar_1 大富翁第1階段", 102: "MonopolyWar_2 大富翁第2階段",
    103: "MonopolyWar_3 大富翁第3階段", 104: "MonopolyWar_4 大富翁第4階段",
    105: "MonopolyBoss 大富翁boss",
}

# 通关录像类型（battle_drama_vedio_view.lua: Pass_Type）
REPLAY_KIND = {1: "最快通關", 2: "最低戰力通關", 3: "最近通關"}

# 录像大厅分类（vedio_const.lua: VedioConst.Tab_Index）
VIDEO_TAB = {
    1: "擂臺", 2: "冠軍賽", 3: "切磋", 4: "聯盟戰", 5: "天梯",
    6: "段位賽", 7: "九州紛爭(跨服冠軍)", 97: "新武將集錦", 98: "每週熱門",
}
# 个人录像类型（VedioConst.MyVedio_Type）
MY_VIDEO_TYPE = {1: "我自己的錄像記錄", 99: "我收藏的錄像記錄"}

# 战斗推送命令（battle_controller.lua: registerProtocals）
BATTLE_PUSH = {
    20000: "戰鬥場景/地圖（combat_type + combat_map）",
    20001: "csReadyFightStart 回包（準備戰鬥）",
    20002: "★ 回合開始數據（逐條傷害/血量）",
    20004: "★ 使用技能戰鬥播報（含 buff/summon）",
    20006: "★ 戰鬥結果（含 hurt_statistics 傷害統計）",
    20008: "退出戰鬥回包",
    20009: "跳過一隊回包",
    20013: "★ 戰鬥重連（重連時推全量開局數據）",
    20014: "戰鬥切磋請求回包",
    20015: "戰鬥切磋返回",
    20016: "戰鬥切磋同意",
    20019: "csRoundFightEnd 回包",
    20020: "下一波怪物（combat_type + objects）",
    20022: "戰鬥加速回包",
    20026: "csLoadMapFinish 回包",
    20027: "★★ 戰鬥真正初始化（隊伍/血量/技能全量）",
    20028: "重連準備好回包",
    20033: "切磋結算（含 def_name/replay_id/hurt_statistics）",
    20034: "切磋視頻分享回包",
    20036: "觀看跨服/回放錄像回包（成功後推 20000/20027/20002）",
    20060: "★ 查該戰鬥類型是否有進行中戰鬥",
    20061: "假播報戰鬥數據（combat_type + partner_list/wave_list）",
    20062: "跳過戰鬥回包",
    13016: "戰鬥計算信息（partner_hurt/hurt_statistics）",
}

# 战报 / 战斗日志
LOG_CMDS = [
    (20258, {}, "競技場「我的戰鬥日誌」"),
    (27255, {}, "組隊競技場 戰報日誌（arena_team_log）"),
    (27256, {"id": 1}, "組隊競技場 戰報個人日誌（arena_replay_infos）"),
    (29026, {}, "假日組隊 戰報日誌"),
    (29027, {"id": 1}, "多人擂臺 戰報個人日誌（replay_infos）"),
    (24310, {}, "天梯戰報（本服）"),
    (24311, {}, "天梯戰報（跨服）"),
    (24312, {}, "天梯戰報紅點 1"),
    (24313, {}, "天梯戰報紅點 2"),
    (24314, {}, "天梯戰報紅點 3"),
]

# 全量战斗类型（battle_const.lua 有名字的，用于扫 20060）
ONGOING_SCAN = sorted(FIGHT_TYPE_NAME)


# ------------------------------------------------------------------ Lua 配置解析
def _brace_span(text, start):
    """从 text[start] == '{' 起做括号配对，返回 (i_open, i_close)。"""
    i = text.index("{", start)
    depth = 0
    in_s = None
    j = i
    while j < len(text):
        c = text[j]
        if in_s:
            if c == "\\":
                j += 2
                continue
            if c == in_s:
                in_s = None
        elif c in "\"'":
            in_s = c
        elif c == "[" and text[j:j + 2] == "[[":
            k = text.find("]]", j)
            if k < 0:
                break
            j = k + 1
        elif c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
            if depth == 0:
                return i, j
        j += 1
    raise ValueError("括号不配对")


def _top_entries(body):
    """把 `{...}` 的**内层**按顶层逗号切开（尊重 {} "" '' [[]] ）。"""
    out = []
    depth = 0
    in_s = None
    cur = []
    j = 0
    while j < len(body):
        c = body[j]
        if in_s:
            cur.append(c)
            if c == "\\":
                if j + 1 < len(body):
                    cur.append(body[j + 1])
                    j += 2
                    continue
            elif c == in_s:
                in_s = None
        elif c in "\"'":
            in_s = c
            cur.append(c)
        elif c == "[" and body[j:j + 2] == "[[":
            k = body.find("]]", j)
            if k < 0:
                cur.append(c)
            else:
                cur.append(body[j:k + 2])
                j = k + 2
                continue
        elif c == "{":
            depth += 1
            cur.append(c)
        elif c == "}":
            depth -= 1
            cur.append(c)
        elif c == "," and depth == 0:
            out.append("".join(cur).strip())
            cur = []
        else:
            cur.append(c)
        j += 1
    if "".join(cur).strip():
        out.append("".join(cur).strip())
    return [x for x in out if x]


def _kv(entry):
    """`type=3, des="劇情副本", from={{1}}` → dict（值保留原文）。"""
    entry = entry.strip()
    if entry.startswith("{") and entry.endswith("}"):
        entry = entry[1:-1]
    d = {}
    for part in _top_entries(entry):
        m = re.match(r'^\s*\[?"?([\w\u4e00-\u9fff]+)"?\]?\s*=\s*(.+)$', part,
                     re.S)
        if m:
            d[m.group(1)] = m.group(2).strip()
    return d


def lua_table(path, expr):
    """取 `expr = { ... }` 的所有顶层 `[key] = { ... }` 条目 → {key: raw_dict}。"""
    text = open(path, encoding="utf-8", errors="replace").read()
    m = re.search(re.escape(expr) + r"\s*=\s*\{", text)
    if not m:
        return {}
    i, j = _brace_span(text, m.end() - 1)
    body = text[i + 1:j]
    out = {}
    for ent in _top_entries(body):
        mm = re.match(r'^\[?"?([\w\u4e00-\u9fff]+)"?\]?\s*=\s*(\{.*\})$', ent,
                      re.S)
        if not mm:
            continue
        out[mm.group(1)] = _kv(mm.group(2)[1:-1])
    return out


def _num(v, default=0):
    try:
        return int(str(v).strip().strip('"').strip("'"))
    except Exception:
        return default


def _str(v):
    return str(v).strip().strip('"').strip("'")


def _bool(v):
    return _str(v).lower() == "true"


# ------------------------------------------------------------------ 战斗类型表
def battle_types():
    """战斗类型表（combat_type_data.lua data_fight_list）。

    → {type: {des, max_partner_num, max_time, max_action_count, is_pvp,
              is_skip, need_enter_combat, is_guild_pvp, can_revive,
              can_add_hp, start_effect, from, name}}
    """
    path = os.path.join(CFG_DIR, "combat_type_data.lua")
    if not os.path.exists(path):
        return {}
    raw = lua_table(path, "Config.CombatTypeData.data_fight_list")
    out = {}
    for k, v in raw.items():
        t = _num(v.get("type"), _num(k))
        out[t] = {
            "type": t,
            "des": _str(v.get("des", "")),
            "name": FIGHT_TYPE_NAME.get(t, _str(v.get("des", ""))),
            "max_partner_num": _num(v.get("max_partner_num")),
            "max_time": _num(v.get("max_time")),
            "max_action_count": _num(v.get("max_action_count")),
            "is_pvp": _num(v.get("is_pvp")),
            "is_skip": _bool(v.get("is_skip")),
            "need_enter_combat": _num(v.get("need_enter_combat")),
            "is_guild_pvp": _num(v.get("is_guild_pvp")),
            "can_revive": _bool(v.get("can_revive")),
            "can_add_hp": _bool(v.get("can_add_hp")),
            "start_effect": _str(v.get("start_effect", "")),
            "from": v.get("from", "{}"),
        }
    return out


def combat_const():
    """combat_type_data.lua data_const（pk 超時等）。"""
    return lua_table(os.path.join(CFG_DIR, "combat_type_data.lua"),
                     "Config.CombatTypeData.data_const")


def combat_speed():
    """combat_type_data.lua data_combat_speed（战斗加速档位/等级限制）。"""
    return lua_table(os.path.join(CFG_DIR, "combat_type_data.lua"),
                     "Config.CombatTypeData.data_combat_speed")


# ------------------------------------------------------------------ 网络探测
def _js(d, n=400):
    if d is None:
        return "无回包"
    return json.dumps(d, ensure_ascii=False)[:n]


def ongoing(r, types=None, secs=3.0):
    """扫「进行中的战斗」。

    对每个战斗类型发 `20060 {combat_type}`；回包 `type == 0` = 没有进行中的战斗。

    → {"scanned": n, "busy": [{combat_type, name, type}], "unknown": [ct...],
       "raw": {ct: resp}}
    """
    types = types or ONGOING_SCAN
    busy, unknown, raw = [], [], {}
    for ct in types:
        d = r.send(20060, {"combat_type": ct}, secs=secs)
        raw[ct] = d
        if d is None:
            unknown.append(ct)
            continue
        t = d.get("type")
        if t:  # type != 0 → 有进行中的战斗
            busy.append({"combat_type": ct,
                         "name": FIGHT_TYPE_NAME.get(ct, "?"),
                         "type": t,
                         "combat_type_back": d.get("combat_type")})
        time.sleep(0.1)
    return {"scanned": len(types), "busy": busy, "unknown": unknown,
            "raw": raw}


def replay(r, dun_id, secs=7.0):
    """13015 通关录像（剧情副本）。

    → [{rid, sid, name, face_id, power, time, repaly_id, type, kind}, ...]
      最多 3 条：type 1=最快通關 2=最低戰力通關 3=最近通關
    """
    d = r.send(13015, {"dun_id": int(dun_id)}, secs=secs)
    logs = (d or {}).get("dungeon_replay_log") or []
    out = []
    for x in logs:
        y = dict(x)
        y["kind"] = REPLAY_KIND.get(x.get("type"), "?")
        out.append(y)
    return out


def drama_progress(r, secs=6.0):
    """13000 剧情副本进度（拿 max_dun_id，供 replay 用）。"""
    return r.send(13000, {}, secs=secs)


def my_videos(r, type_=1, secs=6.0):
    """19901 我的录像。type 1=我的记录 99=我的收藏。"""
    d = r.send(19901, {"type": int(type_)}, secs=secs)
    return ((d or {}).get("replay_list") or [])


def video_hall(r, tab=1, cond_type=0, start=1, num=3, secs=6.0):
    """19902 录像大厅。tab 见 VIDEO_TAB。"""
    d = r.send(19902, {"type": int(tab), "cond_type": int(cond_type),
                       "start": int(start), "num": int(num)}, secs=secs)
    return d


def video_detail(r, replay_id, srv_id, type_=0, channel=0, hall_srv_id="",
                 secs=6.0):
    """19908 录像详情（单条，结构同 19902 的 replay_list 元素）。"""
    return r.send(19908, {"replay_id": int(replay_id), "srv_id": srv_id,
                          "type": int(type_), "channel": int(channel),
                          "hall_srv_id": hall_srv_id}, secs=secs)


def today_like(r, secs=5.0):
    """19906 今日点赞数。"""
    return r.send(19906, {}, secs=secs)


def watch(r, replay_id, replay_srv_id, wait=18.0):
    """20036 观看/回放录像 —— 服务端会重推 20000/20027/20002/20004。

    ★ 只读：不消耗次数、不改状态（客户端里它同时负责"回放"和"观战"）。
    ★ 需要传**自己服的 srv_id**（大厅录像）或录像的 a_srv_id（天梯/分享）。
    返回 (resp_20036, {cmd: resp})  —— 二次调用会得到「已經在觀看錄像中」。
    """
    cli = r.bot.cli
    cli.send(20036, {"replay_id": int(replay_id),
                     "replay_srv_id": replay_srv_id})
    got = {}
    t0 = time.time()
    last_new = time.time()
    while time.time() - t0 < wait:
        n_before = len(got)
        for c, d in cli.pump(seconds=1.5, quiet_break=1.0):
            got.setdefault(c, d)
        if len(got) > n_before:
            last_new = time.time()
        if 20036 in got and 20027 in got and 20002 in got:
            break
        # 已经拿到开局数据且 4 秒没有新推送 → 收工
        if 20027 in got and time.time() - last_new > 4.0:
            break
    return got.get(20036), got


def battle_logs(r, secs=5.0):
    """战报/战斗日志汇总（27255/27256/24310/24311/20258/29026/29027）。"""
    out = {}
    for cmd, vals, note in LOG_CMDS:
        d = r.send(cmd, vals, secs=secs)
        out[cmd] = {"note": note, "vals": vals, "resp": d}
        time.sleep(0.2)
    return out


def parse_report(entry):
    """把录像/战报的一条 replay 记录解析成「战斗面板」可直接渲染的结构。

    输入：19901/19902/19908/13015 的单条记录（或 27256 的 arena_replay_infos）。
    输出：
        {id, combat_type, round, time, ret,
         left:  {name, srv_id, rid, lev, face, power, partners:[{pos,bid,hp,hp_max,dps,be_hurt,cure}]},
         right: {...}}
    """
    def side(pfx, a_plist=None):
        pl = entry.get(pfx + "_plist") or a_plist or []
        return {
            "name": entry.get(pfx + "_name") or entry.get(pfx + "_rid"),
            "srv_id": entry.get(pfx + "_srv_id"),
            "rid": entry.get(pfx + "_rid"),
            "lev": entry.get(pfx + "_lev"),
            "face": entry.get(pfx + "_face") or entry.get(pfx + "_face_id"),
            "power": entry.get(pfx + "_power"),
            "rank": entry.get(pfx + "_rank"),
            "formation_type": entry.get(pfx + "_formation_type"),
            "camp_type": entry.get(pfx + "_camp_type"),
            "end_hp": entry.get(pfx + "_end_hp"),
            "partners": [{
                "pos": p.get("pos"), "bid": p.get("bid"), "lev": p.get("lev"),
                "star": p.get("star"), "power": p.get("power"),
                "hp": p.get("hp"), "hp_max": p.get("hp_max"),
                "dps": p.get("dps"), "be_hurt": p.get("be_hurt"),
                "cure": p.get("cure"),
                "hp_pct": (round(100.0 * (p.get("hp") or 0) /
                                 (p.get("hp_max") or 1), 1)
                           if p.get("hp_max") else None),
            } for p in pl],
        }

    return {
        "id": entry.get("id") or entry.get("repaly_id") or entry.get("replay_id"),
        "combat_type": entry.get("combat_type"),
        "name": entry.get("name"),
        "round": entry.get("round"),
        "time": entry.get("time"),
        "ret": entry.get("ret"),
        "like": entry.get("like"), "share": entry.get("share"),
        "play": entry.get("play"),
        "left": side("a"),
        "right": side("b", entry.get("b_plist")),
        "kind": REPLAY_KIND.get(entry.get("type")),
    }


def parse_battle_objects(resp_20027):
    """把 20027 的 objects[] 归成左右两队（group 1 / group 2）。

    → {"combat_type":n, "formation":[...], "groups": {1:[obj...], 2:[...]},
       "team": {"1": [{pos,bid,name,hp,hp_max,pct}...]}}
    """
    if not isinstance(resp_20027, dict):
        return {}
    groups = {}
    for o in (resp_20027.get("objects") or []):
        groups.setdefault(o.get("group"), []).append(o)
    team = {}
    for g, objs in groups.items():
        team[str(g)] = [{
            "pos": o.get("pos"), "object_bid": o.get("object_bid"),
            "object_id": o.get("object_id"),
            "name": o.get("object_name"), "lev": o.get("lev"),
            "star": o.get("star"), "camp_type": o.get("camp_type"),
            "career": o.get("career"),
            "hp": o.get("hp"), "hp_max": o.get("hp_max"),
            "hp_pct": (round(100.0 * (o.get("hp") or 0) /
                             (o.get("hp_max") or 1), 1)
                       if o.get("hp_max") else None),
            "owner_id": o.get("owner_id"),
            "skills": [s.get("skill_bid") for s in (o.get("skills") or [])],
        } for o in sorted(objs, key=lambda x: x.get("pos") or 0)]
    return {"combat_type": resp_20027.get("combat_type"),
            "formation": resp_20027.get("formation"),
            "current_wave": resp_20027.get("current_wave"),
            "total_wave": resp_20027.get("total_wave"),
            "groups": groups, "team": team}


def parse_round(resp_20002):
    """把 20002/20004 的 skill_plays 摊平成「战斗日志」行。"""
    rows = []
    for sp in ((resp_20002 or {}).get("skill_plays") or []):
        for ep in (sp.get("effect_play") or []):
            rows.append({
                "order": ep.get("order"),
                "actor": ep.get("actor"), "target": ep.get("target"),
                "skill_bid": sp.get("skill_bid"),
                "effect_bid": ep.get("effect_bid"),
                "is_crit": ep.get("is_crit"),
                "hp_changed": ep.get("hp_changed"),
                "hp": ep.get("hp"),
                "is_dead": ep.get("is_dead"),
                "buffs": [(b.get("buff_bid"), b.get("remain_round"))
                          for b in (ep.get("buff_list") or [])],
                "summons": [s.get("object_name")
                            for s in (ep.get("summon_list") or [])],
                "talk": sp.get("talk_content") or "",
            })
    return rows


# ------------------------------------------------------------------ 主流程
def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--types", action="store_true", help="只打战斗类型表（离线）")
    ap.add_argument("--ongoing", action="store_true")
    ap.add_argument("--replay", type=int, metavar="DUN_ID")
    ap.add_argument("--hall", action="store_true")
    ap.add_argument("--watch", nargs=2, metavar=("REPLAY_ID", "SRV_ID"))
    ap.add_argument("--logs", action="store_true")
    ap.add_argument("--account", default="demo_user")
    ap.add_argument("--password", default="demo_user")
    ap.add_argument("--channel", default="h365")
    ap.add_argument("--json", default="")
    a = ap.parse_args()

    if a.types or not any([a.ongoing, a.replay, a.hall, a.watch, a.logs]):
        print("=" * 78)
        print("战斗类型表（combat_type_data.lua data_fight_list）")
        print("=" * 78)
        bt = battle_types()
        print(f"  共 {len(bt)} 条")
        for t in sorted(bt):
            v = bt[t]
            print(f"  [{t:>3}] {v['des']:<18} 人數={v['max_partner_num']} "
                  f"回合={v['max_action_count']:<3} PvP={v['is_pvp']} "
                  f"跳過={int(v['is_skip'])} 時限={v['max_time']}s")
        print(f"\n  样例前 3 条原始：")
        for t in sorted(bt)[:3]:
            print(f"    {t}: {json.dumps(bt[t], ensure_ascii=False)[:200]}")
        print(f"\n  data_const: "
              f"{json.dumps(combat_const(), ensure_ascii=False)[:300]}")
        print(f"  data_combat_speed: "
              f"{json.dumps(combat_speed(), ensure_ascii=False)[:200]}")
        if a.types:
            return

    from offline_login3 import OfflineLogin
    from get_100 import R

    ol = OfflineLogin(a.account, a.password, log=print, channel=a.channel)
    roles = ol.fetch_roles()
    if not roles:
        print("!! 没有角色:", ol.last_error)
        return
    top = max(roles, key=lambda x: x.get("lev") or 0)
    bot = ol.connect(top)
    if not bot:
        print("!! 进服失败")
        return
    r = R(bot, log=print)
    mysrv = top.get("srv_id")
    print(f"\n=== 已进服 {top.get('name')} lev={top.get('lev')} srv={mysrv} ===\n")
    result = {}

    try:
        if a.ongoing or not any([a.replay, a.hall, a.watch, a.logs]):
            print("=" * 78)
            print("① 进行中战斗 —— 20060 {combat_type}  (type==0 ⇒ 无战斗)")
            print("=" * 78)
            og = ongoing(r)
            result["ongoing"] = og
            print(f"  扫描 {og['scanned']} 个战斗类型")
            if og["busy"]:
                for b in og["busy"]:
                    print(f"  ★ 进行中: combat_type={b['combat_type']} "
                          f"({b['name']}) type={b['type']}")
            else:
                print("  ⇒ 当前没有进行中的战斗（全部 type=0）")
            if og["unknown"]:
                print(f"  ⚠️ 无回包类型: {og['unknown']}")
            print("  实测证据（前 5 条原始回包）:")
            for ct in sorted(og["raw"])[:5]:
                print(f"    20060 {{combat_type:{ct}}} -> "
                      f"{_js(og['raw'][ct], 120)}")

        if a.replay or not any([a.ongoing, a.hall, a.watch, a.logs]):
            print("\n" + "=" * 78)
            print("② 通关录像 —— 13015 {dun_id}")
            print("=" * 78)
            d = drama_progress(r)
            dun = a.replay or (d or {}).get("max_dun_id")
            print(f"  13000 -> dun_id={(d or {}).get('dun_id')} "
                  f"max_dun_id={(d or {}).get('max_dun_id')}")
            print(f"  取 dun_id={dun}")
            reps = replay(r, dun)
            result["replay"] = {"dun_id": dun, "list": reps}
            if not reps:
                print("  ⇒ 该关卡无通关录像（回包 dungeon_replay_log 为空）")
            for x in reps:
                print(f"  [{x.get('type')} {x.get('kind')}] "
                      f"{x.get('name')}@{x.get('sid')} "
                      f"power={x.get('power')} 用時={x.get('time')}s "
                      f"repaly_id={x.get('repaly_id')}")
            raw = {"dungeon_replay_log": reps} if reps else None
            print(f"  原始回包: {_js(raw, 500)}")

        if a.hall or not any([a.ongoing, a.replay, a.watch, a.logs]):
            print("\n" + "=" * 78)
            print("③ 录像大厅 —— 19902（★ 双方头像/战力/每个伙伴血条）")
            print("=" * 78)
            hall_all = {}
            for tab in (1, 2, 3, 4, 5, 7, 97, 98):
                d = video_hall(r, tab=tab, num=2)
                hall_all[tab] = d
                rl = (d or {}).get("replay_list") or []
                print(f"  19902 type={tab:<3}({VIDEO_TAB.get(tab,'?'):<12}) "
                      f"len={(d or {}).get('len')} 返回={len(rl)} 条")
                for x in rl[:2]:
                    print(f"      #{x.get('id')} ct={x.get('combat_type')} "
                          f"round={x.get('round')} "
                          f"A={x.get('a_name')}@{x.get('a_srv_id')}"
                          f"(pow {x.get('a_power')}) vs "
                          f"B={x.get('b_name')}@{x.get('b_srv_id')}"
                          f"(pow {x.get('b_power')}) ret={x.get('ret')}")
            result["hall"] = {str(k): v for k, v in hall_all.items()}

            print("\n  19901 我的录像")
            for t in (1, 99):
                rl = my_videos(r, t)
                print(f"    19901 type={t}({MY_VIDEO_TYPE.get(t,'?')}) "
                      f"-> {len(rl)} 条")
                result.setdefault("my_videos", {})[str(t)] = rl

            d1 = video_hall(r, tab=1, num=1)
            rl = (d1 or {}).get("replay_list") or []
            if rl:
                x = rl[0]
                print(f"\n  19908 录像详情 id={x['id']} srv={mysrv}")
                det = video_detail(r, x["id"], mysrv)
                result["video_detail"] = det
                print(f"    -> {_js(det, 400)}")
                p = parse_report(det or x)
                print(f"    ★ 面板渲染: {p['left']['name']}"
                      f"({p['left']['power']}) vs {p['right']['name']}"
                      f"({p['right']['power']})")
                for s, tag in (("left", "左"), ("right", "右")):
                    print(f"      {tag}队 {p[s]['name']}:")
                    for m in p[s]["partners"][:6]:
                        print(f"        pos{m['pos']:>2} bid={m['bid']:<6} "
                              f"lev={m['lev']:<4} hp={m['hp']}/{m['hp_max']}"
                              f" ({m['hp_pct']}%) dps={m['dps']} "
                              f"be_hurt={m['be_hurt']} cure={m['cure']}")
            d6 = today_like(r)
            print(f"\n  19906 今日点赞 -> {_js(d6, 120)}")
            result["today_like"] = d6

        if a.watch:
            rid, srv = int(a.watch[0]), a.watch[1]
            print("\n" + "=" * 78)
            print(f"④ 回放录像 —— 20036 {{replay_id:{rid}, "
                  f"replay_srv_id:'{srv}'}}")
            print("=" * 78)
            resp, got = watch(r, rid, srv)
            result["watch"] = {"replay_id": rid, "srv_id": srv,
                               "resp": resp,
                               "pushed": sorted([c for c in got
                                                 if isinstance(c, int)])}
            print(f"  20036 -> {_js(resp, 200)}")
            print(f"  收到推送: {result['watch']['pushed']}")
            for c in sorted([k for k in got if isinstance(k, int)]):
                note = BATTLE_PUSH.get(c, "?")
                print(f"    ★ {c} {note}  len="
                      f"{len(json.dumps(got[c], ensure_ascii=False))}")
            if 20027 in got:
                t = parse_battle_objects(got[20027])
                print(f"\n  === 20027 开局面板（combat_type="
                      f"{t.get('combat_type')}，"
                      f"wave {t.get('current_wave')}/{t.get('total_wave')}）===")
                for g in sorted(t["team"], key=str):
                    print(f"    group {g}:")
                    for m in t["team"][g]:
                        print(f"      pos{m['pos']:>3} {m['name']:<10} "
                              f"bid={m['object_bid']:<6} lev={m['lev']:<4} "
                              f"★{m['star']:<3} hp={m['hp']}/{m['hp_max']} "
                              f"({m['hp_pct']}%) owner={m['owner_id']}")
            if 20002 in got:
                rows = parse_round(got[20002])
                print(f"\n  === 20002 回合播报（{len(rows)} 条 effect）===")
                for x in rows[:12]:
                    print(f"    #{x['order']:<3} actor={x['actor']:<3} "
                          f"target={x['target']:<3} skill={x['skill_bid']} "
                          f"hp_changed={x['hp_changed']} hp={x['hp']} "
                          f"dead={x['is_dead']} crit={x['is_crit']} "
                          f"buffs={x['buffs'][:2]}")
            if 20004 in got:
                rows = parse_round(got[20004])
                print(f"\n  === 20004 技能播报（{len(rows)} 条 effect）===")
                for x in rows[:8]:
                    print(f"    #{x['order']:<3} actor={x['actor']:<3} "
                          f"target={x['target']:<3} skill={x['skill_bid']} "
                          f"hp_changed={x['hp_changed']} dead={x['is_dead']}")

        if a.logs or not any([a.ongoing, a.replay, a.hall, a.watch]):
            print("\n" + "=" * 78)
            print("⑤ 战报 / 战斗日志")
            print("=" * 78)
            logs = battle_logs(r)
            result["logs"] = {str(k): v for k, v in logs.items()}
            for cmd, v in logs.items():
                d = v["resp"]
                if d is None:
                    print(f"  {cmd:<6} {v['note']:<28} -> 无回包")
                    continue
                keys = [k for k in d if isinstance(d.get(k), list)]
                cnt = {k: len(d[k]) for k in keys}
                print(f"  {cmd:<6} {v['note']:<28} -> {_js(d, 160)}"
                      + (f"  [列表: {cnt}]" if cnt else ""))
                if cmd in (27256,) and d.get("arena_replay_infos"):
                    x = d["arena_replay_infos"][0]
                    print(f"      ★ 战报详情样例: round={x.get('round')} "
                          f"ret={x.get('ret')} time={x.get('time')} "
                          f"A={x.get('a_power')} 剩余HP={x.get('a_end_hp')}% "
                          f"B={x.get('b_power')} 剩余HP={x.get('b_end_hp')}%")
                if cmd == 24311 and d.get("log_list"):
                    x = d["log_list"][0]
                    print(f"      ★ 天梯战报样例: {x.get('atk_name')}"
                          f"({x.get('atk_rank')}) vs {x.get('def_name')}"
                          f"({x.get('def_rank')}) ret={x.get('ret')} "
                          f"replay_id={x.get('replay_id')} time={x.get('time')}")
    finally:
        if a.json:
            json.dump(result, open(a.json, "w", encoding="utf-8"),
                      ensure_ascii=False, default=str, indent=1)
            print(f"\n已写 {a.json}")
        try:
            bot.close()
        except Exception:
            pass


if __name__ == "__main__":
    main()
