#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""probe_formation"""
import json
import os
import re
import sys
import time

sys.stdout.reconfigure(encoding="utf-8")

HERE = os.path.dirname(os.path.abspath(__file__))
LUA_CFG = r"..\src_lua\config"
NAME_CACHE = os.path.join(HERE, "formation_names_cache.json")

ACC = ""
PW = ""
CH = "gjx"


# ============================================================================
# 玩法注册表
# ============================================================================
# kind: common=11211/11213/11212 通用布阵 | heaven=25210/25211 | planes=28612/28611
#       adventure=20604/20605
MODES = {
    # ---- 任务指定的 7 个玩法 ----
    "arena":        {"label": "競技場",        "kind": "common", "type": 1},
    "guildboss":    {"label": "公會Boss",      "kind": "common", "type": 4},
    "startower":    {"label": "通天塔",        "kind": "common", "type": 17},
    "heaven":       {"label": "天界副本(普通)", "kind": "heaven", "htype": 1},
    "heavenboss":   {"label": "天界副本(boss)", "kind": "heaven", "htype": 2},
    "planes":       {"label": "星際開拓",      "kind": "planes"},
    "labyrinth":    {"label": "隕落迷宮",      "kind": "adventure"},
    "endless":      {"label": "無盡試煉（綜合試煉）", "kind": "common", "type": 7},
    # ---- 其余走同一套通用命令的玩法（实测全部有回包）----
    "drama":        {"label": "剧情副本",      "kind": "common", "type": 0},
    "champion":     {"label": "冠军赛",        "kind": "common", "type": 6},
    "godbattle":    {"label": "众神战场",      "kind": "common", "type": 8},
    "ladder":       {"label": "天梯争霸",      "kind": "common", "type": 9},
    "expedit":      {"label": "武將遠征",      "kind": "common", "type": 10},
    "element_water": {"label": "陣營秘境（冰海軍）", "kind": "common", "type": 12},
    "element_fire": {"label": "陣營秘境（熔岩團）", "kind": "common", "type": 13},
    "element_wind": {"label": "陣營秘境（暴風隊）", "kind": "common", "type": 14},
    "element_light": {"label": "陣營秘境（登神者）", "kind": "common", "type": 15},
    "element_dark": {"label": "陣營秘境（異化魔）", "kind": "common", "type": 16},
    "sandybeach":   {"label": "沙滩保卫战",    "kind": "common", "type": 18},
    "crossarena":   {"label": "跨服竞技(攻)",  "kind": "common", "type": 19},
    "crossarenadef": {"label": "跨服竞技(守)", "kind": "common", "type": 20},
    "limitexercise": {"label": "试炼之境",     "kind": "common", "type": 21},
    "personal":     {"label": "指挥官信息",    "kind": "common", "type": 22},
    "adventuremine": {"label": "秘矿冒险",     "kind": "common", "type": 23},
    "termbegins":   {"label": "开学季关卡",    "kind": "common", "type": 25},
    "termbeginsboss": {"label": "开学季Boss",  "kind": "common", "type": 26},
    "guildsecret":  {"label": "联盟秘境Boss",  "kind": "common", "type": 27},
    "arenateam":    {"label": "合纵连横",      "kind": "common", "type": 28},
    "monopoly_evt": {"label": "大富翁事件",    "kind": "common", "type": 29},
    "monopoly_boss": {"label": "大富翁Boss",   "kind": "common", "type": 30},
    "yearmonster":  {"label": "年兽活动",      "kind": "common", "type": 32},
    "whiteday":     {"label": "白色情人节",    "kind": "common", "type": 33},
    "endless_water": {"label": "無盡試煉（極冰海流）", "kind": "common", "type": 34},
    "endless_fire": {"label": "無盡試煉（灰燼熔岩）", "kind": "common", "type": 35},
    "endless_wind": {"label": "無盡試煉（閃擊暴風）", "kind": "common", "type": 36},
    "endless_lightdark": {"label": "無盡試煉（神魔試煉）", "kind": "common", "type": 37},
    "arenamany":    {"label": "多人擂台",      "kind": "common", "type": 38},
    "practisetower": {"label": "新人练武场",   "kind": "common", "type": 39},
    "adventureact": {"label": "擂台防御阵型",  "kind": "common", "type": 40},
    "elitematch":   {"label": "精英赛",        "kind": "common", "type": 93},
    "planesold":    {"label": "位面冒险(旧)",  "kind": "common", "type": 94},
    "peakchampiondef": {"label": "巅峰擂台(守)", "kind": "common", "type": 95},
    "minerdef":     {"label": "秘矿冒险(守)",  "kind": "common", "type": 96},
    "heavenboss_c": {"label": "祁山Boss(通用口)", "kind": "common", "type": 97},
    "heaven_c":     {"label": "祁山普通(通用口)", "kind": "common", "type": 98},
    "eliteking":    {"label": "精英王者赛",    "kind": "common", "type": 99},
}

