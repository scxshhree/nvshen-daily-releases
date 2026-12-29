#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""养成系统 探测 —— 伙伴查询 + 养成材料计算（**纯只读**）。

## 已确认（源码 + 实测）
    11025  {}                    -> partners[]: partner_id/bid/lev/star/skills/break_lev/
                                    power/is_lock/use_skin/end_time/resonate_lev/
                                    resonate_break_lev/sp_bind      （num=435, 实有 356）
    11026  {partner_ids:[{partner_id}]} -> partners[]: atk/def_p/def_s/hp/speed/... + eqms/artifacts
    11016  {partner_id}          -> 下一阶属性（升级/进阶后的预览属性）
    11063  {partner_id}          -> 单伙伴完整属性（含 dam/res/cure/tenacity/ext_data）
    10500  {}                    -> item_list[]: base_id/quantity（材料够不够要用它）
    10302  （进服推送）           -> coin/gold/hero_exp（金幣/鑽石/夥伴經驗）

## 配置表（src_lua/config，明文）
    partner_data.lua
        data_partner_base        [bid]  = {bid,name,type,break_id,init_star,camp_type,piece_id}
        data_partner_lev         [lev]  = {lev, expend={{bid,num},...}}    ← 当前等级 -> 下一级
        data_partner_brach       "type_breakid_breaklev" = {lev_max, expend={{bid,num}}, limit}
        data_partner_star_table  "bid_star" = [[位置数组]]  → 字段名映射在同文件
                                 `Config.PartnerData.data_partner_star = function(key)` 里
        data_partner_max_lev     [bid] = 等级上限
        data_partner_max_star    [bid] = 星级上限
    partner_awaken_data.lua
        data_awake_list          [group][阶][序号] = {expend={{15000,10}}, limit_star, ...}

★ 表结构两种：
  · 字段名形式 `[10512] = {bid=..., name=...}`      → 正则 + 括号配对
  · 位置数组形式 `["50514_13"] = [[{50514, 13, ...}]]` → 先剥 `[[ ]]`，
    再按 `data_partner_star` 函数里的 base[n] 映射（Lua 1-based → Python 0-based）
  切分位置数组前**必须先剥掉最外层花括号**，否则所有逗号都在 depth=1 上切不开。

## 用法
    python probe_grow.py                 # 登录 -> 列伙伴（前 20）+ 属性总览
    python probe_grow.py --pid 12261     # 单伙伴详情
    python probe_grow.py --plan 12261    # ★ 养成计划（对比配置表算材料）
    python probe_grow.py --all-plan      # 对所有 lev>1 的伙伴出计划（只读）

## 纪律
    **全程只读**：只发查询命令（11025/11026/11016/11063/10500/10302），
    绝不发 11003 升级 / 11004 进阶 / 11005 升星 / 11076 分解 等写命令。
