#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""game_info"""
import argparse
import copy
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
    sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
except Exception:
    pass

import gamedata as G          # noqa: E402  （中文名表：name_of / partner_of / skill_of）

LUA_CFG = os.path.join(os.path.dirname(HERE), "src_lua", "config")
PROBE_JSON = os.path.join(HERE, "systems_probe.json")

#: 写操作命令 —— 只登记，**绝不发送**（只读纪律）
WRITE_CMDS = {
    10801, 10802, 10804, 10805,          # 邮件：提取/一键提取/删除/标记已读
    13402, 13405, 13407,                 # 商城：购买/刷新/神秘购买
    20301,                               # 领活跃宝箱
    14101, 14111, 16706, 16711, 21007,   # 签到/礼包领取
    10406,                               # 提交任务
    23201, 23202, 30401,                 # 招募
    13301, 13302, 13303, 13304, 13312,   # 好友：加/删/送
    13520, 13521, 13522, 13524, 13578,   # 公会：申请/退出/捐献/踢人
    23701, 23704, 23712,                 # 公会技能：学习/突破
    21301, 21320,                        # 公会副本：挑战/膜拜
    12910, 12913,                        # 排行：领奖
}

#: 资产字段中文名补充（`item_data.lua` 的 `data_assets_label2id` 未覆盖的）
EXTRA_ASSET_CN = {
    "lev": "等級", "exp": "經驗", "gold_acc": "累計鑽石",
    "energy_max": "派遣情報上限", "acc_recruit_hero": "累計招募",
    "favor_tool": "好感道具", "favor_times_tool": "好感次數道具",
    "play_video_tool": "視頻道具", "play_point": "觀看點數",
    "max_play_point": "觀看點數上限",
}

#: 任务状态（来自 get_100.py 实测）
QUEST_FINISH = {0: "進行中", 1: "可提交", 2: "已提交", 3: "已過期"}

#: 商城类型 -> 客户端配置表（`exchange_data.lua`）
#: 证据：`mall_window.lua:795` / `mall_son_panel.lua:337` / `score_shop_window.lua:847`
MALL_CFG = {
    1: "data_shop_exchage_gold",           # 元寶商城
    5: "data_shop_exchage_guild",          # 聯盟商店
    6: "data_shop_exchage_arena",          # 競技積分商城
    7: "data_shop_exchage_boss",           # Boss積分商城
    8: "data_shop_exchage_expediton",      # 友情/遠征商城
    16: "data_shop_exchage_guess",         # 奪寶（★ 本地配置表缺失）
    17: "data_shop_exchage_elite",         # 精英段位賽
    18: "data_shop_exchage_skin",          # 武將皮膚
    28: "data_shop_exchage_suit",          # 神裝商店
    30: "data_shop_exchage_ladder",        # 天梯爭霸商城
    31: "data_shop_exchage_seer",          # 先知殿商城
    36: "data_shop_exchage_crosschampion",  # 跨服冠軍賽商城
    37: "data_shop_exchage_peakchampion",  # 巔峰對決商城
    41: "data_shop_exchage_furniture",     # 傢俱商城
    42: "data_shop_exchage_pet",           # 家園寵物商城
    53: "data_shop_exchage_herosoul",      # 英魂商店
    82: "data_shop_exchage_secret",        # 秘境商店
}

#: 商店别名 -> (命令, 说明)
SHOP_KINDS = {
    "mystery": (13403, "神秘商店（服務端下發商品，帶價格/限購）"),
    "variety": (13403, "神秘商店（別名）"),
    "mall": (13401, "普通商城（服務端只回已買次數，商品表在客戶端配置）"),
    "guild": (26900, "公會寶庫"),
    "vault": (26900, "公會寶庫（別名）"),
    "activity": (16660, "活動兌換商店"),
    "exchange": (16660, "活動兌換商店（別名）"),
    "gift": (27800, "自選禮包商店"),
}


# ======================================================================
# 一、配置表解析（Lua 明文 -> 中文名）
# ======================================================================
_CFG_CACHE = {}


def _cfg(name):
    """读 config 目录下的 lua（带缓存）。"""
    if name in _CFG_CACHE:
        return _CFG_CACHE[name]
    p = os.path.join(LUA_CFG, name)
    try:
        t = open(p, encoding="utf-8", errors="replace").read()
    except Exception:
        t = ""
    _CFG_CACHE[name] = t
    return t


def _brace(s, i):
    """从 s[i]=='{' 起取配对花括号。"""
    depth, k, n = 0, i, len(s)
    while k < n:
        c = s[k]
        if c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
            if depth == 0:
                return s[i:k + 1]
        k += 1
    return s[i:]


def _fld(body, key):
    """取 `key=value`（去引号 / int / bool）。"""
    m = re.search(r"\b" + re.escape(key) + r"\s*=\s*"
                  r"(\"(?:[^\"\\]|\\.)*\"|'(?:[^'\\]|\\.)*'|-?\d+|true|false)",
                  body)
    if not m:
        return None
    v = m.group(1)
    if v[0] in "\"'":
        return v[1:-1]
    if v == "true":
        return True
    if v == "false":
        return False
    try:
        return int(v)
    except ValueError:
        return v


def _entries(text, marker):
    """取 `marker = { ... }` 下所有 `[k] = {...}` 条目 -> [(k, body)]。"""
    i = text.find(marker + " = {")
    if i < 0:
        i = text.find(marker + "={")
    if i < 0:
        return []
    body = _brace(text, text.find("{", i))
    out = []
    for m in re.finditer(r"\[(\d+)\]\s*=\s*\{", body):
        out.append((int(m.group(1)), _brace(body, m.end() - 1)))
    return out


def _lua_key(expr, sym2val):
    """解析 lua 表键：`6` 或 `RankConstant.RankType.ladder` -> int。"""
    e = (expr or "").strip()
    m = re.match(r"RankConstant\.RankType\.(\w+)", e)
    if m:
        return sym2val.get(m.group(1))
    try:
        return int(e)
    except ValueError:
        return None


def rank_types():
    """`rank_constant.lua` -> {type: {'key':..,'title':..}}（权威，来自客户端）。"""
    if "rank_types" in _CFG_CACHE:
        return _CFG_CACHE["rank_types"]
    p = os.path.join(os.path.dirname(LUA_CFG), "game", "rank", "rank_constant.lua")
    try:
        t = open(p, encoding="utf-8", errors="replace").read()
    except Exception:
        t = ""
    sym2val = {}
    out = {}
    i = t.find("RankConstant.RankType = {")
    if i >= 0:
        body = _brace(t, t.find("{", i))
        for m in re.finditer(r"(\w+)\s*=\s*(\d+)\s*,?\s*--\s*([^\n]*)", body):
            sym2val[m.group(1)] = int(m.group(2))
            out[int(m.group(2))] = {"key": m.group(1),
                                    "title": "",
                                    "cn": m.group(3).strip()}
    # 标题（TitleName）—— ★ 键可能是符号 `[RankConstant.RankType.ladder]`
    j = t.find("RankConstant.TitleName ={")
    if j < 0:
        j = t.find("RankConstant.TitleName = {")
    if j >= 0:
        body = _brace(t, t.find("{", j))
        for m in re.finditer(r"\[([^\]]+)\]\s*=\s*TI18N\(\"([^\"]*)\"\)", body):
            k = _lua_key(m.group(1), sym2val)
            if k is None:
                continue
            out.setdefault(k, {"key": "", "title": ""})
            out[k]["title"] = m.group(2)
    # 列标题（RankTitle）—— GUI 表头直接用
    cols = {}
    k = t.find("RankConstant.RankTitle = {")
    if k >= 0:
        body = _brace(t, t.find("{", k))
        for m in re.finditer(r"\[([^\]]+)\]\s*=\s*\{([^{}]*)\}", body):
            key = _lua_key(m.group(1), sym2val)
            if key is None:
                continue
            cols[key] = re.findall(r"TI18N\(\"([^\"]*)\"\)", m.group(2))
    _CFG_CACHE["rank_types"] = out
    _CFG_CACHE["rank_cols"] = cols
    return out


def rank_cols(rtype):
    rank_types()
    return (_CFG_CACHE.get("rank_cols") or {}).get(int(rtype)) or []


def rank_name(rtype):
    """榜单中文名：优先 `TitleName`，退化到 `RankType` 行的中文注释，再退化到符号名。"""
    d = rank_types().get(int(rtype)) or {}
    return (d.get("title") or RANK_NAME_EXTRA.get(int(rtype))
            or d.get("cn") or d.get("key") or f"#{rtype}")


#: `rank_constant.lua` 的 `RankType` **没有 1**，但实测 `12900 type=1` 有数据：
#:   · 我的 `my_val1 = 176` == 我的等級 176

#: ⇒ type=1 是**等級榜**（任务书的「1=等级榜」正确）。
RANK_NAME_EXTRA = {1: "等級榜"}

#: GUI 想做榜单下拉框可直接用这份，或用 `GameInfo.rank_types_available()` 现场重扫。
RANK_TYPES_VERIFIED = {
    "account": "demo_user", "role": "demo_user", "lev": 176, "srv_id": "ns_471",
    "with_data": [1, 2, 3, 6, 18, 40, 42, 67, 69],
    "empty": [5, 7, 8, 13, 16, 17, 19, 20, 21, 22, 24, 30, 33, 34, 39, 48,
              50, 56, 57],
    "dead": [4, 9, 10, 11, 12, 14, 15, 23, 25, 28],
    "note": "4=公會榜走 12903；6=戰力榜（任務書寫的「4=戰力榜」是錯的）；"
            "1=等級榜（實測 my_val1 == 自身等級）",
}


def mall_types():
    """`mall_const.lua` -> {type: 中文名}。

    ★ 该文件里 `MallConst.MallType` 之后还有一段**被注释掉的旧表**
      （`-- GodShop = 1, --元寶商城`），键号与正式表重复。
      用 `setdefault`（首次出现优先）保住正式表，并丢掉注释残留的脏值。
    """
    if "mall_types" in _CFG_CACHE:
        return _CFG_CACHE["mall_types"]
    p = os.path.join(os.path.dirname(LUA_CFG), "game", "mall", "mall_const.lua")
    try:
        t = open(p, encoding="utf-8", errors="replace").read()
    except Exception:
        t = ""
    out = {}
    i = t.find("MallConst.MallType =")
    if i >= 0:
        body = _brace(t, t.find("{", i))
        for m in re.finditer(r"(\w+)\s*=\s*(\d+)\s*,\s*--\s*([^\n]*)", body):
            nm = m.group(3).strip()
            if not nm or nm.startswith("-"):
                continue
            out.setdefault(int(m.group(2)), nm)
    _CFG_CACHE["mall_types"] = out
    return out


def asset_names():
    """`item_data.lua` 的 `data_assets_label2id` -> {label: 中文名}。

    label 是资产编号（1=金幣 3=鑽石 …），中文名取自 `gamedata.name_of`。
    """
    if "asset_names" in _CFG_CACHE:
        return _CFG_CACHE["asset_names"]
    t = _cfg("item_data.lua")
    out = {}
    i = t.find("data_assets_label2id = {")
    if i >= 0:
        body = _brace(t, t.find("{", i))
        for m in re.finditer(r"(\w+)\s*=\s*(\d+)\s*,", body):
            out[int(m.group(2))] = G.name_of(int(m.group(2)))
    _CFG_CACHE["asset_names"] = out
    return out