# 阵法配置表（formation_data.lua）
FORM_5 = {1: "尖峰", 2: "分兵", 3: "推進", 4: "壓陣", 5: "掠陣", 6: "守護"}
FORM_6 = {11: "破鋒陣", 12: "雁展陣", 13: "摧城陣", 14: "厚地陣", 15: "魔絕陣", 16: "神降陣"}
FORM_NAME = dict(FORM_5)
FORM_NAME.update(FORM_6)

# 神兵/星舰（hallows_data.lua data_base）
HALLOWS = {1: "泰坦", 2: "星座", 3: "黑冥", 4: "晝淵", 5: "寰宇", 6: "諾亞方舟"}

CMD_QUERY = {11211: "单查(通用)", 11213: "批量查(通用)", 25210: "查(天界)",
             28612: "查(星际开拓)", 20604: "查(陨落迷宫)"}
CMD_SAVE = {11212: "保存(通用)", 25211: "保存(天界)", 28611: "保存(星际开拓)",
            20605: "设置出战(陨落迷宫)"}


# ============================================================================
# 伙伴名表（partner_data.lua → 缓存）
# ============================================================================
def _read_lua(path):
    with open(path, "rb") as f:
        raw = f.read()
    for enc in ("gbk", "utf-8", "gb18030"):
        try:
            return raw.decode(enc)
        except UnicodeDecodeError:
            continue
    return raw.decode("gb18030", "replace")


def build_name_cache(force=False):
    """从 partner_data.lua 解析 bid -> 中文名，缓存到 formation_names_cache.json。"""
    if not force and os.path.exists(NAME_CACHE):
        try:
            with open(NAME_CACHE, encoding="utf-8") as f:
                return json.load(f)
        except Exception:
            pass
    path = os.path.join(LUA_CFG, "partner_data.lua")
    names = {}
    try:
        t = _read_lua(path)
        i = t.index("Config.PartnerData.data_partner_base = {")
        j = t.index("Config.PartnerData.data_partner_base_fun", i)
        seg = t[i:j]
        for m in re.finditer(r'\[(\d+)\]\s*=\s*\{bid=(\d+),\s*name="([^"]*)"', seg):
            names[m.group(2)] = m.group(3)
    except Exception as e:
        print(f"[name_cache] 解析失败: {e}")
    try:
        with open(NAME_CACHE, "w", encoding="utf-8") as f:
            json.dump(names, f, ensure_ascii=False, indent=1)
    except Exception:
        pass
    return names


_NAME_CACHE = None
_PID2BID = {}       # partner_id -> bid（运行时从 11000 / 28613 填）
PID_CACHE = os.path.join(HERE, "formation_pid_cache.json")


def partner_name(pid, bid=None):
    """伙伴实例 id -> 中文名（无映射时回落到 bid= / id=）。"""
    global _NAME_CACHE
    if _NAME_CACHE is None:
        _NAME_CACHE = build_name_cache()
    b = bid if bid is not None else _PID2BID.get(int(pid))
    if b is None:
        return f"id={pid}"
    nm = _NAME_CACHE.get(str(b))
    return f"{nm}({b})" if nm else f"bid={b}"


def learn_partners(partners):
    """记住 partner_id -> bid（喂 11000 / 28613 的 partners 列表）。"""
    for p in partners or []:
        pid, bid = p.get("partner_id"), p.get("bid")
        if pid is not None and bid is not None:
            _PID2BID[int(pid)] = int(bid)
    return len(_PID2BID)


def save_pid_cache(account=None):
    """把 partner_id -> bid 落盘（按账号分组，避免多账号互相污染）。"""
    try:
        all_c = {}
        if os.path.exists(PID_CACHE):
            with open(PID_CACHE, encoding="utf-8") as f:
                all_c = json.load(f)
        all_c[account or ACC] = {str(k): v for k, v in _PID2BID.items()}
        with open(PID_CACHE, "w", encoding="utf-8") as f:
            json.dump(all_c, f, ensure_ascii=False, indent=1)
    except Exception as e:
        print(f"[pid_cache] 写失败: {e}")