"""
import os
import re
import sys
import json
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
CFG_DIR = os.path.dirname(lua_config_path("partner_data.lua"))

# ---------------------------------------------------------------- 配置表解析

# data_partner_star 函数里的字段映射（权威，来自 partner_data.lua 自身）
STAR_FIELDS = ["bid", "star", "res_id", "head_id", "add_hp", "add_atk", "add_def",
               "add_speed", "attr", "expend1", "expend2", "expend3", "other_expend",
               "skills", "lev_max", "is_show", "is_show_pokedex", "attr_show",
               "show_effect", "fight_effect", "source"]

# 职业（data_partner_base.type）→ 名字。见 hero_vo.lua 注释
JOB_NAME = {1: "?", 2: "輔助", 3: "法攻", 4: "物攻", 5: "肉盾", 6: "方士"}
CAMP_NAME = {0: "任意", 1: "冰海軍", 2: "熔岩團", 3: "暴風隊", 4: "登神者",
             5: "異化魔", 6: "光", 7: "暗"}

# 货币 bid -> 10302 资产字段
CURRENCY_FIELD = {1: "coin", 3: "gold", 22: "hero_exp", 11: "silver_coin"}


def _read(fn):
    p = lua_config_path(fn)
    if not os.path.exists(p):
        return ""
    with open(p, encoding="utf-8") as stream:
        return stream.read()


def _grab(s, i):
    """从 s[i]=='{' 开始，返回配对的完整 {...}（跳过字符串里的括号）。"""
    depth, k, n = 0, i, len(s)
    inq = None
    while k < n:
        c = s[k]
        if inq:
            if c == "\\":
                k += 2
                continue
            if c == inq:
                inq = None
            k += 1
            continue
        if c in "\"'":
            inq = c
        elif c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
            if depth == 0:
                return s[i:k + 1]
        k += 1
    return s[i:]


def _table(text, name):
    """取 `Config.<Mod>.<name> = {` 的完整 body。"""
    m = re.search(r"\.%s\s*=\s*\{" % re.escape(name), text)
    if not m:
        return None
    return _grab(text, text.index("{", m.start()))


def _field(body, key):
    """取 `key=value`（去引号 / 转 int / bool）。"""
    m = re.search(r"\b" + re.escape(key) +
                  r"\s*=\s*(\"(?:[^\"\\]|\\.)*\"|'(?:[^'\\]|\\.)*'|-?\d+|true|false)",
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


def _split_top(s):
    """按 depth==0 的逗号切分；★ 先剥最外层花括号。"""
    s = s.strip()
    if s.startswith("{"):
        s = s[1:]
    if s.endswith("}"):
        s = s[:-1]
    parts, buf, depth, inq = [], [], 0, None
    i, n = 0, len(s)
    while i < n:
        c = s[i]
        if inq:
            buf.append(c)
            if c == "\\" and i + 1 < n:
                buf.append(s[i + 1])
                i += 2
                continue
            if c == inq:
                inq = None
            i += 1
            continue
        if c in "\"'":
            inq = c
            buf.append(c)
        elif c in "{([":
            depth += 1
            buf.append(c)
        elif c in "})]":
            depth -= 1
            buf.append(c)
        elif c == "," and depth == 0:
            parts.append("".join(buf).strip())
            buf = []
        else:
            buf.append(c)
        i += 1
    if buf:
        parts.append("".join(buf).strip())
    return parts


def _pairs(s):
    """把 `{{22,12},{1,53}}` 解析成 [(22,12),(1,53)]。"""
    if not s:
        return []
    out = []
    for m in re.finditer(r"\{(-?\d+)\s*,\s*(-?\d+)\s*\}", s):
        out.append((int(m.group(1)), int(m.group(2))))
    return out


def _triples(s):
    """把 `{{50514,5,4},{1,6,1}}` 解析成 [(50514,5,4),(1,6,1)]。"""
    if not s:
        return []
    out = []
    for m in re.finditer(r"\{(-?\d+)\s*,\s*(-?\d+)\s*,\s*(-?\d+)\s*\}", s):
        out.append((int(m.group(1)), int(m.group(2)), int(m.group(3))))
    return out


def _kv_ints(body):
    """`{ [10101]=40, [10201]=50 }` -> {10101:40, ...}"""
    return {int(m.group(1)): int(m.group(2))
            for m in re.finditer(r"\[(\d+)\]\s*=\s*(-?\d+)", body or "")}


class Cfg(object):
    """养成配置表（懒加载 + 缓存）。"""

    def __init__(self):
        self.base = {}       # bid -> {bid,name,type,break_id,init_star,camp_type,piece_id,res_id}
        self.lev = {}        # lev -> {'lev':n, 'expend':[(bid,num)], 'get_item':[...]}
        self.brach = {}      # "type_breakid_count" -> {...}
        self.star = {}       # (bid,star) -> {字段名: 原样字符串}
        self.max_lev = {}    # bid -> 等级上限
        self.max_star = {}   # bid -> 星级上限
        self.piece = {}      # bid -> 碎片 item bid
        self.awake = {}      # group -> {阶: {序号: {...}}}
        self._loaded = False
        self._names = None

    # ---- 名字（物品/伙伴）来自 gamedata，避免重复造轮子
    def name(self, bid):
        try:
            if self._names is None:
                import gamedata
                gamedata.load()
                self._names = gamedata
            n = self._names.name_of(bid)
            if n and not str(n).startswith("#"):
                return n
        except Exception:
            pass
        return "item#%s" % bid

    def pname(self, bid):
        try:
            if self._names is None:
                import gamedata
                gamedata.load()
                self._names = gamedata
            n = self._names.partner_name(bid)
            if n and not str(n).startswith("#"):
                return n
        except Exception:
            pass
        return "partner#%s" % bid

    # ---- 加载
    def load(self, force=False):
        if self._loaded and not force:
            return self
        t = _read("partner_data.lua")

        body = _table(t, "data_partner_base") or "{}"
        for m in re.finditer(r"\[(\d+)\]\s*=\s*\{", body):
            ent = _grab(body, m.end() - 1)
            bid = int(m.group(1))
            self.base[bid] = {k: _field(ent, k) for k in
                              ("bid", "name", "type", "break_id", "init_star",
                               "camp_type", "piece_id", "res_id", "item_id")}

        body = _table(t, "data_partner_lev") or "{}"
        for m in re.finditer(r"\[(\d+)\]\s*=\s*\{", body):
            ent = _grab(body, m.end() - 1)
            e = re.search(r"expend\s*=\s*\{", ent)
            g = re.search(r"get_item\s*=\s*\{", ent)
            self.lev[int(m.group(1))] = {
                "lev": _field(ent, "lev"),
                "expend": _pairs(_grab(ent, e.end() - 1) if e else ""),
                "get_item": _pairs(_grab(ent, g.end() - 1) if g else ""),
            }

        body = _table(t, "data_partner_brach") or "{}"
        for m in re.finditer(r'\["([\d_]+)"\]\s*=\s*\{', body):
            ent = _grab(body, m.end() - 1)
            e = re.search(r"expend\s*=\s*\{", ent)
            lim = re.search(r"limit\s*=\s*\{", ent)
            self.brach[m.group(1)] = {
                "break_id": _field(ent, "break_id"),
                "type": _field(ent, "type"),
                "count": _field(ent, "count"),
                "lev_max": _field(ent, "lev_max"),
                "skill_num": _field(ent, "skill_num"),
                "expend": _pairs(_grab(ent, e.end() - 1) if e else ""),
                "limit_raw": _grab(ent, lim.end() - 1) if lim else "{}",
            }

        body = _table(t, "data_partner_star_table") or "{}"
        for m in re.finditer(r'\["(\d+)_(\d+)"\]\s*=\s*\[\[(.*?)\]\]', body, re.S):
            raw = m.group(3)
            parts = _split_top(_grab(raw, raw.index("{"))) if "{" in raw else []
            d = {}
            for i, f in enumerate(STAR_FIELDS):
                v = parts[i] if i < len(parts) else ""
                if f in ("res_id", "head_id") and isinstance(v, str) \
                        and len(v) >= 2 and v[0] == v[-1] and v[0] in "\"'":
                    v = v[1:-1]
                d[f] = v
            d["_bid"] = int(m.group(1))
            d["_star"] = int(m.group(2))
            d["expend1"] = _triples(d.get("expend1"))
            d["expend2"] = _triples(d.get("expend2"))
            d["expend3"] = _triples(d.get("expend3"))
            d["other_expend"] = _pairs(d.get("other_expend"))
            try:
                d["lev_max"] = int(d.get("lev_max"))
            except (TypeError, ValueError):
                d["lev_max"] = None
            self.star[(int(m.group(1)), int(m.group(2)))] = d

        self.max_lev = _kv_ints(_table(t, "data_partner_max_lev"))
        self.max_star = _kv_ints(_table(t, "data_partner_max_star"))
        self.piece = _kv_ints(_table(t, "data_partner_piece"))

        # 觉醒：data_awake_list[group][阶][序号]
        at = _read("partner_awaken_data.lua")
        ab = _table(at, "data_awake_list") or "{}"
        for gm in re.finditer(r"\[(\d+)\]\s*=\s*\{", ab):
            gbody = _grab(ab, gm.end() - 1)
            grp = {}
            for sm in re.finditer(r"\[(\d+)\]\s*=\s*\{", gbody):
                sbody = _grab(gbody, sm.end() - 1)
                lvl = {}
                for im in re.finditer(r"\[(\d+)\]\s*=\s*\{", sbody):
                    ent = _grab(sbody, im.end() - 1)
                    e = re.search(r"expend\s*=\s*\{", ent)
                    lvl[int(im.group(1))] = {
                        "id": _field(ent, "id"),
                        "count": _field(ent, "count"),
                        "count2": _field(ent, "count2"),
                        "chips_num": _field(ent, "chips_num"),
                        "limit_star": _field(ent, "limit_star"),
                        "expend": _pairs(_grab(ent, e.end() - 1) if e else ""),
                    }
                grp[int(sm.group(1))] = lvl
            self.awake[int(gm.group(1))] = grp

        self._loaded = True
        return self

    # ---- 查询辅助
    def job_of(self, bid):
        return (self.base.get(bid) or {}).get("type")

    def camp_of(self, bid):
        return (self.base.get(bid) or {}).get("camp_type")

    def brach_key(self, bid, break_lev):
        b = self.base.get(bid) or {}
        if b.get("type") is None or b.get("break_id") is None:
            return None
        return "%s_%s_%s" % (b.get("type"), b.get("break_id"), break_lev)

    def lev_cap(self, bid, lev, star, break_lev):
        """等级上限：当前突破段 lev_max，满突破后看星级段 lev_max。"""
        cap = None
        cur = self.brach.get(self.brach_key(bid, break_lev) or "")
        if cur and cur.get("lev_max"):
            cap = cur["lev_max"]
        nxt = self.brach.get(self.brach_key(bid, break_lev + 1) or "")
        if not nxt:
            sc = self.star.get((bid, star))
            if sc and sc.get("lev_max"):
                cap = max(cap or 0, sc["lev_max"])
        return cap

    def dump_samples(self, n=3):
        """打印前 n 条样例，证明解析正确。"""
        out = []
        for bid in sorted(self.base)[:n]:
            out.append("base[%s] = %s" % (bid, json.dumps(self.base[bid], ensure_ascii=False)))
        for k in sorted(self.lev)[:n]:
            out.append("lev[%s]  = %s" % (k, json.dumps(self.lev[k], ensure_ascii=False)))
        for k in sorted(self.brach)[:n]:
            out.append("brach[%s] = %s" % (k, json.dumps(
                {kk: vv for kk, vv in self.brach[k].items() if kk != "limit_raw"},
                ensure_ascii=False)))
        for k in sorted(self.star)[:n]:
            d = self.star[k]
            out.append("star[%s] = %s" % (k, json.dumps(
                {kk: d[kk] for kk in ("bid", "star", "res_id", "expend1", "expend2",
                                      "expend3", "other_expend", "lev_max")},
                ensure_ascii=False)))
        return out


_CFG = None


def cfg(reload=False):
    global _CFG
    if _CFG is None or reload:
        _CFG = Cfg().load(force=reload)
    return _CFG


# ---------------------------------------------------------------- 只读探测

def _send(r, cmd, vals, secs=8.0, tries=2):
    """发包（只读），失败重试。"""
    for i in range(tries):
        try:
            d = r.send(cmd, vals or {}, secs=secs)
        except Exception as e:
            d = None
            if i == tries - 1:
                print("  [!] %s 异常: %s" % (cmd, e))
        if d:
            return d
        time.sleep(0.4)
    return None


# 同一连接内的短缓存：避免 grow_plan 每个伙伴都重发 11025 / 10302 / 10500
_CACHE = {}


def _cache_key(r, name):
    return (id(r), name)


def invalidate(r=None):
    """清缓存（例如外部改了背包后）。"""
    if r is None:
        _CACHE.clear()
        return
    for k in [k for k in _CACHE if k[0] == id(r)]:
        _CACHE.pop(k, None)


def _raw_partners(r):
    k = _cache_key(r, "11025")
    if k not in _CACHE:
        _CACHE[k] = _send(r, 11025, {}) or {}
    return _CACHE[k]


def _raw_inventory(r):
    k = _cache_key(r, "inv")
    if k not in _CACHE:
        inv = {}
        try:
            a = r.assets()
        except Exception:
            a = None
        if a:
            for bid, f in CURRENCY_FIELD.items():
                if a.get(f) is not None:
                    inv[bid] = a[f]
        bag = _send(r, 10500, {})
        items = (bag or {}).get("item_list") or []
        for it in items:
            b = it.get("base_id")
            if b is None:
                continue
            inv[b] = inv.get(b, 0) + (it.get("quantity") or 0)
        _CACHE[k] = (inv, items, (a or {}))
    return _CACHE[k]


def _inventory(r):
    """材料库存：{bid: 数量}。金幣/鑽石/夥伴經驗 走 10302，其余走 10500 背包。"""
    inv, items, assets = _raw_inventory(r)
    return inv, items, assets


def list_partners(r, verbose=True):
    """11025 -> 伙伴列表（带配置表中文名）。

    返回 [{'partner_id','bid','name','job','camp','lev','star','break_lev',
            'power','resonate_lev','is_resonate','skills'}...]
    """
    d = _raw_partners(r)
    if not d:
        if verbose:
            print("  [!] 11025 无回包")
        return []
    c = cfg()
    out = []
    for p in (d.get("partners") or []):
        bid = p.get("bid")
        b = c.base.get(bid) or {}
        rec = dict(p)
        rec["name"] = b.get("name") or ("partner#%s" % bid)
        rec["job"] = JOB_NAME.get(b.get("type"), str(b.get("type")))
        rec["camp"] = CAMP_NAME.get(b.get("camp_type"), str(b.get("camp_type")))
        rec["own_lev"] = p.get("resonate_lev") if (p.get("resonate_lev") or 0) > 0 \
            else p.get("lev")
        rec["is_resonate"] = (p.get("resonate_lev") or 0) > 0
        out.append(rec)
    if verbose:
        print("  [11025] 伙伴 %d 个（上限 num=%s）" % (len(out), d.get("num")))
    return out


def detail(r, partner_id, verbose=True):
    """11026（批量详情）+ 11063（完整属性）-> 单伙伴完整数据。"""
    d26 = _send(r, 11026, {"partner_ids": [{"partner_id": partner_id}]})
    d63 = _send(r, 11063, {"partner_id": partner_id})
    d16 = _send(r, 11016, {"partner_id": partner_id})
    row = {}
    for x in ((d26 or {}).get("partners") or []):
        if x.get("partner_id") == partner_id:
            row.update(x)
            break
    if d63:
        row["detail63"] = d63
    if d16:
        row["next_stage"] = d16
    # 基础信息
    p = None
    for x in list_partners(r, verbose=False):
        if x.get("partner_id") == partner_id:
            p = x
            break
    if p:
        row["base"] = p
    if verbose:
        print("  [11026] %s" % json.dumps(
            {k: v for k, v in row.items() if k not in ("detail63", "next_stage", "base")},
            ensure_ascii=False)[:400])
        if d63:
            print("  [11063] %s" % json.dumps(d63, ensure_ascii=False)[:400])
        if d16:
            print("  [11016] 下一阶 %s" % json.dumps(d16, ensure_ascii=False)[:300])
    return row


# ---------------------------------------------------------------- 养成计划

def _need_str(c, need):
    """[(bid,num)] -> '金幣 12000, 夥伴經驗 5000'"""
    return ", ".join("%s %s" % (c.name(b), n) for b, n in need)


def _ok_items(inv, need):
    lack = [(b, n - inv.get(b, 0)) for b, n in need if inv.get(b, 0) < n]
    return (not lack), lack


def grow_plan(r, partner_id, verbose=True):
    """★ 核心：对比配置表，算出该伙伴的养成项与材料需求（只读）。

    返回 [{'name','cur','next','need','ok','lack','note'}...]
    """
    c = cfg()
    plist = list_partners(r, verbose=False)
    p = None
    for x in plist:
        if x.get("partner_id") == partner_id:
            p = x
            break
    if p is None:
        if verbose:
            print("  [!] 11025 里没有 partner_id=%s" % partner_id)
        return []

    inv, _items, _assets = _inventory(r)
    bid = p["bid"]
    lev = p.get("own_lev") or p.get("lev") or 1     # ★ 共鸣中的伙伴 lev 是水晶等级
    star = p.get("star") or 1
    brk = p.get("break_lev") or 0
    b = c.base.get(bid) or {}
    plan = []

    # ---------- 1. 升级（data_partner_lev[当前lev].expend -> lev+1）
    cap = c.lev_cap(bid, lev, star, brk)
    maxlev = max(c.lev) if c.lev else 0
    cur = c.lev.get(lev)
    if cur is None:
        # ★ 等级超出 data_partner_lev 范围：共鳴水晶（26425）会临时抬高显示等级
        plan.append({"name": "升級", "cur": str(lev), "next": "-",
                     "need": "（等級超出配置表 1..%s，疑為共鳴加成）" % maxlev,
                     "ok": False, "lack": [],
                     "note": "resonate_lev=%s，共鳴水晶 lev 會臨時抬高顯示等級"
                             % p.get("resonate_lev"),
                     "in_table": False})
    elif not cur["expend"]:
        plan.append({"name": "升級", "cur": str(lev), "next": "-",
                     "need": "已滿級", "ok": False, "lack": [],
                     "note": "配置表最高 %s 級" % maxlev, "in_table": True})
    else:
        need = cur["expend"]
        ok, lack = _ok_items(inv, need)
        if cap and lev >= cap:
            ok, note = False, "已達等級上限 %s（需突破/升星提升）" % cap
        else:
            note = "等級上限 %s" % cap if cap else ""
        plan.append({"name": "升級", "cur": str(lev), "next": str(lev + 1),
                     "need": _need_str(c, need), "ok": ok, "lack": lack,
                     "note": note, "in_table": True})

    # ---------- 2. 進階/突破（当前段 lev_max 满 + 消耗当前段 expend -> break_lev+1）
    k_cur = c.brach_key(bid, brk)
    k_nxt = c.brach_key(bid, brk + 1)
    bc = c.brach.get(k_cur) if k_cur else None
    bn = c.brach.get(k_nxt) if k_nxt else None
    if bc is None:
        plan.append({"name": "進階", "cur": str(brk), "next": "-",
                     "need": "（配置表无 key=%s）" % k_cur, "ok": False, "lack": [],
                     "note": "", "in_table": False})
    elif bn is None:
        plan.append({"name": "進階", "cur": str(brk), "next": "-", "need": "已滿階",
                     "ok": False, "lack": [],
                     "note": "已達最高突破段（lev_max=%s）" % bc.get("lev_max"),
                     "in_table": True})
    else:
        need = bc.get("expend") or []
        ok, lack = _ok_items(inv, need) if need else (False, [])
        notes = []
        if bc.get("lev_max") and lev < bc["lev_max"]:
            ok = False
            notes.append("需先升到 %s 級" % bc["lev_max"])
        # ★ limit 挂在**目标段**（bn）上：客户端 isEnoughCondition(next_break_config.limit, vo)
        for lm in re.finditer(r"\{'?(\w+)'?\s*,\s*(\d+)\}", bn.get("limit_raw") or "{}"):
            key, val = lm.group(1), int(lm.group(2))
            if key == "star" and star < val:
                ok = False
                notes.append("需 %s 星" % val)
            else:
                notes.append("條件 %s>=%s" % (key, val))
        if not need:
            notes.append("該段無消耗")
        plan.append({"name": "進階", "cur": str(brk), "next": str(brk + 1),
                     "need": _need_str(c, need) if need else "（無消耗）",
                     "ok": ok, "lack": lack, "note": "; ".join(notes),
                     "in_table": True, "lev_max": bc.get("lev_max"),
                     "next_lev_max": bn.get("lev_max"),
                     "next_skill_num": bn.get("skill_num")})

    # ---------- 3. 升星（data_partner_star[(bid,star+1)]）
    ns = c.star.get((bid, star + 1))
    if ns is None:
        mx = c.max_star.get(bid)
        plan.append({"name": "升星", "cur": str(star), "next": "-",
                     "need": "已滿星" if mx and star >= mx else "（配置表无 %s_%s）" % (bid, star + 1),
                     "ok": False, "lack": [], "note": "配置上限 %s 星" % mx,
                     "in_table": False})
    else:
        parts = []
        lack = []
        # ★ 权威用法来自客户端 hero_main_tab_upgrade_star_panel:updateItemDataByConfig
        #   —— 只迭代 expend2（指定伙伴卡）+ expend3（阵营随机卡），
        #      expend1 那段代码在客户端里是**被注释掉的**，仅当 expend2/3 都空时兜底。
        #   expend1/2 形如 {bid, star, count}；expend3 形如 {camp, star, count}
        #   camp=0 表示任意阵营。
        tri2 = ns["expend2"] or (ns["expend1"] if not ns["expend3"] else [])
        for (a, s, n) in tri2:
            parts.append("%s %s星 x%d" % (c.pname(a), s, n))
            have = sum(1 for q in plist
                       if q.get("partner_id") != partner_id
                       and q.get("bid") == a and (q.get("star") or 0) >= s)
            if have < n:
                lack.append(("指定 %s %s星" % (c.pname(a), s), n - have))
        for (camp, s, n) in ns["expend3"]:
            cn = CAMP_NAME.get(camp, str(camp))
            parts.append("%s %s星夥伴 x%d" % (cn, s, n))
            have = sum(1 for q in plist
                       if q.get("partner_id") != partner_id
                       and (camp == 0 or c.camp_of(q.get("bid")) == camp)
                       and (q.get("star") or 0) >= s)
            if have < n:
                lack.append(("陣營 %s %s星" % (cn, s), n - have))
        for (ib, n) in ns["other_expend"]:
            parts.append("%s x%d" % (c.name(ib), n))
        ok, ilack = _ok_items(inv, ns["other_expend"])
        if lack:
            ok = False
        plan.append({"name": "升星", "cur": str(star), "next": str(star + 1),
                     "need": ", ".join(parts) if parts else "（无消耗）",
                     "ok": ok, "lack": ilack + lack,
                     "note": "升星后等级上限 %s" % ns.get("lev_max"),
                     "in_table": True})

    if verbose:
        print("  ★ %s（pid=%s bid=%s） 等级 %s / 星级 %s / 進階 %s%s" % (
            p["name"], partner_id, bid, lev, star, brk,
            "  [共鳴中，顯示等級 %s]" % p.get("lev") if p.get("is_resonate") else ""))
        for it in plan:
            print("     %-4s %-5s -> %-5s  %-46s %s%s" % (
                it["name"], it["cur"], it["next"], it["need"],
                "OK " if it["ok"] else "缺 ",
                ("(%s)" % it["note"]) if it.get("note") else ""))
    return plan


# ---------------------------------------------------------------- CLI

def _login(user="demo_user", pw="demo_user"):
    from offline_login3 import OfflineLogin
    from get_100 import R
    ol = OfflineLogin(user, pw, log=print)
    roles = ol.fetch_roles()
    if not roles:
        print("[!] 取角色失败:", ol.last_error)
        return None, None
    role = max(roles, key=lambda x: x.get("lev") or 0)
    print("[账号] %s -> %s lev=%s rid=%s" % (user, role.get("name"), role.get("lev"),
                                             role.get("rid")))
    bot = ol.connect(role)
    return bot, R(bot, log=print)


def main(argv):
    pid = None
    plan_pid = None
    do_all_plan = False
    evidence = None
    topn = 12
    i = 1
    while i < len(argv):
        a = argv[i]
        if a == "--pid" and i + 1 < len(argv):
            pid = int(argv[i + 1]); i += 2; continue
        if a == "--plan" and i + 1 < len(argv):
            plan_pid = int(argv[i + 1]); i += 2; continue
        if a == "--all-plan":
            do_all_plan = True; i += 1; continue
        if a == "--evidence" and i + 1 < len(argv):
            evidence = argv[i + 1]; i += 2; continue
        if a == "--top" and i + 1 < len(argv):
            topn = int(argv[i + 1]); i += 2; continue
        i += 1

    c = cfg()
    print("=== 配置表解析样例（证明解析正确）===")
    for line in c.dump_samples(3):
        print("  " + line)
    print("  统计: base=%d lev=%d brach=%d star=%d max_lev=%d max_star=%d awake=%d" % (
        len(c.base), len(c.lev), len(c.brach), len(c.star),
        len(c.max_lev), len(c.max_star), len(c.awake)))

    bot, r = _login()
    if r is None:
        return 1
    ev = {"cfg_stats": {"base": len(c.base), "lev": len(c.lev), "brach": len(c.brach),
                        "star": len(c.star), "max_lev": len(c.max_lev),
                        "max_star": len(c.max_star), "awake": len(c.awake)},
          "cfg_samples": c.dump_samples(3)}
    try:
        print("\n=== 11016 夥伴下一階屬性（hero_controller 注释：夥伴下一階屬性）===")
        if pid:
            d16 = _send(r, 11016, {"partner_id": pid})
            print("  " + json.dumps(d16 or {}, ensure_ascii=False))
            ev["11016"] = d16
            print("  注：已滿級/滿階的夥伴回全 0（無下一階）")

        print("\n=== 伙伴列表 11025 ===")
        ps = list_partners(r)
        ev["11025_count"] = len(ps)
        ev["11025"] = ps
        for p in sorted(ps, key=lambda x: -(x.get("power") or 0))[:20]:
            print("   pid=%-7s bid=%-6s %-8s %-4s %-4s lev=%-4s star=%-3s break=%-3s power=%-9s%s"
                  % (p["partner_id"], p["bid"], p["name"], p["job"], p["camp"],
                     p["lev"], p["star"], p["break_lev"], p["power"],
                     " 共鳴(原lev=%s)" % p["own_lev"] if p["is_resonate"] else ""))

        # 11026 批量详情：取战力最高的 topn 个（实测证据）
        top = sorted(ps, key=lambda x: -(x.get("power") or 0))[:topn]
        ids = [{"partner_id": x["partner_id"]} for x in top]
        d26 = _send(r, 11026, {"partner_ids": ids})
        ev["11026"] = d26
        print("\n=== 11026 批量详情（战力 Top %d）===" % len(ids))
        for x in ((d26 or {}).get("partners") or []):
            print("   %s" % json.dumps(x, ensure_ascii=False)[:220])

        if pid:
            print("\n=== 单伙伴详情 pid=%s ===" % pid)
            ev["detail_%s" % pid] = detail(r, pid)

        targets = []
        if plan_pid:
            targets.append(plan_pid)
        if do_all_plan:
            grown = [p for p in ps if (p.get("lev") or 1) > 1 or (p.get("break_lev") or 0) > 0]
            targets += [p["partner_id"] for p in grown[:30]]
        if targets:
            print("\n=== 养成计划 grow_plan（只读）===")
            ev["plans"] = {}
            for t in targets:
                ev["plans"][str(t)] = grow_plan(r, t)

        # 库存快照（证明 ok 判定有依据）
        inv, items, assets = _inventory(r)
        ev["inventory"] = inv
        ev["assets"] = assets
        print("\n=== 库存快照（ok 判定依据）===")
        for bid in sorted(inv)[:40]:
            print("   %-6s %-12s %s" % (bid, c.name(bid), inv[bid]))
    finally:
        if evidence:
            with open(evidence, "w", encoding="utf-8") as f:
                json.dump(ev, f, ensure_ascii=False, indent=1, default=str)
            print("\n[证据已写] %s" % evidence)
        try:
            bot.close()
        except Exception:
            pass
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