def asset_label_of(key):
    """资产字段名（如 `coin`）-> 资产编号（1）。"""
    if "asset_lbl" not in _CFG_CACHE:
        t = _cfg("item_data.lua")
        d = {}
        i = t.find("data_assets_label2id = {")
        if i >= 0:
            body = _brace(t, t.find("{", i))
            for m in re.finditer(r"(\w+)\s*=\s*(\d+)\s*,", body):
                d[m.group(1)] = int(m.group(2))
        _CFG_CACHE["asset_lbl"] = d
    return _CFG_CACHE["asset_lbl"].get(key)


def quest_names():
    """`quest_data.lua` -> {id: {'name','desc','lev'}}。"""
    if "quests" in _CFG_CACHE:
        return _CFG_CACHE["quests"]
    t = _cfg("quest_data.lua")
    out = {}
    for k, body in _entries(t, "data_get"):
        nm = _fld(body, "name")
        if nm:
            out[k] = {"name": nm, "desc": _fld(body, "desc"),
                      "lev": _fld(body, "lev")}
    _CFG_CACHE["quests"] = out
    return out


def guild_posts():
    """`guild_data.lua` 的 `data_position` -> {post: 職位名}（1=會長 2=副會長 3=成員）。"""
    if "posts" in _CFG_CACHE:
        return _CFG_CACHE["posts"]
    t = _cfg("guild_data.lua")
    out = {}
    for k, body in _entries(t, "data_position"):
        nm = _fld(body, "name")
        if nm:
            out[k] = nm
    if not out:
        out = {1: "會長", 2: "副會長", 3: "成員"}
    _CFG_CACHE["posts"] = out
    return out


def recruit_groups():
    """`recruit_data.lua` -> {group_id: 名字}（100=基礎 300=高級 …）。"""
    if "recruit" in _CFG_CACHE:
        return _CFG_CACHE["recruit"]
    t = _cfg("recruit_data.lua")
    out = {}
    for k, body in _entries(t, "data_partnersummon_data"):
        out[k] = _fld(body, "name") or f"#{k}"
    _CFG_CACHE["recruit"] = out
    return out



_ADV_EVT_CACHE = {}


def adventure_evt(evt_id):
    """★ 读陨落迷宫事件配置（`adventure_data.lua` 的 `data_adventure_event_table`）。

    ★ 数据是 `[[{evt_id, evt_type, lose, effect, ...}]]` 这种**位置数组**，
      字段名映射见 `data_adventure_event` 函数体。

    Returns:
        `{"evt_id":N, "evt_type":N, "lose":[...], "effect":[...],
          "desc":str, ...}`；找不到返回 `{}`
    """
    k = int(evt_id or 0)
    if k in _ADV_EVT_CACHE:
        return _ADV_EVT_CACHE[k]
    out = {}
    try:
        t = _cfg("adventure_data.lua")
        # ★ 定位**真正的表**（前面函数体里也有同名引用 ⇒ 用 rfind）
        i = t.rfind("data_adventure_event_table = {")
        if i >= 0:
            # ★ 表很大（245KB+），不能靠 "\n}\n" 截（会截早）
            #   ⇒ 直接用「下一段 Config.AdventureData.xxx =」当右边界
            j = t.find("Config.AdventureData.", i + 40)
            seg = t[i:j if j > i else i + 400000]
            # 找 [evt_id] = [[{...}]]
            key = "[%d] = [[" % k
            p = seg.find(key)
            if p >= 0:
                q = seg.find("]]", p)
                body = seg[p + len(key):q]
                # ★ 去掉首尾的 `{}`（格式是 `[[{a, b, ...}]]`）
                body = body.strip()
                if body.startswith("{"):
                    body = body[1:]
                if body.endswith("}"):
                    body = body[:-1]
                # 逗号切顶层
                parts, depth, cur = [], 0, ""
                for ch in body:
                    if ch == "{":
                        depth += 1
                    if ch == "}":
                        depth -= 1
                    if ch == "," and depth == 0:
                        parts.append(cur.strip())
                        cur = ""
                    else:
                        cur += ch
                if cur.strip():
                    parts.append(cur.strip())
                # 字段映射（data_adventure_event 函数体）
                names = ["evt_id", "evt_type", "lose", "effect", "unit_id",
                         "base_items", "desc", "effect_str",
                         "box_show_item", "power", "lock", "res_id",
                         "shadow", "face", "handle_type", "auto_open"]
                for n, v in zip(names, parts):
                    out[n] = v
                if out.get("evt_id"):
                    try:
                        out["evt_id"] = int(out["evt_id"])
                    except Exception:
                        pass
                for f in ("evt_type", "unit_id", "power", "lock",
                          "shadow", "auto_open"):
                    if f in out:
                        try:
                            out[f] = int(out[f])
                        except Exception:
                            pass
    except Exception:
        pass
    _ADV_EVT_CACHE[k] = out
    return out


def adventure_evt_type(evt_id):
    """★ 只要事件类型（`1守衛 2採集 3猜拳 4寶箱 5答題 ... 14商店`）。"""
    return int((adventure_evt(evt_id) or {}).get("evt_type") or 0)


def shop_cfg(table):
    """`exchange_data.lua` 的 `data_shop_exchage_*` -> [商品 dict]。"""
    ck = "shop:" + table
    if ck in _CFG_CACHE:
        return _CFG_CACHE[ck]
    t = _cfg("exchange_data.lua")
    out = []
    for k, body in _entries(t, table):
        out.append({
            "id": _fld(body, "id"), "order": _fld(body, "order"),
            "item_bid": _fld(body, "item_bid"),
            "item_name": _fld(body, "item_name"),
            "item_num": _fld(body, "item_num"),
            "price": _fld(body, "price"),
            "pay_type": _fld(body, "pay_type"),
            "limit_day": _fld(body, "limit_day"),
            "limit_week": _fld(body, "limit_week"),
            "limit_month": _fld(body, "limit_month"),
            "limit_vip": _fld(body, "limit_vip"),
            "discount": _fld(body, "discount"),
        })
    out.sort(key=lambda x: (x.get("order") or 0))
    _CFG_CACHE[ck] = out
    return out


def cn(bid):
    """bid -> 中文名（未解析时原样返回 `#数字`）。"""
    if bid in (None, ""):
        return ""
    return G.name_of(bid)


def cn_ok(bid):
    """bid -> 中文名，**未解析返回 None**（`gamedata` 会返回 `#123`，是 truthy）。"""
    if bid in (None, ""):
        return None
    n = G.name_of(bid)
    if not n or str(n).startswith("#"):
        return None
    return n


# ======================================================================
# 二、codec 保护 + 协议表修正
# ======================================================================
#: ★ 实测：`protos.json` 里 12900 的字段表是**错的**，会让 `codec.decode()`
#:   抛 struct.error，被 `R.send` 吞成「无回包」—— 看起来像服务端下线。
#:   下面是实测反推的正确结构（单条记录 78 字节，4/4 样本零残留）。
RECV_12900_FIXED = [
    {"name": "is_cluster", "type": "uint8"},
    {"name": "type", "type": "uint16"},
    {"name": "start", "type": "uint8"},
    {"name": "num", "type": "uint8"},
    {"name": "len", "type": "uint8"},
    {"name": "time", "type": "uint32"},
    {"name": "my_idx", "type": "uint16"},
    {"name": "lev", "type": "uint16"},
    {"name": "face_id", "type": "uint16"},
    {"name": "avatar_bid", "type": "uint16"},
    {"name": "name", "type": "string"},
    {"name": "my_val1", "type": "string"},
    {"name": "my_val2", "type": "string"},
    {"name": "my_val3", "type": "string"},
    {"name": "rank_list", "type": "array", "fields": [
        {"name": "rid", "type": "uint32"},
        {"name": "srv_id", "type": "string"},
        {"name": "name", "type": "string"},
        {"name": "guild_name", "type": "string"},
        {"name": "val2", "type": "uint16"},
        {"name": "face_id", "type": "uint32"},
        {"name": "avatar_bid", "type": "uint32"},
        {"name": "val1", "type": "string"},
        {"name": "val2s", "type": "string"},
        {"name": "val3s", "type": "string"},
        {"name": "idx", "type": "uint8"},
        {"name": "look_id", "type": "uint32"},
        {"name": "val4", "type": "uint16"},
        {"name": "face_update_time", "type": "uint32"},
        {"name": "face_file", "type": "string"},
    ]},
    {"name": "face_update_time", "type": "uint32"},
    {"name": "face_file", "type": "string"},
]


def apply_proto_fixes(bot, log=None):
    """把实测反推的字段表补进 codec（12900）。"""
    try:
        bot.codec.recv["12900"] = RECV_12900_FIXED
    except Exception:
        return 0
    if log:
        log("  [协议表修正] 12900 排行榜字段表已应用（protos.json 原表是错的）")
    return 1


def patch_codec(bot):
    """让「解码失败」不再伪装成「无回包」。

    ★ 血泪教训（probe_systems.py 实测）：`pump()` 里 `codec.decode()` 抛
      `struct.error` 会被 `R.send` 的 except 吞成 `None` —— 帧明明到了，
      却报「无回包」。这里兜一层，把失败标成 `_dec_err`，可区分两种情形。
    """
    codec = getattr(bot, "codec", None)
    if codec is None or getattr(codec, "_gi_patched", False):
        return codec
    orig = codec.decode

    def safe_decode(cmd, buf):
        try:
            return orig(cmd, buf)
        except Exception as e:
            return {"_raw": bytes(buf).hex() if isinstance(buf, (bytes, bytearray))
                    else str(buf),
                    "_dec_err": f"{type(e).__name__}: {str(e)[:120]}",
                    "_len": len(buf) if hasattr(buf, "__len__") else 0}

    try:
        codec.decode = safe_decode
        codec._gi_patched = True
    except Exception:
        pass
    return codec


# ======================================================================
# 三、GameInfo —— 结构化查询
# ======================================================================
def _snip(d, n=240):
    if d is None:
        return "无回包"
    try:
        s = json.dumps(d, ensure_ascii=False, default=str)
    except Exception:
        s = repr(d)
    return s if len(s) <= n else s[:n] + f"…(+{len(s)-n})"


def _status(d):
    """回包状态（与 probe_systems._status 同口径）。"""
    if d is None:
        return "无回包"
    if isinstance(d, dict):
        if d.get("_dec_err"):
            return "有回包(解码失败)"
        if d.get("code") == 1:
            return "有回包(code=1)"
        if "code" in d:
            return f"有回包(code={d.get('code')})"
        if d.get("_raw"):
            return "有回包(未定义字段)"
        if d:
            return "有回包"
    return "有回包(空)"


def _is_ok(rec):
    return str(rec.get("status", "")).startswith("有回包")