def load_pid_cache(account=None):
    """从磁盘恢复 partner_id -> bid。"""
    try:
        if not os.path.exists(PID_CACHE):
            return 0
        with open(PID_CACHE, encoding="utf-8") as f:
            all_c = json.load(f)
        m = all_c.get(account or ACC) or {}
        for k, v in m.items():
            _PID2BID[int(k)] = int(v)
        return len(m)
    except Exception:
        return 0


def ensure_pid_map(r, account=None):
    """确保 partner_id -> bid 映射可用（先读缓存，缺则拉 11000）。"""
    n = load_pid_cache(account)
    if n:
        return n
    d = r.send(11000, {}, secs=12, quiet=1.5)
    if d:
        n = learn_partners(d.get("partners"))
        save_pid_cache(account)
    return n


# ============================================================================
# 通用布阵接口（任务要求的 5 个函数）
# ============================================================================
def set_pos(pos_info, pos, pid, flag=0):
    """改某个位置（就地改，也返回新列表）。

    pos_info  原阵容 [{pos,id[,flag]}]
    pos       1..6
    pid       伙伴实例 id
    flag      0=自有 / 1=租借（仅位面/星际类玩法使用）
    同一 pos 已存在则替换，否则追加。
    """
    if pos_info is None:
        pos_info = []
    item = {"pos": int(pos), "id": int(pid)}
    if flag:
        item["flag"] = int(flag)
    for i, x in enumerate(pos_info):
        if int(x.get("pos", 0)) == int(pos):
            pos_info[i] = item
            return pos_info
    pos_info.append(item)
    return pos_info


def from_partners(pids, flags=None):
    """从伙伴 id 列表生成 pos_info（pos 从 1 顺延）。"""
    out = []
    for i, pid in enumerate(pids or []):
        it = {"pos": i + 1, "id": int(pid)}
        if flags and i < len(flags) and flags[i]:
            it["flag"] = int(flags[i])
        out.append(it)
    return out


def to_readable(pos_info, with_power=False):
    """pos_info -> {位置: 伙伴名}。"""
    out = {}
    for x in pos_info or []:
        p = int(x.get("pos", 0))
        nm = partner_name(x.get("id"))
        if x.get("flag"):
            nm += "[租借]"
        out[p] = nm
    return out


def query_many(r, modes, secs=8.0, quiet=1.6):
    """一次 11213 批量查多个「通用」玩法 -> {mode: 阵容dict}。

    比逐个 11211 快得多（GUI 刷新列表用这个）。
    非 common 类玩法（天界/星际开拓/陨落迷宫）会自动用各自命令补查。
    """
    out = {}
    common = [m for m in modes if MODES.get(m, {}).get("kind") == "common"]
    if common:
        d = query(r, 11213, types=[MODES[m]["type"] for m in common],
                  secs=secs, quiet=quiet)
        by_type = d or {}
        for m in common:
            it = by_type.get(MODES[m]["type"])
            if it is not None:
                out[m] = it
    for m in modes:
        if m in out or m not in MODES:
            continue
        out[m] = Formation(r, m).query(secs=secs, quiet=quiet)
    return out


def _norm_pos(pos_info):
    """去掉 flag（通用布阵不带 flag）并按 pos 排序。"""
    out = [{"pos": int(x["pos"]), "id": int(x["id"])} for x in (pos_info or [])]
    out.sort(key=lambda x: x["pos"])
    return out


def query(r, cmd_query, **kw):
    """查当前阵容。

    cmd_query 可为命令号或玩法名：
        11211 -> 需要 type=      单查
        11213 -> 需要 types=[..]  批量查，返回 {type: {...}}
        25210 -> 需要 htype=      天界，返回 formations 列表
        28612 -> 星际开拓
        20604 -> 陨落迷宫
    返回 dict 或 None。
    """
    if isinstance(cmd_query, str):
        mode = cmd_query
        info = MODES.get(mode)
        if not info:
            raise KeyError(f"未知玩法: {mode}")
        if info["kind"] == "common":
            cmd_query = 11211
            kw.setdefault("type", info["type"])
        elif info["kind"] == "heaven":
            cmd_query = 25210
            kw.setdefault("htype", info["htype"])
        elif info["kind"] == "planes":
            cmd_query = 28612
        else:
            cmd_query = 20604

    secs = kw.get("secs", 6.0)
    quiet = kw.get("quiet", 0.9)

    if cmd_query == 11211:
        return r.send(11211, {"type": int(kw["type"])}, secs=secs, quiet=quiet)

    if cmd_query == 11213:
        types = kw.get("types") or [kw["type"]]
        d = r.send(11213, {"type_list": [{"type": int(t)} for t in types]},
                   secs=secs, quiet=quiet + 0.4)
        if not d:
            return None
        return {int(it["type"]): it for it in (d.get("info") or [])}

    if cmd_query == 25210:
        return r.send(25210, {"type": int(kw["htype"])}, secs=secs, quiet=quiet)

    if cmd_query == 28612:
        return r.send(28612, {}, secs=secs, quiet=quiet)

    if cmd_query == 20604:
        return r.send(20604, {}, secs=secs, quiet=quiet)

    raise KeyError(f"不支持查询命令: {cmd_query}")


