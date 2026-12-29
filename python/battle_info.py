#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""battle_info"""
import argparse
import json
import os
import re
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")
except Exception:
    pass

from paths import lua_config_path

CFG_DIR = os.path.dirname(lua_config_path("combat_type_data.lua"))
SRC_LUA = os.path.dirname(CFG_DIR)


# ============================================================================
# 一、常量（源码权威）
# ============================================================================
# battle_const.lua: BattleConst.Fight_Type —— 战斗类型 → 名字
FIGHT_TYPE_NAME = {
    0: "Nil（假戰鬥/掛機戰鬥）", 1: "Default", 2: "Arena 擂臺",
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

# battle_drama_vedio_view.lua: Pass_Type —— 13015 录像类型
REPLAY_KIND = {1: "最快通關", 2: "最低戰力通關", 3: "最近通關"}

# vedio_const.lua: VedioConst.Tab_Index —— 19902 录像大厅分类
VIDEO_TAB = {
    1: "擂臺", 2: "冠軍賽", 3: "切磋", 4: "聯盟戰", 5: "天梯",
    6: "段位賽", 7: "九州紛爭(跨服冠軍)", 97: "新武將集錦", 98: "每週熱門",
}
# vedio_const.lua: VedioConst.MyVedio_Type —— 19901
MY_VIDEO_TYPE = {1: "我自己的錄像記錄", 99: "我收藏的錄像記錄"}

# ★ 全部战斗相关推送协议（battle_controller.lua:116-143 + proto_mate.lua 收包定义）
BATTLE_PUSH = {
    20000: "戰鬥場景/地圖（combat_type + combat_map；無 handler，純推）",
    20001: "csReadyFightStart 回包（準備戰鬥）",
    20002: "★ 回合開始數據（逐條傷害/血量/死亡/buff）",
    20004: "★ 使用技能戰鬥播報（含 buff/summon）",
    20006: "★ 戰鬥結果（含 hurt_statistics 傷害統計）",
    20008: "退出戰鬥回包",
    20009: "跳過一隊回包",
    20013: "★ 戰鬥重連（重連時重推全量開局數據）",
    20014: "戰鬥切磋請求回包",
    20015: "戰鬥切磋返回",
    20016: "戰鬥切磋同意",
    20019: "csRoundFightEnd 回包",
    20020: "下一波怪物（combat_type + objects）",
    20022: "戰鬥加速回包",
    20026: "csLoadMapFinish 回包",
    20027: "★★ 戰鬥真正初始化（隊伍/血量/技能全量）",
    20028: "重連準備好回包",
    20030: "★ is_in_combat（服務端推）",
    20033: "切磋結算（含 def_name/replay_id/hurt_statistics）",
    20034: "切磋視頻分享回包",
    20036: "觀看/回放錄像回包（成功後重推 20000/20027/20002）",
    20060: "★ 查該戰鬥類型是否有進行中戰鬥",
    20061: "假播報戰鬥數據（挂機戰鬥：客戶端本地演算）",
    20062: "跳過戰鬥回包",
    20063: "★★ 服務端主動推「正在戰鬥的類型列表」type_list",
    25216: "★★ 服務端主動推「是否還有未完成的戰鬥」{combat_type, flag}",
    13016: "戰鬥計算信息（partner_hurt/hurt_statistics）",
}

# 本模块**绝不**发送的命令（会挑战/领奖/改状态/消耗资源）
FORBIDDEN = {
    19903: "點讚錄像", 19904: "收藏錄像", 19905: "取消收藏",
    20001: "準備戰鬥", 20009: "跳過一隊", 20022: "戰鬥加速",
    20028: "重連就緒", 20034: "分享切磋視頻", 20062: "跳過戰鬥",
    11212: "保存陣容", 25211: "保存陣容", 28611: "保存陣容",
    20605: "設置出戰",
}

# ★ 仅在**你自己用 20036 发起的回放**里发送（等价于客户端播录像，不改账号状态）
REPLAY_ACK = {
    20019: "csRoundFightEnd 回合播報完成（回合 ACK）",
    20005: "csSkillPlayEnd 技能播報完成（回合 ACK）",
}
REPLAY_EXIT = {
    20008: "csFightExit 退出戰鬥/觀看錄像（回放收尾，防止卡在『觀看錄像中』）",
}

# 战报 / 战斗日志命令（全部只读）
LOG_CMDS = [
    (20258, {}, "競技場「我的戰鬥日誌」"),
    (20222, {}, "競技場戰報（log_list）"),
    (27255, {}, "組隊競技場 戰報日誌（arena_team_log）"),
    (27256, {"id": 1}, "組隊競技場 戰報個人日誌（arena_replay_infos）"),
    (29026, {}, "假日組隊 戰報日誌（holiday_arena_team_log）"),
    (29027, {"id": 1}, "多人擂臺 戰報個人日誌（replay_infos）"),
    (24310, {}, "天梯戰報（本服）"),
    (24311, {}, "天梯戰報（跨服）"),
    (24312, {}, "天梯戰報紅點 1"),
    (24313, {}, "天梯戰報紅點 2"),
    (24314, {}, "天梯戰報紅點 3"),
    (25616, {"type": 1}, "跨服競技 挑戰記錄（arena_cluster_log）"),
    (24930, {"type": 1}, "精英賽 個人日誌（arena_elite_log）"),
]

# 全部战斗类型（扫 20060 用）
ONGOING_SCAN = sorted(FIGHT_TYPE_NAME)


def type_name(t):
    """战斗类型 → 中文名。

    优先 `battle_const.lua` 的英文枚举名；没有的（19/20 等）回落到
    `combat_type_data.lua` 的 `des` 中文字段。
    """
    try:
        t = int(t)
    except Exception:
        return str(t)
    if t in FIGHT_TYPE_NAME:
        return FIGHT_TYPE_NAME[t]
    v = types().get(t)
    if v and v.get("des"):
        return v["des"]
    return f"未知({t})"

# ============================================================================
# 二、Lua 配置解析（离线，供 types() 用）
# ============================================================================
def _brace_span(text, start):
    i = text.index("{", start)
    depth, in_s, j = 0, None, i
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
    out, depth, in_s, cur, j = [], 0, None, [], 0
    while j < len(body):
        c = body[j]
        if in_s:
            cur.append(c)
            if c == "\\" and j + 1 < len(body):
                cur.append(body[j + 1])
                j += 2
                continue
            if c == in_s:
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
    entry = entry.strip()
    if entry.startswith("{") and entry.endswith("}"):
        entry = entry[1:-1]
    d = {}
    for part in _top_entries(entry):
        m = re.match(r'^\s*\[?"?([\w\u4e00-\u9fff]+)"?\]?\s*=\s*(.+)$', part, re.S)
        if m:
            d[m.group(1)] = m.group(2).strip()
    return d


def lua_table(path, expr):
    """取 `expr = { ... }` 的所有顶层 `[key] = { ... }` 条目。"""
    if not os.path.exists(path):
        return {}
    with open(path, encoding="utf-8", errors="replace") as stream:
        text = stream.read()
    m = re.search(re.escape(expr) + r"\s*=\s*\{", text)
    if not m:
        return {}
    i, j = _brace_span(text, m.end() - 1)
    out = {}
    for ent in _top_entries(text[i + 1:j]):
        mm = re.match(r'^\[?"?([\w\u4e00-\u9fff]+)"?\]?\s*=\s*(\{.*\})$', ent, re.S)
        if mm:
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


# ---- 缓存（GUI 反复调用不重复读盘）----
_TYPES_CACHE = None


def types(force=False):
    """48 种战斗类型（combat_type_data.lua data_fight_list）+ 中文名。

    → {combat_type: {type, des, name, max_partner_num, max_time,
                     max_action_count, is_pvp, is_skip, need_enter_combat,
                     is_guild_pvp, can_revive, can_add_hp, start_effect, from}}
    """
    global _TYPES_CACHE
    if _TYPES_CACHE is not None and not force:
        return _TYPES_CACHE
    path = os.path.join(CFG_DIR, "combat_type_data.lua")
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
    _TYPES_CACHE = out
    return out


def combat_const():
    """combat_type_data.lua data_const（pk 超時等）。"""
    return lua_table(os.path.join(CFG_DIR, "combat_type_data.lua"),
                     "Config.CombatTypeData.data_const")


def combat_speed():
    """combat_type_data.lua data_combat_speed（战斗加速档位/等级限制）。"""
    return lua_table(os.path.join(CFG_DIR, "combat_type_data.lua"),
                     "Config.CombatTypeData.data_combat_speed")


# ============================================================================
# 三、我的阵容（复用 probe_formation）
# ============================================================================
def my_formation(r, mode="arena", **kw):
    """我的阵容 —— 复用 `probe_formation.Formation`。

    mode 见 probe_formation.MODES（arena/guildboss/startower/heaven/planes/
    labyrinth/endless/drama/... 共 46 个玩法）。

    → {"mode","label","formation_type","formation_name","hallows_id",
       "hallows_name","pos":[{"pos","partner_id","name"}...],"raw":{...}}
    """
    import probe_formation as PF
    f = PF.Formation(r, mode)
    d = f.query(**kw) or {}
    out = {
        "mode": mode,
        "label": f.info["label"],
        "kind": f.kind,
        "formation_type": d.get("formation_type"),
        "hallows_id": d.get("hallows_id"),
        "pos": [],
        "raw": d,
    }
    if f.kind == "heaven":
        out["formations"] = d.get("formations") or []
        out["formation_type"] = (out["formations"][0] or {}).get("formation_type") \
            if out["formations"] else None
    if f.kind == "adventure":
        out["pos"] = [{"pos": i + 1, "partner_id": p.get("partner_id"),
                       "bid": p.get("bid"),
                       "name": PF.partner_name(p.get("partner_id"), p.get("bid"))}
                      for i, p in enumerate(d.get("partners") or [])]
    else:
        src = d.get("pos_info") or []
        out["pos"] = [{"pos": p.get("pos"), "partner_id": p.get("id"),
                       "flag": p.get("flag"),
                       "name": PF.partner_name(p.get("id"))} for p in src]
    ft = out.get("formation_type")
    out["formation_name"] = PF.FORM_NAME.get(ft, ft)
    out["hallows_name"] = PF.HALLOWS.get(out.get("hallows_id"),
                                         out.get("hallows_id"))
    return out


def my_formations(r, modes=None, **kw):
    """批量查阵容（11213 一次拿多个玩法）。→ {mode: {...}}"""
    import probe_formation as PF
    modes = modes or ["arena", "guildboss", "startower", "endless", "drama",
                      "champion", "ladder", "godbattle"]
    out = {}
    common = [(m, PF.MODES[m]) for m in modes
              if m in PF.MODES and PF.MODES[m]["kind"] == "common"]
    if common:
        tl = [{"type": PF.MODES[m]["type"]} for m, _ in common]
        d = r.send(11213, {"type_list": tl}, secs=kw.get("secs", 8.0)) or {}
        # ★ 11213 回包 key 实测是 `info`（protos.json recv.11213 也是 info）
        got = {}
        for x in (d.get("info") or d.get("formation_list") or d.get("list") or []):
            got[x.get("type")] = x
        for m, info in common:
            raw = got.get(info["type"], {})
            out[m] = {
                "mode": m, "label": info["label"], "kind": "common",
                "formation_type": raw.get("formation_type"),
                "formation_name": PF.FORM_NAME.get(raw.get("formation_type")),
                "hallows_id": raw.get("hallows_id"),
                "hallows_name": PF.HALLOWS.get(raw.get("hallows_id")),
                "pos": [{"pos": p.get("pos"), "partner_id": p.get("id"),
                         "flag": p.get("flag"),
                         "name": PF.partner_name(p.get("id"))}
                        for p in (raw.get("pos_info") or [])],
                "raw": raw,
            }
        out["_11213_raw"] = d
    for m in modes:
        if m not in out and m in PF.MODES:
            out[m] = my_formation(r, m)
    return out


# ============================================================================
# 四、进行中的战斗
# ============================================================================
def in_combat(r, secs=5.0):
    """★ `20030 {}` → `{"is_in_combat": 0|1}` —— **最干净的「是否在战斗中」**。

    实测：空闲时 `{"is_in_combat": 0}`。
    这个命令**没有客户端 handler**（只有 proto_mate.lua 收包定义），
    说明它是给**脱机/工具**用的官方查询口，比 20060 逐类型扫便宜得多。

    → {"is_in_combat": 0|1, "raw": {...}}
    """
    d = r.send(20030, {}, secs=secs)
    return {"is_in_combat": (d or {}).get("is_in_combat"), "raw": d}


# 快扫用的短名单（覆盖所有「会占用角色状态」的 PvP/副本战斗）
QUICK_SCAN = [2, 3, 4, 5, 7, 8, 9, 10, 11, 15, 16, 17, 18, 27, 28, 31, 35, 37,
              42, 43]


def ongoing(r, types_=None, secs=2.0):
    """扫「进行中的战斗」—— `20060 {combat_type}`。

    ★ 判据（mainui_controller.lua:54-60）：回包 `type == 0` ⇒ 不存在戰鬥。
    ⚠️ **例外：`combat_type == 3`（劇情副本）永远不返回 type==0**
       （battle_controller.lua:817 原文「因為他不存在type==0的情況」）。
       实测 `20060{combat_type:3}` → `{"combat_type":3,"type":2}`，
       所以剧情副本的 `type` 字段**不能**当「在战斗中」用。
       → 全局判断请用 `in_combat(r)`（20030）。
    ⚠️ 全量 48 类型扫一遍实测约 **100 秒**（每条命令 ~2.2s）；
       想要快用 `ongoing(r, QUICK_SCAN)` 或先 `in_combat(r)`。

    → {"scanned", "busy":[{combat_type,name,type}], "unknown":[ct],
       "raw":{ct:resp}, "has_battle"}
    """
    types_ = types_ or ONGOING_SCAN
    busy, unknown, raw = [], [], {}
    for ct in types_:
        d = r.send(20060, {"combat_type": ct}, secs=secs)
        raw[ct] = d
        if d is None:
            unknown.append(ct)
            continue
        t = d.get("type")
        if t:
            busy.append({"combat_type": ct, "name": type_name(ct),
                         "type": t, "combat_type_back": d.get("combat_type"),
                         "reliable": ct != 3})
        time.sleep(0.05)
    return {"scanned": len(types_), "busy": busy, "unknown": unknown,
            "raw": raw, "has_battle": any(b["reliable"] for b in busy)}


def ongoing_types(r, secs=5.0):
    """`20063` 查「正在战斗的类型列表」（回包 `type_list`）。

    这是**服务端主动推送**的同一份数据；主动发一次可以立刻拿到当前快照。
    ★ 实测空闲时 → `{"type_list": []}`。

    → {"type_list":[{combat_type, name}], "raw": {...}}
    """
    d = r.send(20063, {}, secs=secs)
    tl = []
    for x in ((d or {}).get("type_list") or []):
        ct = x.get("combat_type")
        tl.append({"combat_type": ct, "name": type_name(ct)})
    return {"type_list": tl, "raw": d}


def ongoing_fast(r, secs=2.0):
    """★ GUI 推荐：**便宜的实时战斗状态** = 20030 + 20063（2 条命令）。

    实测 `ongoing()` 全量扫 48 类型要 **100 秒**，面板刷新用不起。
    这个只用 2 条命令：

    → {"in_combat": 0|1, "types":[{combat_type,name}], "raw_20030","raw_20063"}
    """
    ic = in_combat(r)
    ot = ongoing_types(r)
    return {"in_combat": ic.get("is_in_combat"),
            "types": ot["type_list"],
            "raw_20030": ic.get("raw"),
            "raw_20063": ot.get("raw")}


def listen_push(r, wait=6.0, cmds=None):
    """★ 被动监听**服务端主动推送**（不主动发任何命令）。

    收 BATTLE_PUSH 里的全部战斗协议。用于验证「服务端会不会主动推战斗过程」。

    → {"got": {cmd: resp}, "counts": {cmd: n}, "order": [(cmd, resp), ...]}
    """
    cli = r.bot.cli
    watch = set(cmds) if cmds else set(BATTLE_PUSH)
    got, counts, order = {}, {}, []
    t0 = time.time()
    while time.time() - t0 < wait:
        try:
            for c, d in cli.pump(seconds=1.0, quiet_break=0.6):
                if c in watch:
                    counts[c] = counts.get(c, 0) + 1
                    got.setdefault(c, d)
                    order.append((c, d))
        except Exception:
            break
    return {"got": got, "counts": counts, "order": order,
            "waited": round(time.time() - t0, 2)}


# ============================================================================
# 五、录像（13015 / 19901 / 19902 / 19908）
# ============================================================================
def drama_progress(r, secs=6.0):
    """13000 剧情副本进度（拿 max_dun_id）。"""
    return r.send(13000, {}, secs=secs)


def replay_list(r, dun_id=None, secs=7.0):
    """`13015 {dun_id}` 某关通关录像列表。

    dun_id=None 时自动用 13000 的 max_dun_id。

    → [{"rid","sid","name","face_id","power","time","repaly_id","type","kind"}]
      最多 3 条：type 1=最快通關 2=最低戰力通關 3=最近通關
    """
    if dun_id is None:
        d = drama_progress(r)
        dun_id = (d or {}).get("max_dun_id")
    if not dun_id:
        return []
    d = r.send(13015, {"dun_id": int(dun_id)}, secs=secs)
    out = []
    for x in ((d or {}).get("dungeon_replay_log") or []):
        y = dict(x)
        y["kind"] = REPLAY_KIND.get(x.get("type"), "?")
        out.append(y)
    return out


def my_videos(r, type_=1, secs=6.0):
    """`19901 {type}` 我的录像。1=我的记录 99=我的收藏。"""
    d = r.send(19901, {"type": int(type_)}, secs=secs)
    return ((d or {}).get("replay_list") or [])


def video_hall(r, tab=1, cond_type=0, start=1, num=3, secs=6.0):
    """`19902` 录像大厅（★ 双方头像/战力/每个伙伴血条）。tab 见 VIDEO_TAB。"""
    return r.send(19902, {"type": int(tab), "cond_type": int(cond_type),
                          "start": int(start), "num": int(num)}, secs=secs)


def replay_detail(r, rid, srv_id, type_=0, channel=0, hall_srv_id="", secs=6.0):
    """`19908` 录像详情（单条，结构同 19902 的 replay_list 元素）。

    → {"code"/字段..., "a_*", "b_*", "a_plist", "b_plist"}
    """
    return r.send(19908, {"replay_id": int(rid), "srv_id": srv_id,
                          "type": int(type_), "channel": int(channel),
                          "hall_srv_id": hall_srv_id}, secs=secs)


def today_like(r, secs=5.0):
    """`19906` 今日点赞数（只读，不点赞）。"""
    return r.send(19906, {}, secs=secs)


# ============================================================================
# 六、回放（20036 → 20000/20027/20002/20004）
# ============================================================================
def watch(r, replay_id, replay_srv_id, wait=18.0, ack=False, max_rounds=30):
    """★ `20036 {replay_id, replay_srv_id}` 回放录像 —— 服务端**重推整场战斗**。

    ★ 只读：不消耗次数、不改状态（`ack=True` 时额外发 20019/20005，见下）。
    ★ `replay_srv_id` 取法（vedio_main_item.lua:110-130）：
        - 天梯 / 聊天分享点开 → 传录像的 `a_srv_id`（`24310/24311` 的
          `replay_srv_id` 字段就是它）
        - 跨服冠軍賽        → 传 `ext` 里 key==1 的 `v.str`
        - 其余（录像大厅）  → **传自己角色的 srv_id**
      实测：录像 a=板栗@ns_479 b=淫姬狐@ns_472，传自己服 `ns_472` → `code=1`
      + 服务端重推 `[20000, 20027, 20002, 20036]`。
    ★ 二次调用返回 `{"code":0,"msg":"已經在觀看錄像中"}`（需先 `exit_replay`）。

    ★★ **战斗过程是「按回合流式推送 + 客户端 ACK」的**（源码 + 实测）：
      服务端推 `20000`(场景) → `20027`(开局全量) → `20002`(回合开始) →
      `20004`(技能播报) → …，**每一帧都要客户端播完动画后回 ACK**，
      服务端才继续：
        * `20019` = `csRoundFightEnd` 回合播報完成（battle_model.lua:271）
        * `20005` = `csSkillPlayEnd`  技能播報完成（battle_model.lua:274）
        * `20026` = `csLoadMapFinish` 地图加载完成
        * `20028` = `csReBattleFightReady` 重连就绪
      **对照实测**：发完 `20036` 后 **55 秒一个包都不发** → 只拿到
      `20000/20027/20002(第1回合)/20004` 就卡住；每帧回 ACK 后 22.5 秒收满
      **28 帧 = 14 个完整回合**，血量时间线追踪到 5 个单位被打到 0 血，
      最后收到 `20006` 结算。
      * `ack=False`（**默认**）—— 只拿第 1 回合，**不发任何命令**。
      * `ack=True` —— 每收到一个回合帧就回 20019+20005，直到 `20006` 结算
        或 `max_rounds`。**只在你自己发起的回放里用**（等价于客户端播录像）。

    → `(resp_20036, {cmd: resp}, rounds)`，`rounds` 是**按顺序**的回合帧
      `[{"cmd": 20002|20004, "resp": {...}}, ...]`（同一命令会重复出现）。
    """
    if not replay_id:
        return None, {}, []
    cli = r.bot.cli
    cli.send(20036, {"replay_id": int(replay_id),
                     "replay_srv_id": replay_srv_id})
    got, frames = {}, []
    t0 = time.time()
    last_new = time.time()
    while time.time() - t0 < wait:
        n0 = len(frames)
        try:
            for c, d in cli.pump(seconds=1.2, quiet_break=0.8):
                if c not in BATTLE_PUSH:
                    continue
                got.setdefault(c, d)
                if c in (20002, 20004):
                    frames.append({"cmd": c, "resp": d})
        except Exception:
            break
        if len(frames) > n0:
            last_new = time.time()
            if ack and len(frames) < max_rounds:
                try:
                    cli.send(20019, {})   # 回合播報完成
                    cli.send(20005, {})   # 技能播報完成
                except Exception:
                    break
        if 20006 in got:
            break
        if frames and time.time() - last_new > (6.0 if ack else 3.0):
            break
        if ack and len(frames) >= max_rounds:
            break
    return got.get(20036), got, frames


def exit_replay(r, secs=4.0):
    """`20008 {}` 退出战斗/观战 —— **只在你自己 `watch()` 发起的回放里用**。

    不退出的话角色会卡在「觀看錄像中」，之后 `20036` 一律返回
    `{"code":0,"msg":"已經在觀看錄像中"}`。
    """
    return r.send(20008, {}, secs=secs)


def push_watch(r, replay_id, replay_srv_id, wait=45.0, max_rounds=40):
    """★ 拉**整场**战斗过程（回合流式 + 自动 ACK），返回可渲染的面板结构。

    ★ 实测帧数 = **2 × 录像的 `round`**（每回合两帧：20002 回合开始 +
      20004 技能播报）：
        `round=14` 的录像 → **28 帧**（22.5s，直到 20006 结算）
        `round=1`  的录像 → **2 帧**（7.3s，立刻 20006）
      不发 ACK 时只拿 1 帧（`round=14` 也一样只拿 1 帧，55s 内不再推）。

    → {"replay_id","srv_id","resp","cmds","scene","init",
       "rounds":[...], "hp": hp_timeline(...), "result": {...}, "raw": {...}}

    ★ `replay_id` 为空时返回空结构（不发包）。
    """
    if not replay_id:
        return {"replay_id": None, "srv_id": replay_srv_id, "resp": None,
                "cmds": [], "scene": None, "init": {}, "rounds": [],
                "hp": {}, "result": {}, "raw": {}}
    resp, got, frames = watch(r, replay_id, replay_srv_id, wait=wait,
                              ack=True, max_rounds=max_rounds)
    init = parse_battle_objects(got.get(20027))
    rounds = []
    for i, f in enumerate(frames):
        rows = parse_round(f["resp"])
        rounds.append({
            "round": i + 1, "cmd": f["cmd"],
            "alive": alive_positions(f["resp"]),
            "effects": rows,
            "total_hurt": sum(x.get("hp_changed") or 0 for x in rows),
        })
    return {"replay_id": replay_id, "srv_id": replay_srv_id, "resp": resp,
            "cmds": sorted([c for c in got if isinstance(c, int)]),
            "scene": got.get(20000), "init": init, "rounds": rounds,
            "hp": hp_timeline(init, rounds),
            "result": parse_result(got.get(20006)),
            "raw": {str(k): v for k, v in got.items()}}


def hp_timeline(init, rounds):
    """★ 把逐回合 `effect_play[].hp` 回填成「实时血条」时间线。

    输入：`push_watch()` 的 `init` 和 `rounds`。
    → {pos: {"name","bid","group","hp_max","track":[(round, hp, delta, dead)...],
             "last_hp","last_pct","dead"}}
    """
    meta = {}
    for g, arr in ((init or {}).get("team") or {}).items():
        for m in arr:
            meta[m["pos"]] = {"name": m.get("name"), "bid": m.get("object_bid"),
                              "group": g, "hp_max": m.get("hp_max"),
                              "track": []}
    for r in rounds:
        for e in r["effects"]:
            tgt = e.get("target")
            if tgt in meta and e.get("hp") is not None:
                meta[tgt]["track"].append((r["round"], e["hp"],
                                           e.get("hp_changed"),
                                           e.get("is_dead")))
    for p, v in meta.items():
        if v["track"]:
            v["last_hp"] = v["track"][-1][1]
            v["last_pct"] = (round(100.0 * v["last_hp"] / v["hp_max"], 1)
                             if v.get("hp_max") else None)
            v["dead"] = bool(v["track"][-1][3]) or v["last_hp"] == 0
        else:
            v["last_hp"] = None
            v["last_pct"] = None
            v["dead"] = False
    return meta


def battle_from_push(r, wait=25.0, cmds=None):
    """★ **实时**（自己正在打）—— 被动收服务端推的战斗过程，组装成面板。

    和 `push_watch` 的区别：这个**只收不发**，用于战斗是**你自己发起**的场景
    （脱机跑日常时，服务端会主动推 20027/20002/20004）。
    ★ 注意：正常战斗也需要客户端回 20019/20005 才会推下一回合，
      所以「自己打」的场景要么由 `task_runner` 的战斗流程负责 ACK，
      要么本函数只能拿到前几帧。

    → {"cmds","counts","scene","init","rounds","hp","result","raw"}
    """
    cli = r.bot.cli
    watch = set(cmds or BATTLE_PUSH)
    got, counts, frames = {}, {}, []
    t0 = time.time()
    last_new = time.time()
    while time.time() - t0 < wait:
        n0 = len(frames)
        try:
            for c, d in cli.pump(seconds=1.0, quiet_break=0.7):
                if c not in watch:
                    continue
                counts[c] = counts.get(c, 0) + 1
                got.setdefault(c, d)
                if c in (20002, 20004):
                    frames.append({"cmd": c, "resp": d})
        except Exception:
            break
        if len(frames) > n0:
            last_new = time.time()
        if 20006 in got:
            break
        if got and time.time() - last_new > 8.0:
            break
    init = parse_battle_objects(got.get(20027))
    rounds = [{"round": i + 1, "cmd": f["cmd"],
               "alive": alive_positions(f["resp"]),
               "effects": parse_round(f["resp"]),
               "total_hurt": sum(x.get("hp_changed") or 0
                                 for x in parse_round(f["resp"]))}
              for i, f in enumerate(frames)]
    return {"cmds": sorted([c for c in got if isinstance(c, int)]),
            "counts": counts, "scene": got.get(20000), "init": init,
            "rounds": rounds, "hp": hp_timeline(init, rounds),
            "result": parse_result(got.get(20006)),
            "raw": {str(k): v for k, v in got.items()}}


# ============================================================================
# 七、战报 / 战斗日志
# ============================================================================
def battle_logs(r, secs=5.0, cmds=None):
    """战报/战斗日志汇总（只读）。

    → {cmd: {"note","vals","resp"}}
    """
    out = {}
    for cmd, vals, note in (cmds or LOG_CMDS):
        if cmd in FORBIDDEN:
            continue
        d = r.send(cmd, vals, secs=secs)
        out[cmd] = {"note": note, "vals": vals, "resp": d}
        time.sleep(0.15)
    return out


def logs_summary(logs):
    """把 battle_logs 的结果压成 [{cmd, note, n, sample}]，供 GUI 列表用。"""
    rows = []
    for cmd, v in sorted(logs.items()):
        d = v.get("resp")
        if d is None:
            rows.append({"cmd": cmd, "note": v["note"], "n": None,
                         "sample": None, "status": "无回包"})
            continue
        listkey, lst = None, None
        for k, val in d.items():
            if isinstance(val, list) and val:
                listkey, lst = k, val
                break
        rows.append({"cmd": cmd, "note": v["note"],
                     "n": (len(lst) if lst is not None else 0),
                     "list_key": listkey,
                     "sample": (lst[0] if lst else None),
                     "status": "有回包"})
    return rows


# ============================================================================
# 八、解析（纯函数）
# ============================================================================
def parse_battle_objects(resp_20027):
    """把 20027/20020/20013 的 objects[] 归成左右两队（group 1 / group 2）。

    → {"combat_type","formation","current_wave","total_wave",
       "team": {"1":[{pos,object_bid,name,lev,star,hp,hp_max,hp_pct,owner_id,
                      skills}...], "2":[...]}}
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
            "object_id": o.get("object_id"), "object_type": o.get("object_type"),
            "name": o.get("object_name"), "lev": o.get("lev"),
            "star": o.get("star"), "camp_type": o.get("camp_type"),
            "career": o.get("career"),
            "hp": o.get("hp"), "hp_max": o.get("hp_max"),
            "hp_pct": (round(100.0 * (o.get("hp") or 0) /
                             (o.get("hp_max") or 1), 1)
                       if o.get("hp_max") else None),
            "owner_id": o.get("owner_id"),
            "face_id": o.get("face_id"),
            "skills": [s.get("skill_bid") for s in (o.get("skills") or [])],
            "sprites": [s.get("item_bid") for s in (o.get("sprites") or [])],
        } for o in sorted(objs, key=lambda x: x.get("pos") or 0)]
    return {"combat_type": resp_20027.get("combat_type"),
            "formation": resp_20027.get("formation"),
            "current_wave": resp_20027.get("current_wave"),
            "total_wave": resp_20027.get("total_wave"),
            "is_auto": resp_20027.get("is_auto"),
            "suppress": resp_20027.get("suppress"),
            "groups": groups, "team": team,
            "a_object_num": resp_20027.get("a_object_num")}


def parse_round(resp):
    """把 20002/20004 的 `skill_plays[]` 摊平成「战斗日志」行。

    ★ `hp_changed` 符号约定（**实测算术验证**）：
        * **负值 = 掉血**：`hp == 上一条该目标的 hp + hp_changed`
          例：pos13 hp_max=3151920，`hp_changed=-31773` → `hp=3120147`
          （3151920 − 31773 = 3120147 ✓）
        * **正值 = 回血**（含被 hp_max 截断的溢出）：pos2 `hp_changed=432119`
          → `hp=4879407 == hp_max`（满血，治疗溢出被截）
      为方便 GUI，这里额外给出 `damage` / `heal` 两个非负字段。

    → [{order, actor, target, skill_bid, effect_bid, is_hit, is_crit,
        hp_changed, hp, damage, heal, is_dead, buffs, summons, talk}]
    """
    rows = []
    for sp in ((resp or {}).get("skill_plays") or []):
        for ep in (sp.get("effect_play") or []):
            ch = ep.get("hp_changed") or 0
            rows.append({
                "order": ep.get("order"),
                "actor": ep.get("actor"), "target": ep.get("target"),
                "skill_bid": sp.get("skill_bid"),
                "effect_bid": ep.get("effect_bid"),
                "is_hit": ep.get("is_hit"), "is_crit": ep.get("is_crit"),
                "hp_changed": ep.get("hp_changed"), "hp": ep.get("hp"),
                "damage": (-ch if ch < 0 else 0),
                "heal": (ch if ch > 0 else 0),
                "is_dead": ep.get("is_dead"),
                "actor_hp_changed": ep.get("actor_hp_changed"),
                "camp_restrain": ep.get("camp_restrain"),
                "total_hurt": ep.get("total_hurt"),
                "buffs": [(b.get("buff_bid"), b.get("remain_round"))
                          for b in (ep.get("buff_list") or [])],
                "summons": [s.get("object_name")
                            for s in (ep.get("summon_list") or [])],
                "talk": sp.get("talk_content") or "",
            })
    return rows


def alive_positions(resp_20002):
    """20002 的 `all_alive[]` → 存活位置集合。"""
    return [x.get("pos") for x in ((resp_20002 or {}).get("all_alive") or [])]


def parse_result(resp_20006):
    """20006/20033 结算 → {combat_type, result, hurt_statistics:[{rid,name?...}]}"""
    if not isinstance(resp_20006, dict):
        return {}
    stats = []
    for grp in (resp_20006.get("hurt_statistics") or []):
        for h in (grp.get("partner_hurts") or []):
            stats.append({"group_type": grp.get("type"),
                          "rid": h.get("rid"), "srv_id": h.get("srvid"),
                          "bid": h.get("bid"), "star": h.get("star"),
                          "lev": h.get("lev"), "camp_type": h.get("camp_type"),
                          "dps": h.get("dps"), "cure": h.get("cure"),
                          "be_hurt": h.get("be_hurt")})
    return {"combat_type": resp_20006.get("combat_type"),
            "result": resp_20006.get("result"),
            "hurt_statistics": stats,
            "raw": resp_20006}


def parse_report(entry):
    """把一条录像/战报记录解析成「战斗面板」可直接渲染的结构。

    输入：19901/19902/19908/13015 的单条记录（或 27256 的 arena_replay_infos）。
    → {id, combat_type, round, time, ret,
       left:  {name, srv_id, rid, lev, face, power, end_hp,
               partners:[{pos,bid,lev,star,power,hp,hp_max,hp_pct,dps,be_hurt,cure}]},
       right: {...}}
    """
    def side(pfx):
        pl = entry.get(pfx + "_plist") or []
        return {
            "name": entry.get(pfx + "_name") or entry.get(pfx + "_rid"),
            "srv_id": entry.get(pfx + "_srv_id"),
            "rid": entry.get(pfx + "_rid"),
            "lev": entry.get(pfx + "_lev"),
            "face": entry.get(pfx + "_face") or entry.get(pfx + "_face_id"),
            "face_file": entry.get(pfx + "_face_file"),
            "avatar_id": entry.get(pfx + "_avatar_id"),
            "power": entry.get(pfx + "_power"),
            "rank": entry.get(pfx + "_rank"),
            "score": entry.get(pfx + "_score"),
            "formation_type": entry.get(pfx + "_formation_type"),
            "camp_type": entry.get(pfx + "_camp_type"),
            "end_hp": entry.get(pfx + "_end_hp"),
            "team_power": entry.get(pfx + "_team_power"),
            "members": entry.get(pfx + "_team_members"),
            "partners": [{
                "pos": p.get("pos"), "bid": p.get("bid"), "lev": p.get("lev"),
                "star": p.get("star"), "break_lev": p.get("break_lev"),
                "power": p.get("power"), "hp": p.get("hp"),
                "hp_max": p.get("hp_max"), "dps": p.get("dps"),
                "be_hurt": p.get("be_hurt"), "cure": p.get("cure"),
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
        "is_collect": entry.get("is_collect"),
        "left": side("a"), "right": side("b"),
        "kind": REPLAY_KIND.get(entry.get("type")),
    }


# ============================================================================
# 九、战斗面板（GUI 直接渲染）
# ============================================================================
def panel(r, replay_id=None, srv_id=None, tab=1, dun_id=None, do_watch=True,
          ack=False, scan_ongoing=False):
    """★ 组装「战斗面板」—— 一次拿全 GUI 需要的东西。

    → {
        "in_combat":    20030 -> 0/1,               # ★ 实时战斗状态
        "ongoing":      {...ongoing(QUICK_SCAN)},   # 20060 快扫
        "ongoing_types":{...20063...},
        "replay":       [13015 列表] 或 [],
        "hall":         [19902 第一条解析结果],
        "detail":       [19908 解析结果],
        "battle": {                                 # 20036 回放拿到的战斗
            "replay_id","srv_id","resp","cmds","scene",
            "init":   parse_battle_objects(20027),  # 双方全量血量/技能
            "rounds": [{round, cmd, alive, effects}],# 逐回合战斗日志
            "hp":     hp_timeline(...),              # ★ 实时血条时间线
            "result": parse_result(20006),
        },
        "logs":         {cmd: {...}},
        "logs_summary": [...],
    }

    ★ 默认 `ack=False`：只拿第 1 回合，**一个包都不多发**。
      `ack=True` 会发 20019/20005 驱动服务端推完整场（见 `watch`）。

    ★★ **键永远存在**（GUI 不用做存在性判断）：`hall` / `detail` / `battle`
      在拿不到数据时是 `{}`（不是缺失），`replay` 是 `[]`，`ongoing` 是
      `None`（未扫）。所以 `p["detail"].get("left", {}).get("name")` 永远安全。
    """
    out = {"hall": {}, "detail": {}, "battle": {}, "replay": [],
           "ongoing": None, "in_combat": None, "in_combat_raw": None,
           "ongoing_types": {"type_list": [], "raw": None},
           "logs": {}, "logs_summary": []}
    ic = in_combat(r)
    out["in_combat"] = ic.get("is_in_combat")
    out["in_combat_raw"] = ic.get("raw")
    out["ongoing_types"] = ongoing_types(r)
    out["ongoing"] = ongoing(r, QUICK_SCAN, secs=2.0) if scan_ongoing else None

    # 录像大厅第一条（拿 replay_id）
    hall = video_hall(r, tab=tab, num=1) or {}
    rl = hall.get("replay_list") or []
    out["hall"] = parse_report(rl[0]) if rl else {}
    if replay_id is None and rl:
        replay_id = rl[0].get("id")
    if srv_id is None:
        try:
            srv_id = r.bot.role.get("srv_id")
        except Exception:
            srv_id = None

    if replay_id:
        out["detail"] = parse_report(replay_detail(r, replay_id, srv_id) or {})

    out["replay"] = replay_list(r, dun_id) or []

    out["battle"] = {}
    if do_watch and replay_id:
        resp, got, frames = watch(r, replay_id, srv_id, ack=ack)
        init = parse_battle_objects(got.get(20027))
        rounds = [{"round": i + 1, "cmd": f["cmd"],
                   "alive": alive_positions(f["resp"]),
                   "effects": parse_round(f["resp"]),
                   "total_hurt": sum(x.get("hp_changed") or 0
                                     for x in parse_round(f["resp"]))}
                  for i, f in enumerate(frames)]
        out["battle"] = {
            "replay_id": replay_id, "srv_id": srv_id,
            "resp": resp,
            "cmds": sorted([c for c in got if isinstance(c, int)]),
            "scene": got.get(20000),
            "init": init,
            "rounds": rounds,
            "hp": hp_timeline(init, rounds),
            "result": parse_result(got.get(20006)),
            "raw": {str(k): v for k, v in got.items()},
        }
    out["logs"] = battle_logs(r)
    out["logs_summary"] = logs_summary(out["logs"])
    return out


# ============================================================================
# 十、自检 / CLI
# ============================================================================
def _js(d, n=400):
    if d is None:
        return "无回包"
    return json.dumps(d, ensure_ascii=False)[:n]


def selftest_offline():
    """不登录的自检：类型表解析 + 中文名 + 纯函数解析器。"""
    t = types(force=True)
    print(f"[offline] types() = {len(t)} 条")
    for k in sorted(t)[:5]:
        v = t[k]
        print(f"  [{v['type']:>3}] {v['des']:<20} {v['name']}")
    named = sum(1 for v in t.values() if v["name"] != v["des"])
    print(f"[offline] 有中文名的: {named}/{len(t)}")
    print(f"[offline] combat_const = {_js(combat_const(), 200)}")
    print(f"[offline] BATTLE_PUSH = {len(BATTLE_PUSH)} 条")
    print(f"[offline] FORBIDDEN  = {len(FORBIDDEN)} 条（绝不发送）")
    print(f"[offline] REPLAY_ACK = {sorted(REPLAY_ACK)}（仅自发起回放时）")
    print(f"[offline] REPLAY_EXIT= {sorted(REPLAY_EXIT)}")

    # ---- 纯函数解析器自检（构造最小 20027/20002）----
    fake_20027 = {"combat_type": 10, "current_wave": 1, "total_wave": 0,
                  "formation": [{"group": 1, "formation_type": 14}],
                  "objects": [
                      {"pos": 1, "group": 1, "object_bid": 10516,
                       "object_name": "暴走浪花", "lev": 340, "star": 13,
                       "hp": 1000, "hp_max": 2000, "object_type": 2,
                       "skills": [{"skill_bid": 545303}]},
                      {"pos": 2, "group": 2, "object_bid": 10510,
                       "object_name": "冰海之心", "lev": 340, "star": 13,
                       "hp": 500, "hp_max": 1000, "object_type": 2,
                       "skills": []}]}
    bt = parse_battle_objects(fake_20027)
    assert bt["team"]["1"][0]["hp_pct"] == 50.0, bt
    assert bt["team"]["2"][0]["name"] == "冰海之心"
    print(f"[offline] parse_battle_objects -> group1="
          f"{bt['team']['1'][0]['name']} {bt['team']['1'][0]['hp_pct']}%  "
          f"group2={bt['team']['2'][0]['name']} "
          f"{bt['team']['2'][0]['hp_pct']}%  ✅")

    fake_20002 = {"all_alive": [{"pos": 1}], "skill_plays": [
        {"order": 1, "actor": 1, "target": 2, "skill_bid": 23094,
         "effect_play": [{"order": 2, "actor": 1, "target": 2,
                          "effect_bid": 230904, "is_hit": 1, "is_crit": 0,
                          "hp_changed": -120, "hp": 380, "is_dead": 0,
                          "buff_list": [{"buff_bid": 18146,
                                         "remain_round": 1}],
                          "summon_list": []}]}]}
    rows = parse_round(fake_20002)
    assert rows[0]["hp"] == 380 and rows[0]["damage"] == 120, rows
    assert rows[0]["buffs"] == [(18146, 1)]
    print(f"[offline] parse_round -> {len(rows)} 行；"
          f"damage={rows[0]['damage']} hp={rows[0]['hp']} "
          f"buffs={rows[0]['buffs']}  ✅")
    print(f"[offline] alive_positions -> {alive_positions(fake_20002)}")

    fake_19908 = {"id": 1, "combat_type": 2, "round": 6, "ret": 2,
                  "a_name": "板栗", "a_power": 100,
                  "a_plist": [{"pos": 1, "bid": 40504, "hp": 0,
                               "hp_max": 100, "dps": 9, "be_hurt": 20,
                               "cure": 0}]}
    rp = parse_report(fake_19908)
    assert rp["left"]["name"] == "板栗" and rp["left"]["partners"][0]["hp_pct"] == 0.0
    print(f"[offline] parse_report -> {rp['left']['name']} vs "
          f"{rp['right']['name']} round={rp['round']}  ✅")

    tl = hp_timeline(bt, [{"round": 1, "cmd": 20002, "alive": [1],
                           "effects": rows, "total_hurt": 120}])
    assert tl[2]["last_hp"] == 380, tl
    print(f"[offline] hp_timeline -> pos2 last_hp={tl[2]['last_hp']} "
          f"({tl[2]['last_pct']}%)  ✅")
    return {"types": len(t), "named": named, "parsers": "ok"}


def main():
    ap = argparse.ArgumentParser(description="战斗信息模块（只读）")
    ap.add_argument("--types", action="store_true", help="只打类型表（离线）")
    ap.add_argument("--all", action="store_true", help="全跑")
    ap.add_argument("--ongoing", action="store_true")
    ap.add_argument("--push", action="store_true", help="被动监听服务端推送")
    ap.add_argument("--replay", type=int, metavar="DUN_ID")
    ap.add_argument("--hall", action="store_true")
    ap.add_argument("--watch", nargs=2, metavar=("REPLAY_ID", "SRV_ID"),
                    help="20036 回放（默认只拿第 1 回合，不发包）")
    ap.add_argument("--watch-ack", action="store_true",
                    help="配合 --watch：回 20019/20005 拉完整场（22s 左右）")
    ap.add_argument("--in-combat", action="store_true",
                    help="20030 查实时战斗状态")
    ap.add_argument("--logs", action="store_true")
    ap.add_argument("--formation", default="")
    ap.add_argument("--account", default="demo_user")
    ap.add_argument("--password", default="demo_user")
    ap.add_argument("--channel", default="gjx")
    ap.add_argument("--json", default="")
    a = ap.parse_args()

    selftest_offline()
    if a.types:
        print("\n" + "=" * 78)
        for k in sorted(types()):
            v = types()[k]
            print(f"  [{k:>3}] {v['des']:<20} 人數={v['max_partner_num']} "
                  f"回合={v['max_action_count']:<3} PvP={v['is_pvp']} "
                  f"跳過={int(v['is_skip'])} 時限={v['max_time']}s  "
                  f"| {v['name']}")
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
    print(f"\n=== 已进服 {top.get('name')} lev={top.get('lev')} "
          f"srv={top.get('srv_id')} ===\n")
    result = {}

    try:
        if a.in_combat or a.all or not any([a.ongoing, a.replay, a.hall, a.watch,
                                            a.logs, a.formation]):
            print("=" * 78)
            print("⓪ 实时战斗状态 —— 20030 {} -> {is_in_combat}")
            print("=" * 78)
            ic = in_combat(r)
            result["in_combat"] = ic
            print(f"  20030 -> {_js(ic['raw'], 200)}")
            print(f"  is_in_combat = {ic['is_in_combat']} "
                  f"({'★ 正在战斗中/觀看錄像中' if ic['is_in_combat'] else '空闲'})")
            print(f"  20063 -> {_js(ongoing_types(r)['raw'], 200)}")

        if a.push or a.all or not any([a.ongoing, a.replay, a.hall, a.watch,
                                       a.logs, a.formation]):
            print("\n" + "=" * 78)
            print("① 服务端主动推送（被动监听，不发任何命令）")
            print("=" * 78)
            lp = listen_push(r, 6.0)
            result["push"] = {"counts": lp["counts"],
                              "got": {str(k): v for k, v in lp["got"].items()}}
            print(f"  监听 {lp['waited']}s，收到 {len(lp['got'])} 种命令")
            for c, n in sorted(lp["counts"].items()):
                print(f"    ★ {c} ×{n}  {BATTLE_PUSH.get(c,'?')}")
                print(f"       {_js(lp['got'][c], 200)}")
            if not lp["got"]:
                print("  ⇒ 空闲状态服务端**不主动推**战斗协议"
                      "（战斗只在进场/回放时推）")

        if a.ongoing or a.all or not any([a.push, a.replay, a.hall, a.watch,
                                          a.logs, a.formation]):
            print("\n" + "=" * 78)
            print("② 进行中的战斗 —— 20060 {combat_type}（type==0 ⇒ 无战斗）")
            print("=" * 78)
            og = ongoing(r, QUICK_SCAN, secs=2.0)
            result["ongoing"] = {"busy": og["busy"], "unknown": og["unknown"],
                                 "raw": {str(k): v for k, v in og["raw"].items()}}
            print(f"  快扫 {og['scanned']} 种类型（QUICK_SCAN）；"
                  f"busy={len(og['busy'])} 无回包={len(og['unknown'])}")
            print(f"  ⚠️ 全量扫（ONGOING_SCAN，48 类型）实测约 100 秒，"
                  f"用 ongoing(r) 默认参数")
            if og["busy"]:
                for b in og["busy"]:
                    print(f"  ★ 进行中: combat_type={b['combat_type']} "
                          f"({b['name']}) type={b['type']} "
                          f"可靠={b['reliable']}")
            else:
                print("  ⇒ 当前没有进行中的战斗（全部 type=0）")
            print("  ⚠️ combat_type=3（劇情副本）永远返回非 0，见模块 docstring")
            print("  实测证据（前 4 条原始回包）:")
            for ct in sorted(og["raw"])[:4]:
                print(f"    20060 {{combat_type:{ct}}} -> {_js(og['raw'][ct], 100)}")

            print("\n  20063 正在战斗的类型列表（服务端同一份数据）")
            ot = ongoing_types(r)
            result["ongoing_types"] = ot
            print(f"    20063 -> {_js(ot['raw'], 200)}  "
                  f"解析 {len(ot['type_list'])} 条")

        if a.formation or a.all:
            print("\n" + "=" * 78)
            print("③ 我的阵容（复用 probe_formation）")
            print("=" * 78)
            modes = [a.formation] if a.formation else ["arena", "guildboss",
                                                       "startower", "drama"]
            mf = my_formations(r, modes)
            result["formation"] = {k: v for k, v in mf.items()
                                   if not k.startswith("_")}
            for m in modes:
                v = mf.get(m) or {}
                print(f"  {m:<12} {v.get('label',''):<14} "
                      f"阵法={v.get('formation_name')}({v.get('formation_type')}) "
                      f"神兵={v.get('hallows_name')}")
                for p in (v.get("pos") or []):
                    print(f"      pos{p.get('pos')} pid={p.get('partner_id')} "
                          f"{p.get('name')} flag={p.get('flag')}")
            print(f"  11213 批量原始: {_js(mf.get('_11213_raw'), 300)}")

        if a.replay or a.all:
            print("\n" + "=" * 78)
            print("④ 通关录像 —— 13015 {dun_id}")
            print("=" * 78)
            d = drama_progress(r)
            dun = a.replay or (d or {}).get("max_dun_id")
            print(f"  13000 -> max_dun_id={dun}")
            reps = replay_list(r, dun)
            result["replay"] = {"dun_id": dun, "list": reps}
            for x in reps:
                print(f"  [{x.get('type')} {x.get('kind')}] {x.get('name')}"
                      f"@{x.get('sid')} power={x.get('power')} "
                      f"用時={x.get('time')}s repaly_id={x.get('repaly_id')}")
            print(f"  原始回包: {_js({'dungeon_replay_log': reps}, 400)}")

        if a.hall or a.all:
            print("\n" + "=" * 78)
            print("⑤ 录像大厅 19902 / 详情 19908 / 我的录像 19901 / 点赞数 19906")
            print("=" * 78)
            hall_all = {}
            for tab in (1, 2, 3, 4, 5, 7, 97, 98):
                dd = video_hall(r, tab=tab, num=2)
                hall_all[tab] = dd
                rl = (dd or {}).get("replay_list") or []
                print(f"  19902 type={tab:<3}({VIDEO_TAB.get(tab,'?'):<12}) "
                      f"len={(dd or {}).get('len')} 返回={len(rl)} 条")
                for x in rl[:2]:
                    print(f"      #{x.get('id')} ct={x.get('combat_type')} "
                          f"round={x.get('round')} "
                          f"A={x.get('a_name')}@{x.get('a_srv_id')}"
                          f"(pow {x.get('a_power')}) vs "
                          f"B={x.get('b_name')}@{x.get('b_srv_id')}"
                          f"(pow {x.get('b_power')}) ret={x.get('ret')}")
            result["hall"] = {str(k): v for k, v in hall_all.items()}

            mysrv = top.get("srv_id")
            for t in (1, 99):
                rl = my_videos(r, t)
                print(f"  19901 type={t}({MY_VIDEO_TYPE.get(t,'?'):<14}) "
                      f"-> {len(rl)} 条")
                result.setdefault("my_videos", {})[str(t)] = rl

            d1 = video_hall(r, tab=1, num=1)
            rl = (d1 or {}).get("replay_list") or []
            if rl:
                x = rl[0]
                print(f"\n  19908 录像详情 id={x['id']} srv={mysrv}")
                det = replay_detail(r, x["id"], mysrv)
                result["video_detail"] = det
                p = parse_report(det or x)
                print(f"    ★ 面板: {p['left']['name']}({p['left']['power']}) "
                      f"vs {p['right']['name']}({p['right']['power']})")
                for s, tag in (("left", "左"), ("right", "右")):
                    print(f"      {tag}队 {p[s]['name']} "
                          f"剩余HP={p[s]['end_hp']} 阵法={p[s]['formation_type']}:")
                    for m in p[s]["partners"][:6]:
                        print(f"        pos{m['pos']:>2} bid={m['bid']:<6} "
                              f"lev={m['lev']:<4} hp={m['hp']}/{m['hp_max']}"
                              f" ({m['hp_pct']}%) dps={m['dps']} "
                              f"be_hurt={m['be_hurt']} cure={m['cure']}")
            print(f"\n  19906 今日点赞 -> {_js(today_like(r), 120)}")

        if a.watch:
            rid, srv = int(a.watch[0]), a.watch[1]
            print("\n" + "=" * 78)
            print(f"⑥ 回放 —— 20036 {{replay_id:{rid}, replay_srv_id:'{srv}'}}"
                  f"  ack={a.watch_ack}")
            print("=" * 78)
            if a.watch_ack:
                print("  ★ ack=True：每帧回 20019+20005，拉完整场（约 22s）")
                b = push_watch(r, rid, srv, wait=70.0, max_rounds=60)
                got = {"_raw": b["raw"]}
                result["watch"] = {k: v for k, v in b.items() if k != "raw"}
                print(f"  20036 -> {_js(b['resp'], 200)}")
                print(f"  收到命令: {b['cmds']}")
                print(f"  ★ 回合帧数 = {len(b['rounds'])}  "
                      f"cmd={[x['cmd'] for x in b['rounds']]}")
                init = b["init"]
                print(f"\n  === 20027 开局面板 combat_type="
                      f"{init.get('combat_type')} ===")
                for g in sorted(init.get("team") or {}, key=str):
                    for m in init["team"][g]:
                        print(f"    g{g} pos{m['pos']:>3} "
                              f"{str(m['name']):<10} bid={m['object_bid']:<6} "
                              f"type={m['object_type']} lev={m['lev']:<4} "
                              f"★{m['star']:<3} hp={m['hp']}/{m['hp_max']} "
                              f"({m['hp_pct']}%)")
                print(f"\n  === 逐回合战斗日志 ===")
                for rr in b["rounds"]:
                    print(f"  ── 帧{rr['round']} cmd={rr['cmd']} "
                          f"{len(rr['effects'])} 条 effect 存活={rr['alive']} "
                          f"本帧伤害={rr['total_hurt']}")
                    for x in rr["effects"][:4]:
                        print(f"      actor={x['actor']:<3} "
                              f"target={x['target']:<3} "
                              f"skill={x['skill_bid']} eff={x['effect_bid']} "
                              f"hp_changed={x['hp_changed']} hp={x['hp']} "
                              f"dead={x['is_dead']} crit={x['is_crit']} "
                              f"buffs={x['buffs'][:2]}")
                print(f"\n  === 实时血条时间线 ===")
                for k in sorted(b["hp"], key=lambda z: int(z)):
                    v = b["hp"][k]
                    print(f"    pos{k:>3} {str(v['name']):<10} "
                          f"hp_max={v['hp_max']} 末hp={v['last_hp']} "
                          f"({v['last_pct']}%) 死={v['dead']} "
                          f"记录{len(v['track'])}次")
                    if v["track"]:
                        print(f"            {v['track'][:10]}")
                res = b["result"]
                print(f"\n  === 20006 结算 combat_type={res.get('combat_type')} "
                      f"result={res.get('result')} ===")
                print(f"    raw: {_js(res.get('raw'), 500)}")
                for h in (res.get("hurt_statistics") or [])[:10]:
                    print(f"    grp{h['group_type']} bid={h['bid']} "
                          f"dps={h['dps']} cure={h['cure']} "
                          f"be_hurt={h['be_hurt']}")
                print(f"\n  收尾：exit_replay -> {_js(exit_replay(r), 150)}")
            else:
                resp, got, frames = watch(r, rid, srv, ack=False)
                result["watch"] = {"resp": resp,
                                   "pushed": sorted([c for c in got
                                                     if isinstance(c, int)]),
                                   "frames": len(frames)}
                print(f"  20036 -> {_js(resp, 200)}")
                print(f"  ★ 服务端推了: {result['watch']['pushed']}  "
                      f"（ack=False 只拿前几帧，要全场加 --watch-ack）")
                for c in sorted([k for k in got if isinstance(k, int)]):
                    print(f"    ★ {c} {BATTLE_PUSH.get(c,'?')}  "
                          f"len={len(json.dumps(got[c], ensure_ascii=False))}")
                if 20027 in got:
                    t = parse_battle_objects(got[20027])
                    print(f"\n  === 20027 开局面板（combat_type="
                          f"{t.get('combat_type')}，wave "
                          f"{t.get('current_wave')}/{t.get('total_wave')}）===")
                    for g in sorted(t["team"], key=str):
                        print(f"    group {g}:")
                        for m in t["team"][g]:
                            print(f"      pos{m['pos']:>3} {m['name']:<10} "
                                  f"bid={m['object_bid']:<6} lev={m['lev']:<4} "
                                  f"★{m['star']:<3} hp={m['hp']}/{m['hp_max']} "
                                  f"({m['hp_pct']}%) owner={m['owner_id']}")
                for c in (20002, 20004):
                    if c in got:
                        rows = parse_round(got[c])
                        print(f"\n  === {c} 播报（{len(rows)} 条 effect）"
                              f"存活位置={alive_positions(got[c])} ===")
                        for x in rows[:10]:
                            print(f"    #{x['order']:<3} actor={x['actor']:<3} "
                                  f"target={x['target']:<3} "
                                  f"skill={x['skill_bid']} "
                                  f"hp_changed={x['hp_changed']} hp={x['hp']} "
                                  f"dead={x['is_dead']} crit={x['is_crit']} "
                                  f"buffs={x['buffs'][:2]}")
                if 20006 in got:
                    res = parse_result(got[20006])
                    print(f"\n  === 20006 结算 result={res.get('result')} "
                          f"伤害统计 {len(res['hurt_statistics'])} 条 ===")
                    for h in res["hurt_statistics"][:8]:
                        print(f"    grp{h['group_type']} bid={h['bid']} "
                              f"dps={h['dps']} cure={h['cure']} "
                              f"be_hurt={h['be_hurt']}")

        if a.logs or a.all:
            print("\n" + "=" * 78)
            print("⑦ 战报 / 战斗日志")
            print("=" * 78)
            logs = battle_logs(r)
            result["logs"] = {str(k): v for k, v in logs.items()}
            for row in logs_summary(logs):
                print(f"  {row['cmd']:<6} {row['note']:<30} -> "
                      f"{row['status']}  n={row['n']} "
                      f"key={row.get('list_key')}")
                if row["sample"]:
                    print(f"      ★ 样例: {_js(row['sample'], 240)}")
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