class GameInfo:
    """把 `R`（或 `ReconnectR`）包装成结构化查询器。

    一个 `r` 对应一个实例（`bind()` 缓存）。所有查询**只读**。
    """

    def __init__(self, r, log=print, secs=6.0, quiet=0.6):
        self.r = r
        self.log = log or (lambda *a: None)
        self.secs = secs
        self.quiet = quiet
        self.calls = []          # 本次会话发过的命令记录
        patch_codec(getattr(r, "bot", None))
        apply_proto_fixes(getattr(r, "bot", None), log=None)

    # ---------------- 底层 ----------------
    def q(self, cmd, vals=None, tag="", secs=None, quiet=None):
        """发一条**查询**命令，返回记录 dict（永不抛异常）。"""
        rec = {"cmd": cmd, "vals": dict(vals or {}), "tag": tag,
               "status": "未发送", "resp": None, "err": None}
        if cmd in WRITE_CMDS:
            rec["status"] = "跳过(写操作)"
            self.log(f"  [{cmd}] 跳过（写操作，只读纪律）")
            return rec
        try:
            d = self.r.send(cmd, dict(vals or {}),
                            secs=self.secs if secs is None else secs,
                            quiet=self.quiet if quiet is None else quiet)
        except Exception as e:
            rec["status"] = f"异常({type(e).__name__})"
            rec["err"] = str(e)[:200]
            self.log(f"  [{cmd}] 异常 {type(e).__name__}: {str(e)[:110]}")
            self.calls.append(rec)
            return rec
        err_send = getattr(self.r, "last_send_err", None)
        err_local = getattr(self.r, "last_local_err", None)
        if d is None and err_send is not None:
            rec["status"] = "连接断开·未探测"
            rec["err"] = f"{type(err_send).__name__}"
        elif d is None and err_local is not None:
            rec["status"] = "参数错误·本地编码失败"
            rec["err"] = f"{type(err_local).__name__}: {str(err_local)[:120]}"
        else:
            rec["status"] = _status(d)
            rec["resp"] = d
        self.calls.append(rec)
        return rec

    def can_send(self, cmd):
        """该命令在 `Proto.send` 里有没有定义（没有 ⇒ 推送型，客户端发不出）。"""
        try:
            return str(cmd) in self.r.bot.codec.send
        except Exception:
            return True

    def auto(self, cmd, vals=None, tag=""):
        """推送型命令（`Proto.send` 无定义）自动改读 frames，其余正常发。"""
        if not self.can_send(cmd):
            return self.push(cmd)
        return self.q(cmd, vals, tag=tag)

    def push(self, cmd):
        """读**推送型**命令最近一份回包（客户端发不出去，只能等服务端推）。"""
        rec = {"cmd": cmd, "vals": {}, "tag": "push", "status": "未收到推送",
               "resp": None, "err": None}
        got = None
        try:
            for c, d in self.r.bot.cli.frames:
                if c == cmd:
                    got = d
        except Exception:
            got = None
        if isinstance(got, (bytes, bytearray)):
            try:
                got = self.r.bot.codec.decode(cmd, got)
            except Exception:
                got = {"_raw": bytes(got).hex()}
        if got:
            rec["status"] = "有回包(推送)"
            rec["resp"] = got
        self.calls.append(rec)
        return rec

    def assets(self):
        """10302 资产（**推送型**：扫 frames 取最新，再发 10300 试触发）。"""
        rec = {"cmd": 10302, "vals": {}, "tag": "push",
               "status": "未收到推送", "resp": None, "err": None}
        latest = None
        try:
            for c, d in self.r.bot.cli.frames:
                if c == 10302:
                    latest = d
        except Exception:
            pass
        if isinstance(latest, (bytes, bytearray)):
            try:
                latest = self.r.bot.codec.decode(10302, latest)
            except Exception:
                latest = None
        if not isinstance(latest, dict) or not latest:
            try:
                fn = getattr(self.r, "assets", None)
                if callable(fn):
                    latest = fn()
            except Exception:
                pass
        if isinstance(latest, dict) and latest:
            rec["status"] = "有回包(推送)"
            rec["resp"] = latest
        self.calls.append(rec)
        return rec

    # ---------------- 组装工具 ----------------
    def _systems(self, recs):
        return {str(r["cmd"]): r["status"] for r in recs}

    def _evidence(self, recs, n=240):
        out = []
        for r in recs:
            if r.get("resp") is not None:
                out.append({"cmd": r["cmd"], "vals": r.get("vals"),
                            "status": r["status"], "sample": _snip(r["resp"], n)})
        return out

    def _fail(self, what, recs, err=None):
        return {"ok": False, "error": err or f"{what} 无回包",
                "systems": self._systems(recs),
                "evidence": self._evidence(recs)}

    def _asset_rows(self, a):
        """10302 -> [{key, label, name, val}]（中文名由 label->bid->name_of）。"""
        rows = []
        if not isinstance(a, dict):
            return rows
        an = asset_names()
        for k, v in a.items():
            if k.startswith("_"):
                continue
            lbl = asset_label_of(k)
            nm = an.get(lbl) if lbl else None
            nm = nm if (nm and not str(nm).startswith("#")) else None
            rows.append({"key": k, "label": lbl,
                         "name": nm or EXTRA_ASSET_CN.get(k) or k, "val": v})
        return rows

    # ================== 1. 角色信息 ==================
    def role_info(self):
        """角色（10301 基础 + 10302 资产 + 头像/框/称号/特权）。"""
        recs = [self.push(10301), self.assets(), self.q(10325),
                self.q(21500), self.q(12700), self.q(23300),
                self.auto(24500), self.q(10315, tag="self")]
        base = recs[0].get("resp") or {}
        assets = recs[1].get("resp") or {}
        faces = (recs[2].get("resp") or {}).get("face_list") or []
        frames = (recs[3].get("resp") or {}).get("avatar_frame") or []
        says = (recs[4].get("resp") or {}).get("say_frame") or []
        honors = (recs[5].get("resp") or {}).get("honor") or []
        privs = (recs[6].get("resp") or {}).get("list") or []
        # 10315 需要目标 rid/srv_id —— 自己查自己（无 rid 时优雅跳过）
        rid, srv = base.get("rid"), base.get("srv_id")
        if rid and srv:
            recs[7] = self.q(10315, {"rid": rid, "srv_id": srv}, tag="self")
        else:
            recs[7] = dict(recs[7], status="跳过(缺 rid/srv_id)")
        view = recs[7].get("resp") or {}
        if not base and not assets:
            return self._fail("角色信息", recs)
        rows = self._asset_rows(assets)
        return {
            "ok": True,
            "name": base.get("name") or view.get("name"),
            "rid": rid, "srv_id": srv,
            "lev": base.get("lev") or assets.get("lev"),
            "exp": assets.get("exp"), "exp_max": base.get("exp_max"),
            "exp_next": base.get("exp_total_nextlev"),
            "power": base.get("power"), "max_power": base.get("max_power"),
            "vip_lev": base.get("vip_lev"), "is_vip": base.get("is_vip"),
            "career": base.get("career"), "sex": base.get("sex"),
            "guild": base.get("gname"), "gid": base.get("gid"),
            "guild_lev": base.get("guild_lev"),
            "elite_lev": view.get("elite_lev"),
            "signature": base.get("signature"),
            "reg_time": base.get("reg_time"),
            "fans_num": base.get("fans_num"),
            "assets": {r["key"]: {"name": r["name"], "val": r["val"]}
                       for r in rows},
            "asset_rows": rows,
            "avatar_count": len(faces),
            "frame_count": len(frames),
            "say_frame_count": len(says),
            "titles": [{"base_id": h.get("base_id"),
                        "name": cn_ok(h.get("base_id")),
                        "expire_time": h.get("expire_time")} for h in honors],
            "privileges": [{"id": p.get("id"), "status": p.get("status"),
                            "expire_time": p.get("expire_time")} for p in privs],
            "systems": self._systems(recs),
            "evidence": self._evidence(recs),
        }

    # ================== 2. 邮件 ==================
    def mail_list(self, detail=3, board=True):
        """邮件列表 + 中文物品名（10800 列表 / 10806 详情 / 10950 公告）。

        `10806` 是**纯读**（`mail_controller.lua` 注释「請求指定的郵件返回」），
        不会标记已读 —— 标记已读是 `10805`，本模块不发。
        """
        recs = [self.q(10800, tag="list")]
        mails = (recs[0].get("resp") or {}).get("mail") or []
        if board:
            recs.append(self.q(10950, tag="board"))
        if not mails and not _is_ok(recs[0]):
            return self._fail("邮件列表", recs)
        out = []
        fetched = 0
        for m in mails:
            e = {"id": m.get("id"), "srv_id": m.get("srv_id"),
                 "subject": m.get("subject"), "type": m.get("type"),
                 "status": m.get("status"), "has_items": m.get("has_items"),
                 "send_time": m.get("send_time"), "read_time": m.get("read_time"),
                 "time_out": m.get("time_out"),
                 "read": bool(m.get("read_time")), "items": [], "assets": []}
            if detail and m.get("has_items") and fetched < detail:
                fetched += 1
                d = self.q(10806, {"id": m["id"], "srv_id": m.get("srv_id")},
                           tag="detail")
                recs.append(d)
                r = d.get("resp") or {}
                if r:
                    e["content"] = r.get("content")
                    e["from_name"] = r.get("from_name")
                    e["assets"] = [{"label": a.get("label"),
                                    "name": (asset_names().get(a.get("label"))
                                             or f"資產#{a.get('label')}"),
                                    "val": a.get("val")}
                                   for a in (r.get("assets") or [])]
                    e["items"] = [{"bid": it.get("base_id"),
                                   "name": cn(it.get("base_id")),
                                   "resolved": cn_ok(it.get("base_id")) is not None,
                                   "quantity": it.get("quantity")}
                                  for it in (r.get("items") or [])]
                    # ★ 附件可能是「资产」（assets）而非「物品」（items），
                    #   合成一份 rewards，GUI 直接用这一份就不漏。
                    e["rewards"] = (
                        [{"kind": "物品", "id": i["bid"], "name": i["name"],
                          "num": i["quantity"]} for i in e["items"]] +
                        [{"kind": "資產", "id": a["label"], "name": a["name"],
                          "num": a["val"]} for a in e["assets"]])
            out.append(e)
        board_list = []
        if board:
            br = recs[1].get("resp") or {}
            board_list = [{"type": b.get("type"), "subject": b.get("subject"),
                           "send_time": b.get("send_time")}
                          for b in (br.get("board_list") or [])]
        return {
            "ok": True, "total": len(out),
            "unread": sum(1 for e in out if not e["read"]),
            "with_items": sum(1 for e in out if e["has_items"]),
            "mails": out,
            "board": board_list,
            "detail_fetched": fetched,
            "systems": self._systems(recs),
            "evidence": self._evidence(recs),
        }

    # ================== 3. 好友 ==================
    def friend_list(self, sort="power", limit=0):
        """好友 / 申请 / 推荐 / 黑名单（13300/13311/13320/13330）。"""
        recs = [self.q(13300), self.q(13311), self.q(13320), self.q(13330)]
        r0 = recs[0].get("resp") or {}
        fl = list(r0.get("friend_list") or [])
        if not fl and not _is_ok(recs[0]):
            return self._fail("好友列表", recs)
        if sort == "power":
            fl.sort(key=lambda x: -(x.get("power") or 0))
        elif sort == "lev":
            fl.sort(key=lambda x: -(x.get("lev") or 0))
        elif sort == "online":
            fl.sort(key=lambda x: (-(x.get("is_online") or 0), -(x.get("power") or 0)))
        if limit:
            fl = fl[:limit]
        friends = [{
            "rid": f.get("rid"), "srv_id": f.get("srv_id"), "name": f.get("name"),
            "lev": f.get("lev"), "power": f.get("power"),
            "online": bool(f.get("is_online")), "guild": f.get("gname"),
            "intimacy": f.get("intimacy"), "face_id": f.get("face_id"),
            "avatar_bid": f.get("avatar_bid"),
            "partner_bid": f.get("partner_bid"),
            "partner_name": (cn_ok(f.get("partner_bid")) or
                             G.partner_name(f["partner_bid"])
                             if f.get("partner_bid") else None),
            "login_out_time": f.get("login_out_time"),
            "is_draw": f.get("is_draw"),
        } for f in fl]
        reqs = (recs[1].get("resp") or {}).get("friend_req_list") or []
        recm = (recs[2].get("resp") or {}).get("recommend_list") or []
        black = (recs[3].get("resp") or {}).get("black_list") or []
        return {
            "ok": True, "total": len(friends),
            "online": sum(1 for f in friends if f["online"]),
            "friends": friends,
            "requests": [{"rid": x.get("rid"), "name": x.get("name"),
                          "lev": x.get("lev"), "power": x.get("power")}
                         for x in reqs],
            "recommend": [{"rid": x.get("rid"), "name": x.get("name"),
                           "lev": x.get("lev"), "power": x.get("power")}
                          for x in recm],
            "black": [{"rid": x.get("rid"), "name": x.get("name"),
                       "lev": x.get("lev")} for x in black],
            "present_count": r0.get("present_count"),
            "draw_count": r0.get("draw_count"),
            "systems": self._systems(recs),
            "evidence": self._evidence(recs),
        }

    # ================== 4. 公会 ==================
    def guild_info(self, logs=10, list_page=None):
        """公会基础 + 成员 + 捐献 + 日志 + 公会战（13518/13519/13523/13577/24204）。"""
        recs = [self.q(13518), self.q(13519), self.q(13523), self.q(13577),
                self.q(24204)]
        if list_page is not None:
            recs.append(self.q(13501, {"page": list_page, "flag": 1,
                                       "num": 10, "name": ""}))
        base = recs[0].get("resp") or {}
        if not base and not _is_ok(recs[0]):
            return self._fail("公会信息", recs)
        members = (recs[1].get("resp") or {}).get("members") or []
        posts = guild_posts()
        mem = [{
            "rid": m.get("rid"), "srv_id": m.get("srv_id"), "name": m.get("name"),
            "lev": m.get("lev"), "post": m.get("post"),
            "post_name": posts.get(m.get("post"), str(m.get("post"))),
            "power": m.get("power"), "donate": m.get("donate"),
            "day_donate": m.get("day_donate"),
            "online": bool(m.get("online")), "active_lev": m.get("active_lev"),
            "vip_lev": m.get("vip_lev"),
            "join_time": m.get("join_time"), "login_time": m.get("login_time"),
        } for m in members]
        mem.sort(key=lambda x: -(x.get("power") or 0))
        donate = recs[2].get("resp") or {}
        logr = (recs[3].get("resp") or {}).get("guild_log_info_list") or []
        war = recs[4].get("resp") or {}
        out = {
            "ok": True,
            "gid": base.get("gid"), "gsrv_id": base.get("gsrv_id"),
            "name": base.get("name"), "lev": base.get("lev"),
            "members_num": base.get("members_num"),
            "members_max": base.get("members_max"),
            "leader_name": base.get("leader_name"),
            "leader_rid": base.get("rid"), "leader_srv": base.get("srv_id"),
            "sign": base.get("sign"), "exp": base.get("exp"),
            "day_exp": base.get("day_exp"), "vitality": base.get("vitality"),
            "rank_idx": base.get("rank_idx"),
            "apply_type": base.get("apply_type"),
            "apply_lev": base.get("apply_lev"),
            "members": mem,
            "donate": {"donate_exp": donate.get("donate_exp"),
                       "day_send_num": donate.get("day_send_num"),
                       "day_recv_num": donate.get("day_recv_num"),
                       "donate_list": donate.get("donate_list") or [],
                       "boxes": donate.get("boxes") or []},
            "logs": [{"time": x.get("time"), "type": x.get("type"),
                      "role_name": x.get("role_name"), "msg": x.get("msg")}
                     for x in logr[:logs]] if logs else [],
            "war": {"status": war.get("status"), "flag": war.get("flag"),
                    "start_time": war.get("start_time"),
                    "end_time": war.get("end_time")},
            "systems": self._systems(recs),
            "evidence": self._evidence(recs),
        }
        if list_page is not None:
            gs = (recs[5].get("resp") or {}).get("guilds") or []
            out["guild_page"] = {"page": list_page, "guilds": gs}
        return out

    # ================== 5. 排行榜 ==================
    def rank(self, type=6, start=1, num=10, cluster=0, top_of_all=False,
             cols=True):
        """排行榜（12900 榜数据 / 12901 更新时间 / 12902 各榜第一）。

        ★ `type` 用 `rank_constant.lua` 的 `RankConstant.RankType`：
          2=劇情 3=通天塔 4=公會(★12900 不回包, 走 12903) 5=競技場
          6=戰力 18=無盡試煉 20=徽章戰力 22=招募 30=公會戰 33=天梯
          39=精英賽 40=赤壁之戰 42=祁山之戰 48=位面 23=消費(★不回包)
        任务书写的「4=战力榜」是错的（实测 + `rank_constant.lua:17` power=6）。
        """
        rtype = int(type)
        recs = [self.q(12900, {"type": rtype, "start": start, "num": num,
                               "is_cluster": cluster}, tag="rank"),
                self.q(12901, {"type": rtype, "is_cluster": cluster},
                       tag="time")]
        if top_of_all:
            recs.append(self.q(12902, {"is_cluster": cluster}, tag="top"))
        d = recs[0].get("resp") or {}
        if not d and not _is_ok(recs[0]):
            # 公会榜特例：12900 type=4 不回包，服务端把公会榜放在 12903
            if rtype == 4:
                g = self.q(12903, {"start": start, "num": num,
                                   "is_cluster": cluster}, tag="union")
                recs.append(g)
                gd = g.get("resp") or {}
                if gd:
                    return {
                        "ok": True, "type": 4, "type_name": rank_name(4),
                        "via": "12903（聯盟排行榜；12900 對 type=4 不回包）",
                        "my_idx": gd.get("my_idx"), "len": gd.get("len"),
                        "columns": rank_cols(4) or ["排名", "公會名稱", "等級",
                                                    "成員", "總戰力"],
                        "list": [{"idx": x.get("idx"), "name": x.get("name"),
                                  "lev": x.get("lev"),
                                  "members": f"{x.get('members_num')}/"
                                             f"{x.get('members_max')}",
                                  "power": x.get("power"),
                                  "leader_name": x.get("leader_name")}
                                 for x in (gd.get("rank_list") or [])],
                        "systems": self._systems(recs),
                        "evidence": self._evidence(recs),
                    }
            return self._fail(f"排行榜 type={rtype}({rank_name(rtype)})", recs)
        titles = rank_cols(rtype) if cols else []
        lst = []
        for x in (d.get("rank_list") or []):
            row = {"idx": x.get("idx"), "rid": x.get("rid"),
                   "srv_id": x.get("srv_id"), "name": x.get("name"),
                   "guild_name": x.get("guild_name"), "lev": x.get("val2"),
                   "val1": x.get("val1"), "val2s": x.get("val2s"),
                   "val3s": x.get("val3s"), "val4": x.get("val4"),
                   "avatar_bid": x.get("avatar_bid"), "face_id": x.get("face_id")}
            # 按列标题铺平，GUI 直接当表格用
            if titles:
                cells = [row["idx"], row["name"]]
                for v in (row["val1"], row["val2s"], row["val3s"]):
                    if v not in (None, "", "0"):
                        cells.append(v)
                row["cells"] = cells
            lst.append(row)
        t = (recs[1].get("resp") or {}).get("time")
        out = {
            "ok": True, "type": rtype, "type_name": rank_name(rtype),
            "type_key": (rank_types().get(rtype) or {}).get("key"),
            "columns": titles,
            "update_time": t,
            "update_time_str": (time.strftime("%Y-%m-%d %H:%M:%S",
                                              time.localtime(t)) if t else None),
            "len": d.get("len"), "num": d.get("num"), "start": d.get("start"),
            "my": {"idx": d.get("my_idx"), "name": d.get("name"),
                   "lev": d.get("lev"), "val1": d.get("my_val1"),
                   "val2": d.get("my_val2"), "val3": d.get("my_val3"),
                   "power": d.get("my_val1")},
            "list": lst,
            "systems": self._systems(recs),
            "evidence": self._evidence(recs),
        }
        if top_of_all:
            out["top_of_all"] = [{"type": x.get("type"),
                                  "type_name": rank_name(x.get("type")),
                                  "name": x.get("name"), "val1": x.get("val1"),
                                  "lev": x.get("val2"),
                                  "guild": x.get("guild_name")}
                                 for x in ((recs[2].get("resp") or {})
                                           .get("rank_list") or [])]
        return out

    #: 扫描用的 type 全集：**1..23**（任务书提示要逐个试的范围）
    #: + `rank_constant.lua` 里其余有意义的榜（24..70 的代表值）
    SWEEP_TYPES = (list(range(1, 24)) +
                   [24, 25, 28, 30, 33, 34, 39, 40, 42, 48, 50, 56, 57,
                    67, 69])

    def rank_types_available(self, types=None, num=3, secs=3.0):
        """扫一遍哪些 `type` 真有数据（GUI 做下拉框用）。

        返回每项的 `len`（服务端报的榜单总人数）、`got`（本次返回条数）、
        `my_val1/my_val2`（我的值）、`sample`（第一条，用于辨认榜单含义）。
        """
        types = types or self.SWEEP_TYPES
        out = []
        for t in types:
            d = self.q(12900, {"type": t, "start": 1, "num": num,
                               "is_cluster": 0}, tag="sweep", secs=secs)
            r = d.get("resp") or {}
            rl = r.get("rank_list") or []
            out.append({"type": t, "name": rank_name(t),
                        "status": d["status"],
                        "len": r.get("len"), "got": len(rl),
                        "my_idx": r.get("my_idx"),
                        "my_val1": r.get("my_val1"), "my_val2": r.get("my_val2"),
                        "my_lev": r.get("lev"),
                        "sample": ({"name": rl[0].get("name"),
                                    "val1": rl[0].get("val1"),
                                    "val2": rl[0].get("val2"),
                                    "guild": rl[0].get("guild_name")}
                                   if rl else None)})
        return {"ok": True, "types": out,
                "available": [x["type"] for x in out
                              if str(x["status"]).startswith("有回包")
                              and (x["got"] or x["my_idx"])],
                "empty": [x["type"] for x in out
                          if str(x["status"]).startswith("有回包")
                          and not (x["got"] or x["my_idx"])],
                "dead": [x["type"] for x in out
                         if not str(x["status"]).startswith("有回包")],
                "systems": {"12900": "已扫 %d 个 type" % len(types)},
                "evidence": []}

    # ================== 6. 签到 ==================
    def sign_in(self):
        """签到状态（14100 / 14110 / 16705 月卡 / 21100 七天 / 24502 VIP礼）。"""
        recs = [self.q(14100), self.q(14110), self.q(16705), self.q(21100),
                self.q(21008), self.q(21006), self.q(24502), self.q(20300)]
        d0 = recs[0].get("resp") or {}
        if not d0 and not _is_ok(recs[0]):
            return self._fail("签到信息", recs)
        d1 = recs[1].get("resp") or {}
        card = recs[2].get("resp") or {}
        seven = (recs[3].get("resp") or {}).get("status_list") or []
        daily = recs[4].get("resp") or {}
        gift = recs[5].get("resp") or {}
        vip = (recs[6].get("resp") or {}).get("list") or []
        box = (recs[7].get("resp") or {}).get("activity_box") or []
        st = {0: "未簽到", 1: "已簽到", 2: "可補簽", 3: "已領取"}
        seven_st = {0: "不可領", 1: "可領", 2: "已領", 3: "已領"}
        return {
            "ok": True,
            "signin": {"day": d0.get("day"),
                       "status": d0.get("status"),
                       "status_name": st.get(d0.get("status"),
                                             str(d0.get("status")))},
            "login_10000": {"login_day": d1.get("login_day"),
                            "reward_day": d1.get("reward_day")},
            "month_card": {"card1_days": card.get("card1_days"),
                           "card1_end_time": card.get("card1_end_time"),
                           "card1_acc": card.get("card1_acc"),
                           "card1_rewarded": card.get("card1_is_reward"),
                           "card2_days": card.get("card2_days"),
                           "card2_end_time": card.get("card2_end_time"),
                           "card2_acc": card.get("card2_acc"),
                           "card2_rewarded": card.get("card2_is_reward")},
            "seven_day": [{"day": x.get("day"), "status": x.get("status"),
                           "status_name": seven_st.get(x.get("status"),
                                                       str(x.get("status")))}
                          for x in seven],
            "daily_gift": {"status": daily.get("status"),
                           "first_gift": gift.get("first_gift") or []},
            "vip_privilege_gift": [{"id": x.get("id"), "status": x.get("status"),
                                    "expire_time": x.get("expire_time")}
                                   for x in vip],
            "activity_box": box,
            "systems": self._systems(recs),
            "evidence": self._evidence(recs),
        }

    # ================== 7. 活动 ==================
    def activities(self, detail=6, sweep_charge=True):
        """活动列表（16601 日曆 / 16602 未領 / 16620 子活動 / 21022 充值店）。"""
        recs = [self.q(16601), self.q(16602)]
        hl = (recs[0].get("resp") or {}).get("holiday_list") or []
        if not hl and not _is_ok(recs[0]):
            return self._fail("活动日历", recs)
        unclaimed = {x.get("bid"): x.get("can_get_num")
                     for x in ((recs[1].get("resp") or {}).get("holiday_list") or [])}
        now = int(time.time())
        items = []
        for h in hl:
            bid = h.get("bid")
            items.append({
                "bid": bid, "title": h.get("title"), "title2": h.get("title2"),
                "camp_id": h.get("camp_id"), "panel_type": h.get("panel_type"),
                "sort_val": h.get("sort_val"), "ico": h.get("ico"),
                "remain_sec": h.get("remain_sec"),
                "running": (h.get("remain_sec") or 0) > 0,
                "can_get_num": unclaimed.get(bid, 0),
                "cli_type": h.get("cli_type"),
                "cli_type_name": h.get("cli_type_name"),
                "aim_title": h.get("aim_title"),
            })
        items.sort(key=lambda x: (-(x.get("can_get_num") or 0),
                                  -(x.get("remain_sec") or 0)))
        # 子活动详情（16620 需要 id_list）
        subs = []
        if detail:
            ids = [{"id": x["bid"]} for x in items[:detail] if x.get("bid")]
            if ids:
                d = self.q(16620, {"id_list": ids}, tag="sub")
                recs.append(d)
                subs = [{"bid": x.get("bid"), "finish": x.get("finish"),
                         "remain_sec": x.get("remain_sec"),
                         "title": next((y["title"] for y in items
                                        if y["bid"] == x.get("bid")), None),
                         "client_reward": x.get("client_reward"),
                         "args": x.get("args")}
                        for x in ((d.get("resp") or {}).get("holiday_list") or [])]
        out = {
            "ok": True, "total": len(items),
            "running": sum(1 for x in items if x["running"]),
            "claimable": sum(1 for x in items if x["can_get_num"]),
            "list": items,
            "sub_details": subs,
            "systems": self._systems(recs),
            "evidence": self._evidence(recs),
        }
        if sweep_charge:
            d = self.q(21022, tag="charge")
            recs.append(d)
            mt = mall_types()
            out["charge_shops"] = [{"id": x.get("id"),
                                    "name": mt.get(x.get("id"), f"#{x.get('id')}")}
                                   for x in ((d.get("resp") or {}).get("open_id") or [])]
            d2 = self.q(28700, tag="warorder")
            recs.append(d2)
            wo = d2.get("resp") or {}
            if wo:
                out["war_order"] = {"period": wo.get("period"),
                                    "cur_day": wo.get("cur_day"),
                                    "lev": wo.get("lev"), "exp": wo.get("exp"),
                                    "end_time": wo.get("end_time"),
                                    "tasks": wo.get("list") or []}
            out["systems"] = self._systems(recs)
            out["evidence"] = self._evidence(recs)
        return out

    # ================== 8. 商店 ==================
    def shop_list(self, kind="mystery", mall_type=None):
        """商店商品（kind: mystery/mall/guild/activity/gift；或直接给 mall_type）。

        * `mystery` 13403 —— **服务端下发商品**（含价格/限购）
        * `mall`    13401 —— 服务端只回「已买次数」，商品表在客户端配置
          `exchange_data.lua`，本函数**两边合并**（`item_name` 来自配置）
        * `guild`   26900 公会宝库 / `activity` 16660 活动兑换 / `gift` 27800 自选礼包
        """
        if mall_type is not None:
            kind = mall_type
        if isinstance(kind, int) or (isinstance(kind, str) and kind.isdigit()):
            mt = int(kind)
            recs = [self.q(13401, {"type": mt}, tag="mall")]
            d = recs[0].get("resp") or {}
            if not _is_ok(recs[0]):
                return self._fail(f"商城 type={mt}", recs)
            bought = {}
            for it in (d.get("item_list") or []):
                ext = it.get("ext") or []
                bought[it.get("item_id")] = (ext[0].get("val") if ext else 0)
            table = MALL_CFG.get(mt)
            goods = []
            if table:
                for g in shop_cfg(table):
                    g2 = dict(g)
                    g2["has_buy"] = bought.get(g.get("id"), 0)
                    g2["item_cn"] = cn_ok(g.get("item_bid")) or g.get("item_name")
                    g2["price"] = g2.get("price")
                    goods.append(g2)
            return {
                "ok": True, "kind": mt,
                "kind_name": mall_types().get(mt, f"#{mt}"),
                "desc": f"普通商城（13401 type={mt}）—— 商品表在客戶端配置"
                        f"{table or '（未收錄）'}，服務端只回已買次數",
                "config_table": table,
                "config_found": bool(goods),
                "server_state": bought,
                "shops": [{"type": mt, "name": mall_types().get(mt, f"#{mt}"),
                           "code": d.get("code"), "msg": d.get("msg"),
                           "count": len(bought), "goods": goods}],
                "goods": goods,
                "total_goods": len(goods),
                "note": (None if goods else
                         "客戶端配置表缺失（MALL_CFG 未收錄該類型），"
                         "只有服務端已買次數"),
                "systems": self._systems(recs),
                "evidence": self._evidence(recs),
            }

        key = str(kind).lower()
        if key not in SHOP_KINDS:
            return {"ok": False,
                    "error": f"未知 kind={kind}；可用：{sorted(SHOP_KINDS)} "
                             f"或直接传 mall_type 数字"}
        cmd, desc = SHOP_KINDS[key]
        if cmd == 13403:
            recs = [self.q(13403, {"type": 2}, tag="mystery#2"),
                    self.q(13403, {"type": 4}, tag="mystery#4"),
                    self.q(13403, {"type": 9}, tag="mystery#9"),
                    self.q(13403, {"type": 34}, tag="mystery#34")]
            shops = []
            for rec in recs:
                r = rec.get("resp") or {}
                if not _is_ok(rec):
                    continue
                mt = r.get("type")
                goods = []
                for it in (r.get("item_list") or []):
                    goods.append({
                        "item_id": it.get("item_id"),
                        "name": cn_ok(it.get("item_id")) or f"#{it.get('item_id')}",
                        "num": it.get("item_num"), "price": it.get("price"),
                        "pay_type": it.get("pay_type"),
                        "order": it.get("order"),
                        "has_buy": it.get("has_buy"),
                        "limit_count": it.get("limit_count"),
                        "limit_day": it.get("limit_day"),
                        "limit_week": it.get("limit_week"),
                        "limit_month": it.get("limit_month"),
                        "discount": it.get("discount"),
                    })
                shops.append({"type": mt,
                              "name": mall_types().get(mt, f"#{mt}"),
                              "count": r.get("count"),
                              "free_count": r.get("free_count"),
                              "num": r.get("num"),
                              "refresh_time": r.get("refresh_time"),
                              "code": r.get("code"), "msg": r.get("msg"),
                              "goods": goods})
            ok = any(s["goods"] for s in shops)
            return {"ok": ok, "kind": "mystery", "desc": desc,
                    "shops": shops, "total_goods": sum(len(s["goods"])
                                                       for s in shops),
                    "note": ("13403 只对部分商城类型有效（实测 2/4/9/34 有商品，"
                             "其余回 code=0「該商城類型錯誤」）"),
                    "systems": self._systems(recs),
                    "evidence": self._evidence(recs)}
        if cmd == 13401:
            return self.shop_list(mall_type=1)
        if cmd == 26900:
            recs = [self.q(26900, tag="vault"), self.q(26903, tag="board")]
            r = recs[0].get("resp") or {}
            if not _is_ok(recs[0]):
                return self._fail("公会宝库", recs)
            goods = [{"id": x.get("id"), "bid": x.get("base_id"),
                      "name": cn(x.get("base_id")), "num": x.get("num"),
                      "score": x.get("score"),
                      "end_time": x.get("end_time")} for x in (r.get("item_list") or [])]
            return {"ok": True, "kind": "guild", "desc": desc, "goods": goods,
                    "day_buy": r.get("day_buy") or [],
                    "board": (recs[1].get("resp") or {}).get("board_list") or [],
                    "systems": self._systems(recs),
                    "evidence": self._evidence(recs)}
        if cmd == 16660:
            recs = [self.q(16660, tag="exchange")]
            r = recs[0].get("resp") or {}
            if not _is_ok(recs[0]):
                return self._fail("活动兑换", recs)
            ex = []
            for h in (r.get("holiday_exchanges") or []):
                items = []
                for e in (h.get("exchange_list") or []):
                    items.append({
                        "aim": e.get("aim"), "aim_str": e.get("aim_str"),
                        "expend_id": e.get("expend_id"),
                        "expend_name": cn(e.get("expend_id")),
                        "expend_num": e.get("expend_num"),
                        "buy_count": e.get("buy_count"),
                        "limit_buy": e.get("limit_buy"),
                        "gain": [{"bid": i.get("bid"), "name": cn(i.get("bid")),
                                  "num": i.get("num")}
                                 for i in (e.get("item_list") or [])]})
                ex.append({"bid": h.get("bid"),
                           "exchange_name": h.get("exchange_name"),
                           "end_time": h.get("end_time"),
                           "need_id": h.get("need_id"),
                           "need_name": cn(h.get("need_id")),
                           "items": items})
            return {"ok": True, "kind": "activity", "desc": desc,
                    "exchanges": ex, "systems": self._systems(recs),
                    "evidence": self._evidence(recs)}
        # 27800 自选礼包
        recs = [self.q(27800, tag="gift")]
        r = recs[0].get("resp") or {}
        if not _is_ok(recs[0]):
            return self._fail("自选礼包", recs)
        goods = []
        for g in (r.get("list") or []):
            goods.append({
                "id": g.get("id"), "name": g.get("res_name"),
                "price": g.get("price"), "original_price": g.get("original_price"),
                "buy_num": g.get("buy_num"), "limit_num": g.get("limit_num"),
                "end_time": g.get("end_time"),
                "awards": [{"bid": a.get("item_id"),
                            "name": cn(a.get("item_id")),
                            "num": a.get("item_num")}
                           for a in (g.get("award_list") or [])]})
        return {"ok": True, "kind": "gift", "desc": desc, "goods": goods,
                "systems": self._systems(recs),
                "evidence": self._evidence(recs)}

    # ================== 9. 抽卡 ==================
    def gacha_info(self, theme_groups=range(2, 10)):
        """卡池（23200 卡池列表 + 30400 综合主题 group_id 2..9）。"""
        recs = [self.q(23200, tag="recruit")]
        r = recs[0].get("resp") or {}
        if not _is_ok(recs[0]):
            return self._fail("召唤信息", recs)
        groups = recruit_groups()
        pools = []
        for g in (r.get("recruit_list") or []):
            gid = g.get("group_id")
            draws = []
            for d in (g.get("draw_list") or []):
                kv = {k.get("key"): (k.get("str_val") or k.get("val"))
                      for k in (d.get("kv_list") or [])}
                draws.append({"times": d.get("times"), "kv": kv})
            pools.append({"group_id": gid, "name": groups.get(gid, f"#{gid}"),
                          "draws": draws})
        themes = []
        for gid in theme_groups:
            d = self.q(30400, {"group_id": int(gid)}, tag="theme")
            recs.append(d)
            rr = d.get("resp") or {}
            et = rr.get("end_time")
            themes.append({"group_id": int(gid), "end_time": et,
                           "open": bool(et and et > time.time()),
                           "end_time_str": (time.strftime(
                               "%Y-%m-%d %H:%M:%S", time.localtime(et))
                               if et else None),
                           "status": d["status"]})
        return {
            "ok": True,
            "is_share": r.get("is_share"), "is_day_share": r.get("is_day_share"),
            "must_five_num": r.get("must_five_num"),
            "pools": pools,
            "themes": themes,
            "note": "23200 的 group_id 100=基礎/200=友情/300=高級/400=積分/"
                    "500=冰海/600=熔岩/700=暴風（recruit_data.lua）；"
                    "30400 綜合主題 group_id 是 2..9（1 只回 end_time）",
            "systems": self._systems(recs),
            "evidence": self._evidence(recs),
        }

    # ================== 10. 任务 ==================
    def task_list(self, include_achieve=True):
        """任务（10400 日常 + 16400/25810 成就 + 20300 活跃宝箱）。"""
        recs = [self.q(10400, tag="quest")]
        r = recs[0].get("resp") or {}
        if not _is_ok(recs[0]):
            return self._fail("任务列表", recs)
        qn = quest_names()
        quests = []
        for q in (r.get("quest_list") or []):
            qid = q.get("id")
            pr = (q.get("progress") or [{}])[0]
            cfg = qn.get(qid) or {}
            quests.append({
                "id": qid, "name": cfg.get("name") or f"#{qid}",
                "desc": cfg.get("desc"), "lev": cfg.get("lev"),
                "finish": q.get("finish"),
                "finish_name": QUEST_FINISH.get(q.get("finish"),
                                                str(q.get("finish"))),
                "value": pr.get("value"), "target": pr.get("target_val"),
                "accept_time": q.get("accept_time"),
            })
        quests.sort(key=lambda x: (x.get("finish") != 1, x.get("id") or 0))
        out = {
            "ok": True, "total": len(quests),
            "committable": sum(1 for q in quests if q["finish"] == 1),
            "quests": quests,
            "systems": self._systems(recs),
            "evidence": self._evidence(recs),
        }
        if include_achieve:
            d = self.q(16400, tag="achieve")
            recs.append(d)
            fl = (d.get("resp") or {}).get("feat_list") or []
            out["achieve"] = [{"id": x.get("id"), "finish": x.get("finish"),
                               "value": ((x.get("progress") or [{}])[0]
                                         .get("value")),
                               "target": ((x.get("progress") or [{}])[0]
                                          .get("target_val")),
                               "end_time": x.get("end_time")}
                              for x in fl]
            out["achieve_total"] = len(fl)
            d2 = self.q(25810, tag="practice")
            recs.append(d2)
            rr = d2.get("resp") or {}
            out["practice"] = [{"id": x.get("id"), "finish": x.get("finish"),
                                "value": ((x.get("progress") or [{}])[0]
                                          .get("value")),
                                "target": ((x.get("progress") or [{}])[0]
                                           .get("target_val"))}
                               for x in (rr.get("feat_list") or [])]
            out["practice_done"] = rr.get("finish_list") or []
            d3 = self.q(20300, tag="box")
            recs.append(d3)
            out["activity_box"] = (d3.get("resp") or {}).get("activity_box") or []
            out["systems"] = self._systems(recs)
            out["evidence"] = self._evidence(recs)
        return out

    # ================== 附加：只读性自证 ==================
    def mail_readcheck(self):
        """证明 `10806`（读详情）**不会**把邮件标记为已读。

        做法：10800 → 10806（取详情）→ 10800，比较同一封的 `read_time`。
        `10805` 才是「讀取郵件」（标记已读），本模块**不发**。
        """
        a = self.q(10800, tag="before")
        mails = (a.get("resp") or {}).get("mail") or []
        if not mails:
            return {"ok": False, "error": "10800 无邮件", "systems":
                    self._systems([a])}
        m0 = mails[0]
        before = {m.get("id"): m.get("read_time") for m in mails}
        d = self.q(10806, {"id": m0["id"], "srv_id": m0.get("srv_id")},
                   tag="detail")
        b = self.q(10800, tag="after")
        after = {m.get("id"): m.get("read_time")
                 for m in ((b.get("resp") or {}).get("mail") or [])}
        changed = [k for k in before
                   if k in after and before[k] != after[k]]
        return {
            "ok": True,
            "mail_id": m0["id"],
            "read_time_before": before.get(m0["id"]),
            "read_time_after": after.get(m0["id"]),
            "changed_mails": changed,
            "read_only": not changed,
            "verdict": ("✅ 10806 純讀，未改變任何郵件的 read_time"
                        if not changed else
                        f"⚠️ 有 {len(changed)} 封郵件的 read_time 變了"),
            "systems": self._systems([a, d, b]),
            "evidence": self._evidence([a, d, b]),
        }

    # ================== 附加：图鉴 / 挂机剧情 ==================
    def pokedex(self, partner_id=None):
        """图鉴（11040 全量 / 11060 单体 / 11041 评论）。"""
        recs = [self.q(11040)]
        r = recs[0].get("resp") or {}
        if not _is_ok(recs[0]):
            return self._fail("图鉴", recs)
        ps = []
        for p in (r.get("partners") or []):
            pid = p.get("partner_id")
            info = G.partner_of(pid) or {}
            ps.append({"bid": pid, "name": info.get("name") or cn(pid),
                       "max_star": p.get("max_star"),
                       "star": info.get("init_star"),
                       "camp": info.get("camp")})
        out = {"ok": True, "total": len(ps), "all_star": r.get("all_star"),
               "lev": r.get("lev"),
               "decompose": r.get("decompose_partners") or [],
               "partners": ps,
               "systems": self._systems(recs),
               "evidence": self._evidence(recs)}
        if partner_id:
            d = self.q(11060, {"partner_id": partner_id, "channel": 1})
            recs.append(d)
            out["one"] = d.get("resp")
            out["systems"] = self._systems(recs)
        return out

    def hangji(self):
        """挂机 + 剧情（13017 挂机时长 / 13000 剧情 / 13006 速战 / 13020 进度）。"""
        recs = [self.q(13017), self.q(13000), self.q(13006), self.q(13020),
                self.q(13030)]
        r0 = recs[0].get("resp") or {}
        if not _is_ok(recs[0]) and not _is_ok(recs[1]):
            return self._fail("挂机剧情", recs)
        dun = recs[1].get("resp") or {}
        fast = recs[2].get("resp") or {}
        prog = (recs[3].get("resp") or {}).get("val")
        # ★ `battle_drama_map_windows.lua:148` → `val/1000 .. "%"`（客户端算法）
        prog_pct = round(prog / 1000.0, 3) if isinstance(prog, (int, float)) else None
        return {
            "ok": True,
            "hook_time": r0.get("hook_time"),
            "hook_items": [{"bid": x.get("bid"), "name": cn(x.get("bid")),
                            "num": x.get("num")}
                           for x in (r0.get("list") or [])],
            "story": {"mode": dun.get("mode"), "chapter_id": dun.get("chapter_id"),
                      "dun_id": dun.get("dun_id"), "status": dun.get("status"),
                      "max_dun_id": dun.get("max_dun_id"),
                      "auto_num": dun.get("auto_num"),
                      "auto_num_max": dun.get("auto_num_max")},
            "fast_combat": {"num": fast.get("fast_combat_num"),
                            "max": fast.get("fast_combat_max"),
                            "free": fast.get("fast_combat_free_num"),
                            "is_auto": fast.get("is_auto_combat")},
            "progress_val": prog,
            "progress_pct": prog_pct,     # 已按 val/1000 换算（客户端口径）
            "material_dungeons": (recs[4].get("resp") or {}).get("list") or [],            "systems": self._systems(recs),
            "evidence": self._evidence(recs),
        }