def save(r, cmd_save, ft, pos_info, hallows_id=0, **kw):
    """保存阵容。cmd_save 可为命令号或玩法名。

    11212 需要 type=            （通用玩法）
    25211 需要 htype=           （天界，formations 包一层；boss 关 2 队见 multi=）
    28611 自动带 flag 字段      （星际开拓）
    20605 只用 id 顺序          （陨落迷宫，忽略 ft/hallows_id）
    返回服务端回包 dict 或 None。
    """
    if isinstance(cmd_save, str):
        info = MODES.get(cmd_save)
        if not info:
            raise KeyError(f"未知玩法: {cmd_save}")
        if info["kind"] == "common":
            cmd_save = 11212
            kw.setdefault("type", info["type"])
        elif info["kind"] == "heaven":
            cmd_save = 25211
            kw.setdefault("htype", info["htype"])
        elif info["kind"] == "planes":
            cmd_save = 28611
        else:
            cmd_save = 20605

    secs = kw.get("secs", 7.0)
    quiet = kw.get("quiet", 1.0)
    pos_info = pos_info or []

    if cmd_save == 11212:
        payload = {"type": int(kw["type"]), "formation_type": int(ft),
                   "pos_info": _norm_pos(pos_info), "hallows_id": int(hallows_id)}
        return r.send(11212, payload, secs=secs, quiet=quiet)

    if cmd_save == 25211:
        # formations 可显式传 multi=[{order,formation_type,pos_info,hallows_id},...]
        if kw.get("multi"):
            forms = kw["multi"]
        else:
            forms = [{"order": 1, "formation_type": int(ft),
                      "pos_info": _norm_pos(pos_info), "hallows_id": int(hallows_id)}]
        return r.send(25211, {"type": int(kw["htype"]), "formations": forms},
                      secs=secs, quiet=quiet)

    if cmd_save == 28611:
        return r.send(28611, {"formation_type": int(ft), "pos_info": list(pos_info),
                              "hallows_id": int(hallows_id)}, secs=secs, quiet=quiet)

    if cmd_save == 20605:
        return r.send(20605, {"plist": [{"id": int(x["id"])} for x in _norm_pos(pos_info)]},
                      secs=secs, quiet=quiet)

    raise KeyError(f"不支持保存命令: {cmd_save}")


# ============================================================================
# 面向 GUI 的封装
# ============================================================================
class Formation:
    """一个玩法的布阵句柄。

        f = Formation(r, "arena")
        snap = f.query()               # 查
        f.save(ft=14, pos_info=[...])  # 存
        f.restore(snap)                # 还原
    """

    def __init__(self, r, mode):
        if mode not in MODES:
            raise KeyError(f"未知玩法: {mode}")
        self.r = r
        self.mode = mode
        self.info = MODES[mode]
        self.kind = self.info["kind"]
        self.last = None

    # ---- 查 ----
    def query(self, **kw):
        if self.kind == "common":
            d = query(self.r, 11211, type=self.info["type"], **kw)
        elif self.kind == "heaven":
            d = query(self.r, 25210, htype=self.info["htype"], **kw)
        elif self.kind == "planes":
            d = query(self.r, 28612, **kw)
        else:
            d = query(self.r, 20604, **kw)
        self.last = d
        return d

    # ---- 存 ----
    def save(self, ft=None, pos_info=None, hallows_id=None, **kw):
        cur = self.last or self.query() or {}
        if self.kind == "heaven":
            forms = cur.get("formations") or [{}]
            if ft is None:
                ft = forms[0].get("formation_type") or 1
            if hallows_id is None:
                hallows_id = forms[0].get("hallows_id") or 0
            if pos_info is None:
                pos_info = forms[0].get("pos_info") or []
            return save(self.r, 25211, ft, pos_info, hallows_id,
                        htype=self.info["htype"], **kw)
        if self.kind == "adventure":
            if pos_info is None:
                pos_info = [{"pos": i + 1, "id": p["partner_id"]}
                            for i, p in enumerate(cur.get("partners") or [])]
            return save(self.r, 20605, 0, pos_info, 0, **kw)
        if ft is None:
            ft = cur.get("formation_type") or 1
        if hallows_id is None:
            hallows_id = cur.get("hallows_id") or 0
        if pos_info is None:
            pos_info = cur.get("pos_info") or []
        if self.kind == "common":
            return save(self.r, 11212, ft, pos_info, hallows_id,
                        type=self.info["type"], **kw)
        return save(self.r, 28611, ft, pos_info, hallows_id, **kw)

    # ---- 还原 ----
    def restore(self, snapshot, verify=True):
        """把 snapshot（query 的返回）原样存回。"""
        if not snapshot:
            return None
        if self.kind == "heaven":
            forms = [{"order": x.get("order", i + 1),
                      "formation_type": x.get("formation_type") or 1,
                      "pos_info": _norm_pos(x.get("pos_info")),
                      "hallows_id": x.get("hallows_id") or 0}
                     for i, x in enumerate(snapshot.get("formations") or [])]
            d = save(self.r, 25211, 0, [], 0, htype=self.info["htype"], multi=forms)
        elif self.kind == "adventure":
            pos = [{"pos": i + 1, "id": p["partner_id"]}
                   for i, p in enumerate(snapshot.get("partners") or [])]
            if not pos:
                return None
            d = save(self.r, 20605, 0, pos, 0)
        else:
            d = save(self.r, self._cmd_save(), snapshot.get("formation_type") or 1,
                     snapshot.get("pos_info") or [], snapshot.get("hallows_id") or 0,
                     **self._kw())
        if verify:
            self.query()
        return d

    def _cmd_save(self):
        return {"common": 11212, "planes": 28611, "heaven": 25211,
                "adventure": 20605}[self.kind]

    def _kw(self):
        if self.kind == "common":
            return {"type": self.info["type"]}
        if self.kind == "heaven":
            return {"htype": self.info["htype"]}
        return {}

    # ---- 展示 ----
    def readable(self, data=None):
        data = data if data is not None else (self.last or self.query())
        if not data:
            return {}
        if self.kind == "heaven":
            out = {}
            for f in (data.get("formations") or []):
                out[f.get("order", 1)] = to_readable(f.get("pos_info"))
            return out
        if self.kind == "adventure":
            return {i + 1: partner_name(p.get("partner_id"), p.get("bid"))
                    for i, p in enumerate(data.get("partners") or [])}
        return to_readable(data.get("pos_info"))

    def describe(self, data=None):
        """一行人类可读摘要。"""
        d = data if data is not None else (self.last or self.query())
        if not d:
            return f"{self.info['label']}: 无回包"
        if self.kind == "heaven":
            parts = []
            for f in (d.get("formations") or []):
                parts.append(f"队{f.get('order')} 阵法={FORM_NAME.get(f.get('formation_type'), f.get('formation_type'))}"
                             f" 神兵={HALLOWS.get(f.get('hallows_id'), f.get('hallows_id'))}"
                             f" {to_readable(f.get('pos_info'))}")
            return f"{self.info['label']}: " + " | ".join(parts)
        if self.kind == "adventure":
            return (f"{self.info['label']}: 出战={self.readable(d)} "
                    f"combat_num={d.get('combat_num')}")
        ft = d.get("formation_type")
        return (f"{self.info['label']}: 阵法={FORM_NAME.get(ft, ft)}({ft}) "
                f"神兵={HALLOWS.get(d.get('hallows_id'), d.get('hallows_id'))} "
                f"{to_readable(d.get('pos_info'))}")


# ============================================================================
# 自测（--selftest / 默认）
# ============================================================================
def _jd(d, n=400):
    return json.dumps(d, ensure_ascii=False)[:n] if d is not None else "无回包"


def _same_pos(a, b):
    """比较两组 pos_info（忽略服务端返回顺序）。"""
    def key(x):
        return sorted((int(p["pos"]), int(p["id"])) for p in (x or []))
    return key(a) == key(b)


def _same_forms(a, b):
    """比较两组 formations（忽略队内与队间顺序）。"""
    def key(x):
        return sorted((int(f.get("formation_type") or 0), int(f.get("hallows_id") or 0),
                       tuple(sorted((int(p["pos"]), int(p["id"]))
                                    for p in (f.get("pos_info") or []))))
                      for f in (x or []))
    return key(a) == key(b)