# ======================================================================
# 四、模块级接口（任务书要求的签名）
# ======================================================================
_BOUND = {}


def bind(r, **kw):
    """给 `r` 绑定/复用 GameInfo（同一 `r` 只建一次）。"""
    key = id(r)
    gi = _BOUND.get(key)
    if gi is None or gi.r is not r:
        gi = GameInfo(r, **kw)
        _BOUND[key] = gi
    return gi


def role_info(r, **kw):
    """角色信息（等级/经验/战力/资产）。"""
    return bind(r).role_info(**kw)


def mail_list(r, **kw):
    """邮件列表（带中文物品名）。"""
    return bind(r).mail_list(**kw)


def friend_list(r, **kw):
    """好友列表。"""
    return bind(r).friend_list(**kw)


def guild_info(r, **kw):
    """公会信息 + 成员。"""
    return bind(r).guild_info(**kw)


def rank(r, type=6, **kw):
    """排行榜（默认 type=6 戰力榜，见 `rank_constant.lua`）。"""
    return bind(r).rank(type=type, **kw)


def sign_in(r, **kw):
    """签到状态。"""
    return bind(r).sign_in(**kw)


def activities(r, **kw):
    """活动列表（有哪些在开）。"""
    return bind(r).activities(**kw)


def shop_list(r, kind="mystery", **kw):
    """商店商品。"""
    return bind(r).shop_list(kind=kind, **kw)


def gacha_info(r, **kw):
    """卡池信息。"""
    return bind(r).gacha_info(**kw)


def task_list(r, **kw):
    """任务列表。"""
    return bind(r).task_list(**kw)


def pokedex(r, **kw):
    """图鉴。"""
    return bind(r).pokedex(**kw)


def hangji(r, **kw):
    """挂机 + 剧情。"""
    return bind(r).hangji(**kw)


#: 主查询（`--all` 会全跑）
ALL_FUNCS = [
    ("role", "角色信息", role_info, {}),
    ("mail", "邮件", mail_list, {}),
    ("friend", "好友", friend_list, {}),
    ("guild", "公会", guild_info, {}),
    ("rank", "排行榜", rank, {"type": 6}),
    ("signin", "签到", sign_in, {}),
    ("activity", "活动", activities, {}),
    ("shop", "商店(神秘)", shop_list, {"kind": "mystery"}),
    ("gacha", "抽卡", gacha_info, {}),
    ("task", "任务", task_list, {}),
]

#: 附加查询（不参与 `--all`，按需 `--pokedex` / `--hangji` 调用）
EXTRA_FUNCS = [
    ("pokedex", "图鉴", pokedex, {}),
    ("hangji", "挂机剧情", hangji, {}),
]

ALL_KNOWN = ALL_FUNCS + EXTRA_FUNCS