def _load_roster(r):
    """取 11000 伙伴表 + 建 partner_id->bid 映射（并落盘）。"""
    d = r.send(11000, {}, secs=12, quiet=1.5)
    if not d:
        return []
    ps = d.get("partners") or []
    learn_partners(ps)
    save_pid_cache()
    return ps


def selftest(r):
    ev = []          # 证据行

    def P(s):
        print(s)
        ev.append(s)

    P("=" * 78)
    P("脱机内布阵 · 全玩法实测")
    P("=" * 78)

    ps = _load_roster(r)
    P(f"[11000] 伙伴 {len(ps)} 个，partner_id->bid 映射 {len(_PID2BID)} 条")
    top = sorted(ps, key=lambda x: -(x.get("power") or 0))[:8]
    P(f"  战力前 8: {[(p['partner_id'], partner_name(p['partner_id'], p['bid']), p['power']) for p in top]}")

    # ---------- 1) 批量查（11213） ----------
    P("\n########## 1) 11213 批量查（一次拿全部玩法阵容） ##########")
    want = ["drama", "arena", "guildboss", "startower", "endless", "arenateam"]
    tl = [{"type": MODES[m]["type"]} for m in want]
    d = r.send(11213, {"type_list": tl}, secs=8, quiet=1.5)
    got = {}
    if d:
        got = {int(it["type"]): it for it in (d.get("info") or [])}
    for m in want:
        t = MODES[m]["type"]
        it = got.get(t)
        if it:
            P(f"  ✅ [{t:3d}] {MODES[m]['label']:<12} "
              f"阵法={FORM_NAME.get(it.get('formation_type'), it.get('formation_type'))} "
              f"神兵={HALLOWS.get(it.get('hallows_id'), it.get('hallows_id'))} "
              f"{to_readable(it.get('pos_info'))}")
        else:
            P(f"  ❌ [{t:3d}] {MODES[m]['label']} 无回包")
        time.sleep(0.2)

    # ---------- 2) 通用布阵：逐个查 + 改 1 位 + 复查 + 还原 ----------
    P("\n########## 2) 通用布阵（11211 查 / 11212 存）改一位再还原 ##########")
    cand = [p["partner_id"] for p in top]
    for m in ["arena", "guildboss", "startower", "endless"]:
        f = Formation(r, m)
        snap = f.query()
        if not snap:
            P(f"  ❌ {MODES[m]['label']}: 查无回包")
            continue
        P(f"  [{m}] 原阵容: {f.describe(snap)}")
        pos0 = _norm_pos(snap.get("pos_info"))
        ft0 = snap.get("formation_type")
        h0 = snap.get("hallows_id") or 0
        if not pos0:
            P("      原阵容为空，跳过改动")
            continue
        # 选一个「原阵容里没用到」的伙伴，改第 1 位
        used = {x["id"] for x in pos0}
        newpid = next((p for p in cand if p not in used), None)
        if newpid is None:
            P("      没有空闲伙伴可替换，跳过")
            continue
        old = pos0[0]
        trial = _norm_pos(pos0)
        set_pos(trial, old["pos"], newpid)
        d2 = save(r, 11212, ft0, trial, h0, type=MODES[m]["type"])
        P(f"      改 pos{old['pos']}: {partner_name(old['id'])} -> {partner_name(newpid)}"
          f"  回包={_jd(d2, 120)}")
        time.sleep(0.8)
        chk = f.query()
        P(f"      复查: {f.describe(chk)}")
        ok = any(int(x["pos"]) == int(old["pos"]) and int(x["id"]) == int(newpid)
                 for x in (chk or {}).get("pos_info") or [])
        P(f"      {'✅ 改动已生效' if ok else '❌ 改动未生效'}")
        # 还原
        d3 = save(r, 11212, ft0, pos0, h0, type=MODES[m]["type"])
        time.sleep(0.8)
        chk2 = f.query()
        back = _same_pos((chk2 or {}).get("pos_info"), snap.get("pos_info")) and \
               (chk2 or {}).get("formation_type") == ft0
        P(f"      还原 {_jd(d3, 80)} -> {'✅ 与原阵容一致' if back else '⚠️ 不一致'}")
        time.sleep(0.4)

    # ---------- 3) 天界副本 25210/25211 ----------
    P("\n########## 3) 天界副本（25210 查 / 25211 存） ##########")
    for m in ["heaven", "heavenboss"]:
        f = Formation(r, m)
        snap = f.query()
        P(f"  [{m}] 原: {f.describe(snap)}")
        if not snap:
            continue
        # 原样存回（25211 只存阵法，不下战）
        d2 = save(r, 25211, 0, [], 0, htype=MODES[m]["htype"],
                  multi=[{"order": x.get("order", i + 1),
                          "formation_type": x.get("formation_type") or 1,
                          "pos_info": _norm_pos(x.get("pos_info")),
                          "hallows_id": x.get("hallows_id") or 0}
                         for i, x in enumerate(snap.get("formations") or [])])
        P(f"      原样存回 -> {_jd(d2, 120)}")
        time.sleep(0.9)
        chk = f.query()
        same = _same_forms((chk or {}).get("formations"), snap.get("formations"))
        P(f"      复查: {f.describe(chk)}")
        P(f"      {'✅ 一致（服务端返回顺序与提交顺序不同，内容相同）' if same else '⚠️ 不一致'}")
        time.sleep(0.4)

    # ---------- 4) 星际开拓 28612/28611 ----------
    P("\n########## 4) 星际开拓（28612 查 / 28611 存） ##########")
    f = Formation(r, "planes")
    snap = f.query()
    P(f"  [planes] 原: {f.describe(snap)}")
    pl = r.send(28613, {}, secs=8, quiet=1.2)
    hire = [p for p in ((pl or {}).get("partners") or []) if p.get("flag") == 1]
    own = [p for p in ((pl or {}).get("partners") or []) if p.get("flag") == 0]
    P(f"  [28613] 自有 {len(own)} 租借 {len(hire)}")
    if own:
        p3 = [{"pos": i + 1, "id": p["partner_id"], "flag": 0} for i, p in enumerate(own[:3])]
        pw = r.send(28610, {"partner_ids": [{"flag": 0, "id": p["partner_id"]} for p in own[:3]]},
                    secs=6, quiet=0.9)
        P(f"  [28610] 3 人上阵战力 = {(pw or {}).get('power')}")
        d2 = save(r, 28611, 1, p3, 0)
        P(f"  [28611] 存 3 人 -> {_jd(d2, 120)}")
        time.sleep(0.9)
        P(f"      复查: {f.describe(f.query())}")
        # flag 语义证据
        bad = save(r, 28611, 1, [{"pos": 1, "id": own[0]["partner_id"], "flag": 1}], 0)
        P(f"  [flag 语义] 自有伙伴标 flag=1 -> {_jd(bad, 120)}   ← 证明 flag 是租借表开关")
        time.sleep(0.8)
        # hallows 语义
        for h in [0, 4, 7]:
            dh = save(r, 28611, 1, p3, h)
            time.sleep(0.7)
            ch = f.query() or {}
            P(f"  [hallows] hallows_id={h} -> {_jd(dh, 100)} | 复查={ch.get('hallows_id')}")
        time.sleep(0.4)
        # 还原
        P(f"  还原 -> {_jd(f.restore(snap), 100)} | {f.describe(f.query())}")
    else:
        P("  本玩法无自有伙伴（未开启），跳过")

    # ---------- 5) 陨落迷宫 20604/20605 ----------
    P("\n########## 5) 陨落迷宫（20604 查 / 20605 设置出战） ##########")
    f = Formation(r, "labyrinth")
    snap = f.query()
    P(f"  [20600 进度] {_jd(r.send(20600, {}, secs=6, quiet=0.9), 250)}")
    P(f"  [labyrinth] 原: {f.describe(snap)}")
    if top:
        p3 = from_partners([p["partner_id"] for p in top[:3]])
        d2 = save(r, 20605, 0, p3, 0)
        P(f"  [20605] 设 3 人 -> {_jd(d2, 150)}")
        if d2 and d2.get("msg"):
            P(f"      ← 客户端语义：{d2.get('msg')} 表示本轮出战伙伴已配好（非失败）")
        time.sleep(0.9)
        chk = f.query()
        P(f"      复查: {f.describe(chk)}")
        P("      ⚠️ 20605 = 客户端 requestSetForm→requestEnterAdventure，")
        P("         首次设置会顺带开启本轮冒险；已开轮时返回「夥伴已設置完成」")

    # ---------- 6) 边界规则 ----------
    P("\n########## 6) 边界规则（服务端校验原文） ##########")
    f = Formation(r, "arena")
    snap = f.query()
    ft0 = (snap or {}).get("formation_type") or 14
    h0 = (snap or {}).get("hallows_id") or 0
    pos0 = _norm_pos((snap or {}).get("pos_info"))
    a0 = pos0[0]["id"] if pos0 else (cand[0] if cand else 0)
    a1 = cand[1] if len(cand) > 1 else a0
    cases = [
        ("pos=7", {"pos_info": [{"pos": 7, "id": a0}]}),
        ("pos=0", {"pos_info": [{"pos": 0, "id": a0}]}),
        ("重复 pos", {"pos_info": [{"pos": 1, "id": a0}, {"pos": 1, "id": a1}]}),
        ("同一伙伴两位置", {"pos_info": [{"pos": 1, "id": a0}, {"pos": 2, "id": a0}]}),
        ("空阵容", {"pos_info": []}),
    ]
    for label, kw in cases:
        d2 = save(r, 11212, ft0, kw["pos_info"], h0, type=1)
        P(f"  [{label:<14}] -> {_jd(d2, 130)}")
        time.sleep(0.6)
    for ft in [0, 7, 17, 99, 1, 11]:
        d2 = save(r, 11212, ft, pos0, h0, type=1)
        P(f"  [formation_type={ft:3d}] -> {_jd(d2, 130)}")
        time.sleep(0.6)
    # 还原
    save(r, 11212, ft0, pos0, h0, type=1)
    time.sleep(0.8)
    P(f"  还原: {f.describe(f.query())}")

    # ---------- 7) 最终现场 ----------
    P("\n########## 7) 最终现场核对 ##########")
    for m in ["drama", "arena", "guildboss", "startower", "endless"]:
        ff = Formation(r, m)
        P(f"  {ff.describe(ff.query())}")
        time.sleep(0.3)
    ff = Formation(r, "planes")
    P(f"  {ff.describe(ff.query())}")
    time.sleep(0.3)
    ff = Formation(r, "heaven")
    P(f"  {ff.describe(ff.query())}")
    return ev