def func_name(key):
    for k, n, _f, _kw in ALL_KNOWN:
        if k == key:
            return n
    return key


def all_info(r, log=print, only=None, gi=None):
    """全部查一遍。**一个系统失败不影响其它**（逐个 try/except）。

    `gi` 省略时按 `r` 绑定（`bind()`）；传入可复用调用方的实例
    （这样 `gi.calls` 能统计到全部命令）。
    """
    out = {}
    if gi is None:
        gi = bind(r)
    for key, name, fn, kw in ALL_FUNCS:
        if only and key not in only:
            continue
        log(f"\n{'='*72}\n【{name}】{key}\n{'='*72}")
        t0 = time.time()
        try:
            d = fn(r, **kw)
        except Exception as e:                      # ★ 优雅降级
            d = {"ok": False, "error": f"{type(e).__name__}: {str(e)[:200]}"}
            log(f"  ⚠️ {name} 异常 {type(e).__name__}: {str(e)[:140]}")
        d["_elapsed"] = round(time.time() - t0, 2)
        out[key] = d
        if d.get("ok"):
            log(f"  ✅ {name} ok（{d['_elapsed']}s） {_summ(key, d)}")
        else:
            log(f"  ❌ {name} 失败：{d.get('error')}")
    return out


def _summ(key, d):
    """给 CLI 打印用的一句话摘要。"""
    try:
        if key == "role":
            return (f"{d.get('name')} lev={d.get('lev')} "
                    f"power={d.get('power')} 資產{len(d.get('asset_rows') or [])}項")
        if key == "mail":
            return f"{d.get('total')}封 未讀{d.get('unread')} 帶附件{d.get('with_items')}"
        if key == "friend":
            return f"{d.get('total')}好友 在線{d.get('online')} 申請{len(d.get('requests') or [])}"
        if key == "guild":
            return (f"{d.get('name')} lev={d.get('lev')} "
                    f"成員{len(d.get('members') or [])} 日志{len(d.get('logs') or [])}")
        if key == "rank":
            return (f"{d.get('type_name')} 共{d.get('len')}名 我的名次={d.get('my',{}).get('idx')} "
                    f"前{len(d.get('list') or [])}名")
        if key == "signin":
            return (f"簽到 day={d.get('signin',{}).get('day')} "
                    f"{d.get('signin',{}).get('status_name')}")
        if key == "activity":
            return f"{d.get('total')}個 進行中{d.get('running')} 可領{d.get('claimable')}"
        if key == "shop":
            return f"{d.get('total_goods')}件商品（{len(d.get('shops') or [])}個店）"
        if key == "gacha":
            return (f"{len(d.get('pools') or [])}個卡池 "
                    f"{sum(1 for t in (d.get('themes') or []) if t.get('open'))}個主題開啟")
        if key == "task":
            return (f"{d.get('total')}個任務 可提交{d.get('committable')} "
                    f"成就{d.get('achieve_total')}")
    except Exception:
        pass
    return ""


# ======================================================================
# 五、离线回放（不登录也能看结构）—— 从 systems_probe.json 取真实回包
# ======================================================================
class _StubCodec:
    def __init__(self):
        self.send = {}
        self.recv = {}

    def decode(self, cmd, buf):
        return {"_raw": buf.hex() if hasattr(buf, "hex") else str(buf)}


class _StubCli:
    def __init__(self, frames):
        self.frames = frames
        self.sock = True


class _StubBot:
    def __init__(self, frames):
        self.cli = _StubCli(frames)
        self.codec = _StubCodec()
        self.assets = {}


class OfflineR:
    """**离线回放**：用 `systems_probe.json` 里已实测的回包冒充 `R`。

    用途：GUI 开发者 / 自检**不用登录**就能看到每个函数的返回结构；
    也让本模块能在无网络、无账号时被 import 测试。

        r = OfflineR()          # 默认读 systems_probe.json
        GI.role_info(r)
    """

    def __init__(self, path=None, log=None):
        self.path = path or PROBE_JSON
        self.log = log
        self.rows = []
        self.by = {}
        try:
            d = json.load(open(self.path, encoding="utf-8"))
        except Exception as e:
            raise SystemExit(f"读不到 {self.path}: {e}")
        self.meta = {k: v for k, v in d.items()
                     if k not in ("rows", "by_system", "dead", "broken")}
        for x in d.get("rows") or []:
            if not isinstance(x.get("resp"), dict):
                continue
            cmd = int(x["cmd"])
            self.rows.append(x)
            self.by.setdefault(cmd, []).append(x)
        frames = [(int(x["cmd"]), x["resp"]) for x in self.rows]
        self.bot = _StubBot(frames)
        self.last_send_err = None
        self.last_local_err = None
        self.hits = {}

    def _pick(self, cmd, vals):
        """按参数挑回包。

        ★ 严格匹配：`vals` 里的每个键都必须在记录里对上；
          对不上就返回 `None`（＝真没这个参数组合的回包），
          否则离线回放会把「type=6 的榜」当成「type=4 的榜」返回，
          让 GUI 开发者看到假数据。
        """
        cands = self.by.get(int(cmd)) or []
        if not cands:
            return None
        if vals:
            for x in cands:
                v = x.get("vals") or {}
                if all(k in v and v.get(k) == val for k, val in vals.items()):
                    return x
            return None
        return cands[0]

    def send(self, cmd, vals=None, secs=None, quiet=None):
        x = self._pick(cmd, vals or {})
        self.hits[int(cmd)] = self.hits.get(int(cmd), 0) + 1
        if x is None:
            return None
        return copy.deepcopy(x["resp"])

    def assets(self, *a, **k):
        x = self._pick(10302, {})
        return copy.deepcopy(x["resp"]) if x else {}

    def alive(self):
        return True

    def close(self):
        pass


# ======================================================================
# 六、CLI
# ======================================================================

DEFAULT_ACCOUNTS = []


def pick_account(accounts, log=print, min_lev=30):
    """依次登录，跳过最高角色等级 < min_lev 的账号。

    ★ 实测：低等级账号会让大量系统误报「无回包」（未解锁 ≠ 服务端下线）。
    """
    from offline_login3 import OfflineLogin
    last = None
    for i, (acc, pw) in enumerate(accounts):
        log(f"\n[登录] 尝试 {acc} …")
        try:
            ol = OfflineLogin(acc, pw, log=log)
            roles = ol.fetch_roles()
        except Exception as e:
            log(f"[登录] {acc} 异常 {type(e).__name__}: {e}")
            last = e
            time.sleep(3)
            continue
        if not roles:
            log(f"[登录] ❌ {acc} 无角色（{getattr(ol, 'last_error', '')}）")
            time.sleep(3)
            continue
        top = max(roles, key=lambda x: x.get("lev") or 0)
        lev = top.get("lev") or 0
        log(f"[登录] ✅ {acc} 角色 {len(roles)} 個，最高 {top.get('name')} "
            f"lev={lev} @{top.get('srv_id')}")
        if lev < min_lev and i + 1 < len(accounts):
            log(f"[登录] ⚠️ {acc} 等級過低（{lev} < {min_lev}），換下一個")
            last = RuntimeError(f"{acc} lev={lev} 過低")
            time.sleep(3)
            continue
        return ol, roles, acc
    raise SystemExit(f"全部账号登录失败: {last}")


def connect(accounts=None, log=print, min_lev=30):
    """登录并进服，返回 (r, ol, role, account)。"""
    from get_100 import R
    accounts = accounts or DEFAULT_ACCOUNTS
    ol, roles, acc = pick_account(accounts, log=log, min_lev=min_lev)
    top = max(roles, key=lambda x: x.get("lev") or 0)
    bot = ol.connect(top)
    if not bot:
        raise SystemExit("进服失败")
    log(f"\n★ 已进服 {top.get('name')} lev={top.get('lev')} "
        f"@{top.get('srv_id')}（账号 {acc}）")
    patch_codec(bot)
    apply_proto_fixes(bot, log=log)
    r = R(bot, log=log)
    return r, ol, top, acc