def list_modes():
    print(f"{'玩法键':<20}{'名称':<16}{'kind':<11}{'查':<14}{'存':<10}")
    print("-" * 71)
    for k, v in MODES.items():
        kind = v["kind"]
        q = {"common": "11211/11213", "heaven": "25210",
             "planes": "28612", "adventure": "20604"}[kind]
        s = {"common": "11212", "heaven": "25211",
             "planes": "28611", "adventure": "20605"}[kind]
        print(f"{k:<20}{v['label']:<18}{kind:<11}{q:<14}{s:<10}")
    print("\n阵法：", FORM_5, FORM_6)
    print("神兵：", HALLOWS)


def main():
    # 只把第一个 --flag 之前的位置参数当账号/密码/渠道
    pos = []
    for a in sys.argv[1:]:
        if a.startswith("--"):
            break
        pos.append(a)
    global ACC, PW, CH
    if len(pos) >= 1:
        ACC = pos[0]
    if len(pos) >= 2:
        PW = pos[1]
    if len(pos) >= 3:
        CH = pos[2]

    if "--list" in sys.argv:
        list_modes()
        return
    if "--names" in sys.argv:
        nm = build_name_cache(force=True)
        print(f"伙伴名表 {len(nm)} 条 -> {NAME_CACHE}")
        for b in list(nm)[:5]:
            print(" ", b, nm[b])
        return

    from offline_login3 import OfflineLogin
    from get_100 import R

    ol = OfflineLogin(ACC, PW, log=print, channel=CH)
    roles = ol.fetch_roles()
    if not roles:
        print("!! 取不到角色")
        return
    role = max(roles, key=lambda x: x.get("lev") or 0)
    bot = ol.connect(role)
    r = R(bot, log=print)
    print(f"=== {role.get('name')} lev={role.get('lev')} rid={role.get('rid')} ===")

    try:
        if "--query" in sys.argv:
            ms = sys.argv[sys.argv.index("--query") + 1].split(",")
            ensure_pid_map(r, ACC)
            for m in ms:
                m = m.strip()
                if not m:
                    continue
                f = Formation(r, m)
                print(f"{m:<14} {f.describe(f.query())}")
                print(f"{'':<14} readable: {json.dumps(f.readable(), ensure_ascii=False)}")
        else:
            ev = selftest(r)
            out = os.path.join(HERE, "probe_formation_result.json")
            with open(out, "w", encoding="utf-8") as fp:
                json.dump({"account": ACC, "role": role.get("name"),
                           "ts": int(time.time()), "evidence": ev},
                          fp, ensure_ascii=False, indent=1)
            print(f"\n证据已存 -> {out}")
    finally:
        try:
            bot.close()
        except Exception:
            pass


if __name__ == "__main__":
    main()