def show(key, name, d, sample=3):
    """把一个结构化结果打印成人能看的表（并留 3 条样例 JSON）。"""
    print(f"\n{'='*76}\n【{name}】\n{'='*76}")
    if not d.get("ok"):
        print(f"  ❌ 失败：{d.get('error')}")
    if key == "role":
        print(f"  {d.get('name')}  lev={d.get('lev')}  戰力={d.get('power')}  "
              f"VIP={d.get('vip_lev')}  公會={d.get('guild')}")
        print(f"  經驗 {d.get('exp')}/{d.get('exp_next')}  頭像 {d.get('avatar_count')}  "
              f"頭像框 {d.get('frame_count')}  稱號 {len(d.get('titles') or [])}")
        print("  資產（前 12 項，中文名來自 gamedata.name_of）：")
        for r_ in (d.get("asset_rows") or [])[:12]:
            print(f"    {r_['name']:<12} {r_['key']:<20} = {r_['val']}")
    elif key == "mail":
        print(f"  共 {d.get('total')} 封，未讀 {d.get('unread')}，"
              f"帶附件 {d.get('with_items')}（已讀詳情 {d.get('detail_fetched')} 封）")
        for m in (d.get("mails") or [])[:6]:
            its = "、".join(f"{x['name']}×{x['num']}"
                            for x in (m.get("rewards") or [])) or "-"
            print(f"    [{m['id']}] {m['subject'][:26]:<28} 附件: {its[:60]}")
    elif key == "friend":
        print(f"  好友 {d.get('total')}（在線 {d.get('online')}）"
              f"申請 {len(d.get('requests') or [])} 黑名單 {len(d.get('black') or [])}")
        for f in (d.get("friends") or [])[:6]:
            print(f"    {f['name'][:14]:<16} lev={f['lev']:<4} "
                  f"power={f['power']:<10} {'在線' if f['online'] else '離線'}")
    elif key == "guild":
        print(f"  {d.get('name')}  lev={d.get('lev')}  "
              f"成員 {d.get('members_num')}/{d.get('members_max')}  "
              f"會長={d.get('leader_name')}  排名={d.get('rank_idx')}")
        for m in (d.get("members") or [])[:6]:
            print(f"    {m['name'][:14]:<16} {m['post_name']:<6} lev={m['lev']:<4} "
                  f"power={m['power']}")
    elif key == "rank":
        print(f"  {d.get('type_name')}（type={d.get('type')} "
              f"{d.get('type_key')}）共 {d.get('len')} 名，"
              f"我的名次 {d.get('my', {}).get('idx')}，"
              f"更新 {d.get('update_time_str')}")
        if d.get("via"):
            print(f"  ★ 換了命令：{d['via']}")
        print(f"  列：{d.get('columns')}")
        for x in (d.get("list") or [])[:6]:
            if "leader_name" in x:              # 12903 聯盟榜的形狀
                print(f"    #{x.get('idx'):<3} {str(x.get('name'))[:14]:<16} "
                      f"lev={x.get('lev')} 成員={x.get('members')} "
                      f"戰力={x.get('power')} 會長={x.get('leader_name')}")
            else:
                print(f"    #{x.get('idx'):<3} {str(x.get('name'))[:14]:<16} "
                      f"lev={x.get('lev'):<4} val1={x.get('val1')} "
                      f"公會={x.get('guild_name')}")
    elif key == "signin":
        s = d.get("signin") or {}
        print(f"  簽到 day={s.get('day')} status={s.get('status')}"
              f"({s.get('status_name')})  月卡1={d['month_card']['card1_days']}天"
              f"  7天登錄 {len(d.get('seven_day') or [])} 檔")
        for x in (d.get("seven_day") or [])[:8]:
            print(f"    day{x['day']} status={x['status']}")
    elif key == "activity":
        print(f"  共 {d.get('total')} 個，進行中 {d.get('running')}，"
              f"可領 {d.get('claimable')}")
        for x in (d.get("list") or [])[:10]:
            print(f"    [{x['bid']}] {str(x['title'])[:20]:<22} "
                  f"remain={x['remain_sec']:<9} 可領={x['can_get_num']} "
                  f"panel={x['panel_type']}")
    elif key == "shop":
        print(f"  {d.get('desc') or d.get('kind_name')}  商品 {d.get('total_goods')} 件")
        for s in (d.get("shops") or []):
            print(f"    -- {s.get('name')}(type={s.get('type')}) "
                  f"code={s.get('code')} 商品 {len(s.get('goods') or [])}")
            for g in (s.get("goods") or [])[:5]:
                nm = (g.get("name") or g.get("item_cn") or g.get("item_name")
                      or f"#{g.get('item_bid') or g.get('item_id')}")
                print(f"       {str(nm)[:16]:<18} ×{g.get('num') or g.get('item_num')} "
                      f"價 {g.get('price')} 已買 {g.get('has_buy')}")
    elif key == "gacha":
        for p in (d.get("pools") or []):
            print(f"    卡池 {p['group_id']} {p['name']}  抽法={p['draws']}")
        print("  綜合主題（30400 group_id 2..9）：")
        for t in (d.get("themes") or []):
            print(f"    group={t['group_id']} open={t['open']} "
                  f"end={t['end_time_str']}")
    elif key == "task":
        print(f"  任務 {d.get('total')} 個（可提交 {d.get('committable')}）"
              f"成就 {d.get('achieve_total')} 歷練 {len(d.get('practice') or [])}")
        for q in (d.get("quests") or [])[:8]:
            print(f"    {q['id']} {str(q['name'])[:14]:<16} {q['finish_name']:<6} "
                  f"{q['value']}/{q['target']}  {str(q['desc'])[:24]}")
    elif key == "pokedex":
        print(f"  圖鑑 {d.get('total')} 個夥伴  總星數={d.get('all_star')} "
              f"圖鑑等級={d.get('lev')}")
        for p in (d.get("partners") or [])[:8]:
            print(f"    {p['bid']:<8} {str(p['name'])[:14]:<16} "
                  f"max_star={p['max_star']} {p['star']}星 {p['camp']}")
    elif key == "hangji":
        print(f"  掛機時長 {d.get('hook_time')}s  劇情進度 {d.get('progress_pct')}%")
        st = d.get("story") or {}
        print(f"  劇情：mode={st.get('mode')} chapter={st.get('chapter_id')} "
              f"dun={st.get('dun_id')} max={st.get('max_dun_id')} "
              f"auto={st.get('auto_num')}/{st.get('auto_num_max')}")
        fc = d.get("fast_combat") or {}
        print(f"  速戰：{fc.get('num')}/{fc.get('max')} 免費{fc.get('free')}")
        for x in (d.get("hook_items") or []):
            print(f"    掛機收益 {x['name']:<14} ×{x['num']}")
    if sample and d.get("evidence"):
        print(f"  ★ 实测证据（前 {sample} 条原始回包片段）：")
        for e in d["evidence"][:sample]:
            print(f"    [{e['cmd']}] {e['status']}  {e['sample'][:150]}")
    if d.get("systems"):
        ok = sum(1 for v in d["systems"].values() if str(v).startswith("有回包"))
        print(f"  系統：{ok}/{len(d['systems'])} 有回包  "
              f"{ {k: v for k, v in list(d['systems'].items())[:8]} }")


def main():
    ap = argparse.ArgumentParser(
        description="各系统结构化查询（只读）—— 给 GUI 用")
    for k, name, _fn, _kw in ALL_FUNCS:
        ap.add_argument(f"--{k}", action="store_true", help=name)
    ap.add_argument("--all", action="store_true", help="全部查一遍")
    ap.add_argument("--pokedex", action="store_true", help="图鉴")
    ap.add_argument("--hangji", action="store_true", help="挂机 + 剧情")
    ap.add_argument("--rank-type", type=int, default=None, help="排行榜 type")
    ap.add_argument("--rank-sweep", action="store_true",
                    help="扫一遍 12900 的 type（哪些榜真有数据）")
    ap.add_argument("--mail-readcheck", action="store_true",
                    help="自证 10806 读详情不会把邮件标记为已读（只读性）")
    ap.add_argument("--shop-kind", default="mystery",
                    help="商店 kind: mystery/mall/guild/activity/gift 或数字")
    ap.add_argument("--json", default=None, help="结果存 JSON 的路径")
    ap.add_argument("--offline", action="store_true",
                    help="不登录：用 systems_probe.json 回放（自检/看结构）")
    ap.add_argument("--probe-json", default=None, help="离线回放用的 JSON")
    ap.add_argument("--account", nargs=2, action="append",
                    metavar=("USER", "PW"), help="账号密码，可多次")
    ap.add_argument("--srv", default=None, help="指定区服（如 ns_471）")
    ap.add_argument("--secs", type=float, default=6.0)
    ap.add_argument("--quiet", type=float, default=0.6)
    ap.add_argument("--min-lev", type=int, default=30)
    args = ap.parse_args()

    want = [k for k, _n, _f, _kw in ALL_FUNCS if getattr(args, k)]
    if args.pokedex:
        want.append("pokedex")
    if args.hangji:
        want.append("hangji")
    if args.rank_sweep and "rank" not in want:
        want.append("rank")
    if not want:
        want = ["role"]

    result = {}
    if args.offline:
        r = OfflineR(args.probe_json, log=print)
        print(f"[offline] 回放 {r.path}")
        print(f"[offline] 账号 {r.meta.get('account')} 角色 {r.meta.get('role')} "
              f"lev={r.meta.get('lev')} @{r.meta.get('srv_id')} "
              f"（{r.meta.get('generated_at')}）")
        meta = {"mode": "offline", "source": os.path.basename(r.path),
                "account": r.meta.get("account"), "role": r.meta.get("role"),
                "lev": r.meta.get("lev"), "srv_id": r.meta.get("srv_id"),
                "generated_at": r.meta.get("generated_at")}
    else:
        accounts = [tuple(x) for x in args.account] if args.account \
            else DEFAULT_ACCOUNTS
        r, _ol, top, acc = connect(accounts, log=print,
                                   min_lev=args.min_lev)
        meta = {"mode": "live", "account": acc, "role": top.get("name"),
                "lev": top.get("lev"), "srv_id": top.get("srv_id")}

    gi = GameInfo(r, log=print, secs=args.secs, quiet=args.quiet)
    _BOUND[id(r)] = gi          # ★ 让模块级函数（all_info）复用同一个实例，
                                #   否则 gi.calls 统计不到发过的命令
    try:
        if args.all or len(want) > 1:
            result = all_info(r, log=print, only=want if not args.all else None,
                              gi=gi)
            for key, name, _fn, _kw in ALL_KNOWN:
                if key in result:
                    show(key, name, result[key])
        else:
            key = want[0]
            name = func_name(key)
            if key == "rank" and args.rank_sweep:
                d = gi.rank_types_available()
                result["rank_sweep"] = d
                print("\n★ 12900 各 type 实测：")
                for x in d["types"]:
                    print(f"    type={x['type']:<3} {str(x['name'])[:12]:<14} "
                          f"{x['status']:<14} len={x['len']} 條數={x['got']} "
                          f"我的名次={x['my_idx']}")
                print(f"  → 有數據的 type: {d['available']}")
            else:
                kw = {}
                if key == "rank":
                    kw["type"] = args.rank_type or 6
                if key == "shop":
                    k = args.shop_kind
                    kw["kind"] = int(k) if str(k).isdigit() else k
                d = {"role": gi.role_info, "mail": gi.mail_list,
                     "friend": gi.friend_list, "guild": gi.guild_info,
                     "rank": gi.rank, "signin": gi.sign_in,
                     "activity": gi.activities, "shop": gi.shop_list,
                     "gacha": gi.gacha_info, "task": gi.task_list,
                     "pokedex": gi.pokedex, "hangji": gi.hangji}[key](**kw)
                result[key] = d
                show(key, name, d, sample=3)
        if args.rank_sweep and "rank_sweep" not in result:
            d = gi.rank_types_available()
            result["rank_sweep"] = d
            print("\n★ 12900 各 type 实测：")
            for x in d["types"]:
                print(f"    type={x['type']:<3} {str(x['name'])[:16]:<18} "
                      f"{x['status']:<14} len={x['len']} 條數={x['got']} "
                      f"我的名次={x['my_idx']} my_val1={x['my_val1']}")
            print(f"  → 有數據的 type: {d['available']}")
            print(f"  → 有回包但空榜: {d['empty']}")
            print(f"  → 無回包: {d['dead']}")
        if args.mail_readcheck:
            d = gi.mail_readcheck()
            result["mail_readcheck"] = d
            print("\n★ 只讀性自證（10806 讀詳情是否會標記已讀）：")
            print(f"    郵件 {d.get('mail_id')} read_time "
                  f"{d.get('read_time_before')} → {d.get('read_time_after')}")
            print(f"    {d.get('verdict')}")
    finally:
        print(f"\n[统计] 本次共发 {len(gi.calls)} 条命令"
              f"（写操作跳过 {sum(1 for c in gi.calls if c['status'].startswith('跳过'))} 条）")
        if args.json:
            payload = dict(meta)
            payload["generated_at"] = time.strftime("%Y-%m-%d %H:%M:%S")
            payload["calls"] = [{"cmd": c["cmd"], "vals": c["vals"],
                                 "status": c["status"]} for c in gi.calls]
            payload["data"] = result
            with open(args.json, "w", encoding="utf-8") as f:
                json.dump(payload, f, ensure_ascii=False, indent=1, default=str)
            print(f"已写 {args.json}")
        if not args.offline:
            try:
                r.bot.close()
            except Exception:
                pass


if __name__ == "__main__":
    main()
