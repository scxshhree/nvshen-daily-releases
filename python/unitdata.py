#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★ 單位 / 技能 配置表解析 —— 补齐 gamedata.py 缺的单位与技能。

## 为什么需要它

`gamedata.py` 只覆盖 **物品 / 伙伴 / 头像**，技能表是**误解析**的产物：
它把 `skill_data2.lua` 的 `data_get_skill_table` 位置数组硬套了
`item_data` 的字段位置，所以 `skill_of(553901)` 返回 `#553901`，
而 `skills=1268` 其实只是 skill_data2 那一份、且字段错位
（`icon` 装的是 owner、`quality` 装的是 level …）。

本模块把**真正**的单位表与技能表解析出来。

## 数据来源

| 文件 | 大小 | 内容 | 状态 |
|---|---|---|---|
| `bot/decrypted/unit_data1.dec.lua`  | 2.1 MB | 單位配置數據 `unit_part1_data.xml` | ★ 新解密 |
| `bot/decrypted/skill_data1.dec.lua` | 1.1 MB | skill配置數據 `skill_part1_data.xml` | ★ 新解密 |
| `src_lua/config/unit_data2.lua` `unit_data3.lua` | | 单位 part2 / part3 | 明文（本地就有） |
| `src_lua/config/skill_data2..6.lua` | | 技能 part2..6 | 明文（本地就有） |

`decrypted/` 是只读输入，本模块**不写**它。

## 表结构（实测）

每个文件里同一张表出现三次，**字段位置以 `function(key)` 为准**：

```lua
Config.UnitData1.data_unit1 = function(key)      -- ① 权威字段映射
    Config.UnitData1.data_unit1_cache[key] = {
        bid = base[1], name = base[2], ... }     -- Lua 1-based
end
Config.UnitData1.data_unit1_table = {            -- ② 位置数组（带等号！）
    [87739] = [[{87739, "神衛·猩紅收割", {}, 0, ...}]],
}
```

| 模块 | 表 | 字段数 | part1 | part2 | part3 | part4 | part5 | part6 | 合计 |
|---|---|---|---|---|---|---|---|---|---|
| 单位 | `data_unit1` | 17 | 3510 | 528 | 1639 | | | | 5677 |
| 单位 | `data_unit2` | 18 | 15120 | 2640 | 5544 | | | | 23304 |
| 技能 | `data_get_skill` | 28 | 1673 | 1268 | 682 | 107 | 256 | 191 | 4177 |
| 技能 | `data_get_effect` | 26 | 2517 | 1627 | 759 | 243 | 79 | 444 | 5669 |
| 技能 | `data_get_skill_group` | — | 923 | 334 | 402 | 22 | 206 | 87 | 1974 |

## 解析要点（踩过的坑）

1. 找表必须搜 `"<表名>_table = {"`（**带等号**）—— 直接搜表名会先命中
   `function` 里那句 `local base = Config.X.data_unit1_table[key]`。
2. 取字段映射必须锚定 `<表名>_cache[key] = {` 再花括号配对；
   用 `function ... end` 正则会提前停在 `if not base then return end`。
3. ★ 切位置数组前**先剥掉最外层花括号**，否则所有逗号都在 depth=1 上，
   一个都切不开。
4. 引号内的逗号 / 花括号要跳过；★ 存在**跨行字符串**（描述里带真换行），
   所以不能按行解析，必须做引号感知的花括号配对。

## 用法

```python
import unitdata as U
U.load()                     # 解析并缓存 unitdata_cache.json
U.unit(87739)                # 单位/怪物信息（unit1+unit2 合并）
U.unit_all()                 # 全部单位
U.skill(553901)              # 技能详情（含效果链 effects）
U.skill_all()                # 全部技能
U.effect(5539001)            # 技能效果
U.skill_group(55340)         # 技能组 → 各级技能 id
U.skills_of_owner('蝶醫姐姐') # 按持有者查技能
U.stats()                    # 各类数量
U.search('龍', 30)           # 名字/描述搜索
```

CLI：

    python unitdata.py                  # 每类数量 + 前 3 条样例
    python unitdata.py --cat unit       # 只看单位
    python unitdata.py --cat skill
    python unitdata.py --cat effect
    python unitdata.py --find 龍        # 搜名字/描述
    python unitdata.py --cross          # 与 gamedata.py 对照
    python unitdata.py --force          # 强制重解析
"""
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
    sys.stdout.reconfigure(encoding="utf-8")     # ★ EXE / GBK 控制台兼容
except Exception:
    pass

LAB = os.path.dirname(HERE)
DEC_DIR = os.path.join(HERE, "decrypted")
CFG_DIRS = [
    os.path.join(LAB, "src_lua", "config"),
    os.path.join(HERE, "src_lua", "config"),
    r"..\src_lua\config",
]
CACHE = os.path.join(HERE, "unitdata_cache.json")

# (相对路径, 是否新解密, 说明)
UNIT_SOURCES = [
    ("decrypted/unit_data1.dec.lua", True,  "單位 part1 (新解密)"),
    ("src_lua/config/unit_data2.lua", False, "單位 part2"),
    ("src_lua/config/unit_data3.lua", False, "單位 part3"),
]
SKILL_SOURCES = [
    ("decrypted/skill_data1.dec.lua", True,  "skill part1 (新解密)"),
    ("src_lua/config/skill_data2.lua", False, "skill part2"),
    ("src_lua/config/skill_data3.lua", False, "skill part3"),
    ("src_lua/config/skill_data4.lua", False, "skill part4"),
    ("src_lua/config/skill_data5.lua", False, "skill part5"),
    ("src_lua/config/skill_data6.lua", False, "skill part6"),
]
ALL_SOURCES = UNIT_SOURCES + SKILL_SOURCES

# 只认这三张位置数组表（其余 `_table = {name=...}` 是字段名形式，不归本模块）
POS_TABLES = ("data_unit1", "data_unit2", "data_get_effect", "data_get_skill")
GROUP_TABLE = "data_get_skill_group"


def cfg_dir():
    for d in CFG_DIRS:
        if os.path.isdir(d):
            return d
    return None


def _resolve(rel):
    """把 SOURCES 里的相对路径解析成绝对路径。"""
    if rel.startswith("decrypted/"):
        return os.path.join(HERE, rel.replace("/", os.sep))
    return os.path.join(cfg_dir() or "", os.path.basename(rel))


# ================================================================ Lua 词法
def match_brace(s, i):
    """s[i]=='{' → 返回配对 '}' 的下标。引号感知（含跨行字符串）。"""
    depth = 0
    n = len(s)
    k = i
    q = None
    while k < n:
        c = s[k]
        if q:
            if c == "\\":
                k += 2
                continue
            if c == q:
                q = None
        elif c in "\"'":
            q = c
        elif c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
            if depth == 0:
                return k
        k += 1
    return n - 1


def split_top(s):
    """按顶层逗号切分（跳过引号内 / 括号内的逗号）。"""
    out = []
    buf = []
    depth = 0
    q = None
    i = 0
    n = len(s)
    while i < n:
        c = s[i]
        if q:
            buf.append(c)
            if c == "\\" and i + 1 < n:
                buf.append(s[i + 1])
                i += 2
                continue
            if c == q:
                q = None
            i += 1
            continue
        if c in "\"'":
            q = c
            buf.append(c)
        elif c in "{(":
            depth += 1
            buf.append(c)
        elif c in "})":
            depth -= 1
            buf.append(c)
        elif c == "," and depth == 0:
            out.append("".join(buf).strip())
            buf = []
        else:
            buf.append(c)
        i += 1
    tail = "".join(buf).strip()
    if tail:
        out.append(tail)
    return out


_NUM = re.compile(r"^-?\d+$")
_FLT = re.compile(r"^-?\d*\.\d+([eE][-+]?\d+)?$")


def unquote(s):
    """剥掉 Lua 字符串引号并还原转义。"""
    if len(s) < 2 or s[0] not in "\"'" or s[-1] != s[0]:
        return s
    body = s[1:-1]
    if "\\" not in body:
        return body
    out = []
    i = 0
    n = len(body)
    esc = {"n": "\n", "t": "\t", "r": "\r", '"': '"', "'": "'",
           "\\": "\\", "0": "\0"}
    while i < n:
        c = body[i]
        if c == "\\" and i + 1 < n:
            out.append(esc.get(body[i + 1], body[i + 1]))
            i += 2
            continue
        out.append(c)
        i += 1
    return "".join(out)


def lua_value(s):
    """Lua 字面量 → Python。表统一转 list（本游戏位置数组里没有字典表）。"""
    s = (s or "").strip()
    if not s or s == "nil":
        return None
    if s == "true":
        return True
    if s == "false":
        return False
    c = s[0]
    if c in "\"'":
        return unquote(s)
    if c == "{":
        if s[-1] != "}":
            return s
        return [lua_value(x) for x in split_top(s[1:-1])]
    if _NUM.match(s):
        return int(s)
    if _FLT.match(s):
        try:
            return float(s)
        except ValueError:
            return s
    return s


def parse_pos_array(inner):
    """`{v1, v2, ...}` → Python list。★ 先剥最外层花括号。"""
    s = inner.strip()
    if not (s.startswith("{") and s.endswith("}")):
        return None
    return [lua_value(x) for x in split_top(s[1:-1])]


# ================================================================ 表解析
def field_map(text, mod, name):
    """从 `<name> = function(key)` 的 cache 块里取权威字段映射。

    返回 [(field, lua_index), ...]；找不到返回 None。
    """
    m = re.search(r"Config\.%s\.%s_cache\[key\]\s*=\s*\{" % (re.escape(mod),
                                                             re.escape(name)),
                  text)
    if not m:
        return None
    body = text[m.end() - 1: match_brace(text, m.end() - 1) + 1]
    pairs = re.findall(r"(\w+)\s*=\s*base\[(\d+)\]", body)
    return [(f, int(i)) for f, i in pairs] or None


def iter_pos_entries(text, mod, name):
    """产出 (key, values) —— `<name>_table` 里的全部位置数组条目。"""
    m = re.search(r"Config\.%s\.%s_table\s*=\s*\{" % (re.escape(mod),
                                                      re.escape(name)),
                  text)
    if not m:
        return
    start = m.end() - 1
    body = text[start: match_brace(text, start) + 1]
    pat = re.compile(r"\[(\d+)\]\s*=\s*\[\[")
    pos = 0
    while True:
        e = pat.search(body, pos)
        if not e:
            return
        j = body.find("{", e.end())
        if j < 0:
            return
        k = match_brace(body, j)
        vals = parse_pos_array(body[j:k + 1])
        pos = k + 1
        if vals is None:
            continue
        yield int(e.group(1)), vals


def iter_group_entries(text, mod, name=GROUP_TABLE):
    """`data_get_skill_group = { [gid] = {sid, sid, ...} }` → (gid, [sid...])。"""
    m = re.search(r"Config\.%s\.%s\s*=\s*\{" % (re.escape(mod),
                                                re.escape(name)), text)
    if not m:
        return
    start = m.end() - 1
    body = text[start: match_brace(text, start) + 1]
    pat = re.compile(r"\[(\d+)\]\s*=\s*\{")
    pos = 0
    while True:
        e = pat.search(body, pos)
        if not e:
            return
        k = match_brace(body, e.end() - 1)
        inner = body[e.end(): k]
        pos = k + 1
        ids = []
        for x in split_top(inner):
            x = x.strip()
            if _NUM.match(x):
                ids.append(int(x))
        if ids:
            yield int(e.group(1)), ids


def declared_lengths(text, mod):
    """取 `<mod>.<name>_length = N` 声明（lua 自己写的条数，用来校验解析）。"""
    out = {}
    for m in re.finditer(r"Config\.%s\.(\w+)_length\s*=\s*(\d+)" % re.escape(mod),
                         text):
        out[m.group(1)] = int(m.group(2))
    return out


def scan_file(path, want_pos=POS_TABLES, want_group=True):
    """解析一个 lua 文件 → {'pos': {name: (mod, mapping, entries)},
                              'group': [(gid, [sid])],
                              'decl': {name: 声明条数}}"""
    out = {"pos": {}, "group": [], "decl": {}}
    if not os.path.exists(path):
        return out
    try:
        with open(path, encoding="utf-8", errors="replace") as stream:
            text = stream.read()
    except Exception:
        return out

    mods = {}
    for m in re.finditer(r"Config\.(\w+)\.(\w+)_table\s*=\s*\{", text):
        mods.setdefault(m.group(2), m.group(1))

    for name in want_pos:
        mod = mods.get(name)
        if not mod:
            continue
        mapping = field_map(text, mod, name)
        if not mapping:
            continue
        entries = list(iter_pos_entries(text, mod, name))
        if entries:
            out["pos"][name] = (mod, mapping, entries)
            dl = declared_lengths(text, mod)
            if name in dl:
                out["decl"][name] = dl[name]

    if want_group:
        for mod in re.findall(r"Config\.(\w+)\.%s\s*=\s*\{" % GROUP_TABLE, text):
            g = list(iter_group_entries(text, mod))
            if g:
                out["group"].extend(g)
                out["decl"][GROUP_TABLE] = len(g)
                dl = declared_lengths(text, mod)
                if GROUP_TABLE in dl:
                    out["decl"][GROUP_TABLE] = dl[GROUP_TABLE]
                break
    return out


# ================================================================ 数据
_UNIT1 = {}
_UNIT2 = {}
_UNIT_ORDER = []          # 文件顺序（用于「前 3 条样例」）
_SKILL = {}
_SKILL_ORDER = []
_EFFECT = {}
_EFFECT_ORDER = []
_GROUP = {}
_MAP = {}                 # 表名 → [(field, idx)]（自证：来自 lua 的 function）
_SRCINFO = []
_LOADED = False


def _fingerprint():
    fp = {}
    for rel, _new, _desc in ALL_SOURCES:
        p = _resolve(rel)
        try:
            st = os.stat(p)
            fp[rel] = [st.st_size, int(st.st_mtime)]
        except Exception:
            fp[rel] = None
    return fp


def _rows(mapping, entries):
    """按权威映射把位置数组变成 dict（Lua 1-based → Python 0-based）。"""
    out = []
    nmax = max(i for _f, i in mapping)
    for key, vals in entries:
        d = {"_key": key}
        for f, i in mapping:
            v = vals[i - 1] if 1 <= i <= len(vals) else None
            d[f] = v
        d["_arity"] = len(vals)
        if len(vals) < nmax:
            d["_short"] = True
        out.append(d)
    return out


def load(force=False):
    """解析并缓存。返回 True 表示有数据。"""
    global _UNIT1, _UNIT2, _SKILL, _EFFECT, _GROUP, _MAP, _SRCINFO
    global _UNIT_ORDER, _SKILL_ORDER, _EFFECT_ORDER, _LOADED
    if _LOADED and not force:
        return True
    fp = _fingerprint()

    if not force and os.path.exists(CACHE):
        try:
            c = json.load(open(CACHE, encoding="utf-8"))
            if c.get("_fingerprint") == fp and c.get("skills"):
                _UNIT1 = {int(k): v for k, v in c.get("unit1", {}).items()}
                _UNIT2 = {int(k): v for k, v in c.get("unit2", {}).items()}
                _SKILL = {int(k): v for k, v in c.get("skills", {}).items()}
                _EFFECT = {int(k): v for k, v in c.get("effects", {}).items()}
                _GROUP = {int(k): v for k, v in c.get("skill_groups", {}).items()}
                _MAP = c.get("_map", {})
                _SRCINFO = c.get("_sources", [])
                _UNIT_ORDER = c.get("_unit_order", list(_UNIT2))
                _SKILL_ORDER = c.get("_skill_order", list(_SKILL))
                _EFFECT_ORDER = c.get("_effect_order", list(_EFFECT))
                _LOADED = True
                return True
        except Exception:
            pass

    _UNIT1, _UNIT2, _SKILL, _EFFECT, _GROUP = {}, {}, {}, {}, {}
    _UNIT_ORDER, _SKILL_ORDER, _EFFECT_ORDER = [], [], []
    _MAP, _SRCINFO = {}, []

    for rel, is_new, desc in ALL_SOURCES:
        path = _resolve(rel)
        if not os.path.exists(path):
            _SRCINFO.append({"file": rel, "desc": desc, "new": is_new,
                             "ok": False, "note": "missing"})
            continue
        got = scan_file(path)
        n1 = n2 = ns = ne = ng = 0
        for name, (mod, mapping, entries) in got["pos"].items():
            _MAP[name] = mapping
            rows = _rows(mapping, entries)
            if name == "data_unit1":
                for d in rows:
                    if d["_key"] not in _UNIT1:
                        _UNIT1[d["_key"]] = d
                        _UNIT_ORDER.append(d["_key"])
                n1 = len(rows)
            elif name == "data_unit2":
                for d in rows:
                    if d["_key"] not in _UNIT2:
                        _UNIT2[d["_key"]] = d
                        _UNIT_ORDER.append(d["_key"])
                n2 = len(rows)
            elif name == "data_get_skill":
                for d in rows:
                    if d["_key"] not in _SKILL:
                        _SKILL[d["_key"]] = d
                        _SKILL_ORDER.append(d["_key"])
                ns = len(rows)
            elif name == "data_get_effect":
                for d in rows:
                    if d["_key"] not in _EFFECT:
                        _EFFECT[d["_key"]] = d
                        _EFFECT_ORDER.append(d["_key"])
                ne = len(rows)
        for gid, ids in got["group"]:
            _GROUP.setdefault(gid, ids)
        ng = len(got["group"])
        # ★ 用 lua 自己写的 `_length` 校验解析条数（自证）
        decl = got.get("decl", {})
        chk = {}
        for short, tbl, n in (("unit1", "data_unit1", n1),
                              ("unit2", "data_unit2", n2),
                              ("skill", "data_get_skill", ns),
                              ("effect", "data_get_effect", ne),
                              ("group", GROUP_TABLE, ng)):
            if tbl in decl:
                chk[short] = [n, decl[tbl]]
        _SRCINFO.append({"file": rel, "desc": desc, "new": is_new, "ok": True,
                         "unit1": n1, "unit2": n2, "skill": ns,
                         "effect": ne, "group": ng,
                         "decl": chk,
                         "decl_ok": all(a == b for a, b in chk.values()),
                         "bytes": os.path.getsize(path)})

    _LOADED = True
    try:
        json.dump({
            "_fingerprint": fp,
            "_generated": time.strftime("%Y-%m-%d %H:%M:%S"),
            "_sources": _SRCINFO,
            "_map": _MAP,
            "_unit_order": _UNIT_ORDER,
            "_skill_order": _SKILL_ORDER,
            "_effect_order": _EFFECT_ORDER,
            "unit1": {str(k): v for k, v in _UNIT1.items()},
            "unit2": {str(k): v for k, v in _UNIT2.items()},
            "skills": {str(k): v for k, v in _SKILL.items()},
            "effects": {str(k): v for k, v in _EFFECT.items()},
            "skill_groups": {str(k): v for k, v in _GROUP.items()},
        }, open(CACHE, "w", encoding="utf-8"),
            ensure_ascii=False, separators=(",", ":"))
    except Exception as e:
        print(f"  ⚠️ 缓存写入失败: {e}", file=sys.stderr)
    return bool(_UNIT1 or _UNIT2 or _SKILL)


# ================================================================ 查询
def unit(bid):
    """单位/怪物信息：unit1 + unit2 合并（unit2 字段更全，优先）。"""
    load()
    bid = int(bid)
    a, b = _UNIT1.get(bid), _UNIT2.get(bid)
    if not a and not b:
        return None
    d = {}
    if a:
        d.update(a)
    if b:
        d.update(b)
    d["bid"] = bid
    d["_tables"] = [t for t, v in (("unit1", a), ("unit2", b)) if v]
    if a:
        d["_unit1"] = {k: v for k, v in a.items() if not k.startswith("_")}
    if b:
        d["_unit2"] = {k: v for k, v in b.items() if not k.startswith("_")}
    return d


def unit_all():
    load()
    return {k: unit(k) for k in set(_UNIT1) | set(_UNIT2)}


def unit_name(bid):
    u = unit(bid)
    return (u or {}).get("name") or f"#{bid}"


def skill(sid, with_effects=True):
    """技能详情。`effects` 为 effect_list 里各 effect bid 的解析结果。"""
    load()
    sid = int(sid)
    s = _SKILL.get(sid)
    if not s:
        return None
    d = {k: v for k, v in s.items() if not k.startswith("_")}
    d["bid"] = sid
    d["id"] = sid
    if with_effects:
        eff = []
        for eid in (d.get("effect_list") or []):
            if isinstance(eid, int):
                e = _EFFECT.get(eid)
                if e:
                    eff.append({k: v for k, v in e.items()
                                if not k.startswith("_")})
                else:
                    eff.append({"bid": eid})
        d["effects"] = eff
    g = d.get("group")
    if isinstance(g, int) and g in _GROUP:
        d["group_ids"] = list(_GROUP[g])
    return d


def skill_all():
    load()
    return {k: skill(k) for k in _SKILL}


def skill_name(sid):
    s = _SKILL.get(int(sid)) if _LOADED or load() else None
    return (s or {}).get("name") or f"#{sid}"


def effect(eid):
    load()
    e = _EFFECT.get(int(eid))
    if not e:
        return None
    d = {k: v for k, v in e.items() if not k.startswith("_")}
    d["bid"] = int(eid)
    return d


def effect_all():
    load()
    return dict(_EFFECT)


def skill_group(gid):
    load()
    return list(_GROUP.get(int(gid), []))


def skills_of_owner(owner):
    """按持有者名（伙伴名 / '通用'）取技能。"""
    load()
    return [skill(k, with_effects=False) for k, v in _SKILL.items()
            if v.get("owner") == owner]


def skills_of_group(gid):
    load()
    return [skill(k, with_effects=False) for k in _GROUP.get(int(gid), [])
            if k in _SKILL]


def search(kw, limit=30):
    """搜单位名 / 技能名 / 技能持有者 / 技能描述 / 效果描述。"""
    load()
    kw = str(kw)
    out = []
    for k in _UNIT_ORDER:
        u = _UNIT2.get(k) or _UNIT1.get(k) or {}
        if kw in str(u.get("name") or "") or kw == str(k):
            out.append(("unit", k, u.get("name"),
                        f"career={u.get('career')} star={u.get('star')} "
                        f"lev={u.get('lev')}"))
            if len(out) >= limit:
                return out
    for k in _SKILL_ORDER:
        s = _SKILL[k]
        blob = " ".join(str(s.get(f) or "") for f in
                        ("name", "owner", "des", "skill_desc", "buff_des"))
        if kw in blob or kw == str(k):
            out.append(("skill", k, s.get("name"),
                        f"{s.get('owner')} lv{s.get('level')} "
                        f"{s.get('type')}"))
            if len(out) >= limit:
                return out
    for k in _EFFECT_ORDER:
        e = _EFFECT[k]
        if kw in str(e.get("effect_desc") or ""):
            out.append(("effect", k, e.get("effect_desc")[:40],
                        f"group={e.get('group')}"))
            if len(out) >= limit:
                return out
    return out[:limit]


def partner_unit(pbid):
    """★ 由伙伴 bid 反查它在 unit2 里的「战斗单位」记录。

    实测连接键（103/113 伙伴命中且**名字一致**）：
        partner_data.res_id  ==  unit2.body_id
        partner_data.bid     ==  unit2.head_icon  (字符串)
    剩下 10 个是美术资源复用（同一 body_id 被多个单位用），反查会命中别人。
    """
    load()
    try:
        import gamedata as G
        G.load()
    except Exception:
        return None
    try:
        import gamedata
        p = gamedata._PARTNERS.get(int(pbid))
    except Exception:
        p = None
    if not p:
        return None
    res = p.get("res_id")
    hits = [u for u in _UNIT2.values() if u.get("body_id") == res] if res else []
    return {"partner": p, "units": hits,
            "name_match": any(u.get("name") == p.get("name") for u in hits)}


def stats():
    load()
    raw = {}
    for si in _SRCINFO:
        for f in ("unit1", "unit2", "skill", "effect", "group"):
            if si.get(f):
                raw[f] = raw.get(f, 0) + si[f]
    return {
        "unit1": len(_UNIT1),
        "unit2": len(_UNIT2),
        "unit_total": len(set(_UNIT1) | set(_UNIT2)),
        "unit_both": len(set(_UNIT1) & set(_UNIT2)),
        "unit1_raw": raw.get("unit1", 0),
        "unit2_raw": raw.get("unit2", 0),
        "skills": len(_SKILL),
        "skills_raw": raw.get("skill", 0),
        "effects": len(_EFFECT),
        "effects_raw": raw.get("effect", 0),
        "skill_groups": len(_GROUP),
        "skill_groups_raw": raw.get("group", 0),
        "skill_owners": len({v.get("owner") for v in _SKILL.values()}),
        "unit_names": len({v.get("name") for v in
                           list(_UNIT1.values()) + list(_UNIT2.values())}),
        "cache": os.path.exists(CACHE),
        "cfg_dir": cfg_dir(),
    }


def sources():
    load()
    return list(_SRCINFO)


def mapping(name):
    """返回某张表的权威字段映射（证明位置来自 lua 的 function）。"""
    load()
    return list(_MAP.get(name, []))


# ================================================================ 对照
def cross_check():
    """与 gamedata.py 对照 —— 看新表补了什么。"""
    load()
    res = {"gamedata": None, "skill_overlap": 0, "skill_new": 0,
           "skill_name_mismatch": 0, "skill_name_same": 0,
           "skill_icon_lost": 0, "skill_usdesc_is_power": 0,
           "skill_coincide": 0, "res_hit": 0, "res_namematch": 0,
           "res_total": 0, "samples": [], "misalign_samples": []}
    try:
        import gamedata as G
        import gamedata
    except Exception as e:
        res["gamedata"] = f"import 失败: {e}"
        return res
    res["gamedata"] = G.stats()
    gamedata.load()
    old = dict(gamedata._SKILLS)

    for sid, s in _SKILL.items():
        o = old.get(sid)
        if o is None:
            res["skill_new"] += 1
            continue
        res["skill_overlap"] += 1
        if o.get("name") == s.get("name"):
            res["skill_name_same"] += 1
        else:
            res["skill_name_mismatch"] += 1
        # gamedata 把 item 的字段位置硬套到 skill 上：
        #   [2]=owner 被当成 icon   → icon 恒为 None（owner 是字符串）
        #   [24]=power 被当成 use_desc → use_desc 恒等于 power
        #   [3]=group 被当成 type、[4]=next_id 被当成 sub_type、
        #   [5]=level 被当成 quality  → 位置巧合，但字段名含义全错
        if o.get("icon") is None and s.get("icon"):
            res["skill_icon_lost"] += 1
        if str(o.get("use_desc")) == str(s.get("power")):
            res["skill_usdesc_is_power"] += 1
        if (o.get("type") == s.get("group")
                and o.get("sub_type") == s.get("next_id")
                and o.get("quality") == s.get("level")):
            res["skill_coincide"] += 1
        if len(res["misalign_samples"]) < 4:
            res["misalign_samples"].append(
                (sid, s.get("name"), o, {k: s.get(k) for k in
                                         ("group", "next_id", "level",
                                          "type", "cd", "icon", "power")}))

    # 伙伴 ↔ unit2 连接键验证
    parts = gamedata._PARTNERS
    byres = {}
    for v in _UNIT2.values():
        r = v.get("body_id")
        if isinstance(r, str) and r:
            byres.setdefault(r, []).append(v)
    for pb, pv in parts.items():
        res["res_total"] += 1
        r = pv.get("res_id")
        hits = byres.get(r) if r else None
        if not hits:
            continue
        res["res_hit"] += 1
        if any(x.get("name") == pv.get("name") for x in hits):
            res["res_namematch"] += 1

    for sid in _SKILL_ORDER:
        if sid not in old:
            s = _SKILL[sid]
            res["samples"].append((sid, s.get("name"), s.get("owner"),
                                   s.get("type"), s.get("level")))
            if len(res["samples"]) >= 12:
                break
    return res


# ================================================================ CLI
def _show(kind, rows, n=3, title=None):
    print(f"\n★ {title or kind} 前 {n} 条样例（文件顺序）")
    for i, r in enumerate(rows[:n], 1):
        if kind == "unit":
            print(f"  [{i}] bid={r.get('bid')} name={r.get('name')!r} "
                  f"career={r.get('career')} camp={r.get('camp_type')} "
                  f"star={r.get('star')} lev={r.get('lev')} "
                  f"type={r.get('type')} sub_type={r.get('sub_type')} "
                  f"body_id={r.get('body_id')!r} "
                  f"head_icon={r.get('head_icon')!r} "
                  f"fight_effect={r.get('fight_effect')!r} "
                  f"tables={r.get('_tables')}")
        elif kind == "skill":
            print(f"  [{i}] bid={r.get('bid')} name={r.get('name')!r} "
                  f"owner={r.get('owner')!r} group={r.get('group')} "
                  f"next_id={r.get('next_id')} lv={r.get('level')} "
                  f"type={r.get('type')} cd={r.get('cd')} "
                  f"power={r.get('power')} icon={r.get('icon')!r} "
                  f"effects={[e.get('bid') for e in (r.get('effects') or [])]}")
            print(f"        des: {(r.get('des') or '')[:100]}")
        elif kind == "effect":
            print(f"  [{i}] bid={r.get('bid')} group={r.get('group')} "
                  f"target_type={r.get('target_type')} "
                  f"effect_type={r.get('effect_type')} "
                  f"anime_res={r.get('anime_res')!r} "
                  f"actions={r.get('action_list')} "
                  f"hit_effect={r.get('hit_effect_list')} "
                  f"desc={(r.get('effect_desc') or '')[:40]!r}")
        elif kind == "group":
            print(f"  [{i}] gid={r[0]} ids={r[1]}")


def _show_pairs(rows, n=3, title="样例"):
    """通用打印：每行 `[i] bid  name  (extra...)`（容忍任意元组长度）。"""
    print(f"\n★ {title}")
    for i, r in enumerate(rows[:n], 1):
        if isinstance(r, (list, tuple)):
            head = "  ".join(str(x) for x in r[:2])
            extra = "  ".join(str(x) for x in r[2:])
        else:
            head, extra = str(r), ""
        print(f"  [{i}] {head}   ({extra})")


def main():
    argv = sys.argv[1:]
    force = "--force" in argv

    def opt(name, default=None):
        if name in argv:
            i = argv.index(name)
            if i + 1 < len(argv):
                return argv[i + 1]
            return default
        return default

    ok = load(force=force)
    s = stats()
    print("=" * 78)
    print("單位 / 技能 配置表  (unitdata.py)")
    print("=" * 78)
    print(f"  配置目录 : {s['cfg_dir']}")
    print(f"  解密输入 : {DEC_DIR}")
    print(f"  缓存文件 : {CACHE}  ({'有' if s['cache'] else '无'})")
    if not ok:
        print("\n⚠️ 解析失败：找不到 lua 源，也没缓存")
        return 1
    print("\n  每类条数（原始 / 去重）：")
    print(f"    單位 data_unit1  : {s['unit1_raw']:>6} / {s['unit1']}")
    print(f"    單位 data_unit2  : {s['unit2_raw']:>6} / {s['unit2']}")
    print(f"    單位 合计        : {s['unit1_raw'] + s['unit2_raw']:>6} / "
          f"{s['unit_total']}   (unit1∩unit2 = {s['unit_both']}，两表 bid 段不重叠)")
    print(f"    技能 data_get_skill       : {s['skills_raw']:>6} / {s['skills']}"
          f"   持有者 {s['skill_owners']} 个")
    print(f"    技能效果 data_get_effect  : {s['effects_raw']:>6} / {s['effects']}")
    print(f"    技能组 data_get_skill_group: {s['skill_groups_raw']:>6} / "
          f"{s['skill_groups']}")
    print(f"    单位名字去重 : {s['unit_names']}")

    print("\n  源文件明细（原始条目数 / lua 声明的 _length 校验）：")
    for si in sources():
        if not si.get("ok"):
            print(f"    ✗ {si['file']:<32} {si['desc']}  ({si.get('note')})")
            continue
        tag = "★新解密" if si["new"] else "  明文  "
        print(f"    {tag} {si['file']:<32} unit1={si['unit1']:<5} "
              f"unit2={si['unit2']:<6} skill={si['skill']:<5} "
              f"effect={si['effect']:<5} group={si['group']:<4} "
              f"({si['bytes']} B)")
        chk = si.get("decl") or {}
        if chk:
            bad = [f"{k}:{v[0]}!={v[1]}" for k, v in chk.items() if v[0] != v[1]]
            okk = "✓ 全部一致" if not bad else "✗ " + ", ".join(bad)
            print(f"          _length 校验: {okk}  "
                  + " ".join(f"{k}={v[1]}" for k, v in chk.items()))

    print("\n  权威字段映射（来自各文件 function(key) 的 base[N]）：")
    for tn in POS_TABLES:
        mp = mapping(tn)
        if mp:
            print(f"    {tn:<16} {len(mp)} 字段: "
                  + ", ".join(f"{f}=base[{i}]" for f, i in mp))

    cat = opt("--cat")
    if "--find" in argv:
        kw = opt("--find", "")
        hits = search(kw)
        print(f"\n搜索「{kw}」→ {len(hits)} 条")
        for kind, k, nm, extra in hits:
            print(f"  [{kind:<6}] {k:<10} {nm}   ({extra})")
        return 0

    if "--cross" in argv:
        r = cross_check()
        print("\n" + "=" * 78)
        print("与 gamedata.py / codex 对照")
        print("=" * 78)
        print(f"  gamedata.stats()  : {r['gamedata']}")
        print(f"  本模块技能总数    : {len(_SKILL)}")
        print(f"  与 gamedata 重叠  : {r['skill_overlap']}"
              f"   (名字相同 {r['skill_name_same']} /"
              f" 名字不同 {r['skill_name_mismatch']})")
        print(f"  ★ gamedata 没有   : {r['skill_new']}")
        print(f"  gamedata icon 丢失 : {r['skill_icon_lost']}"
              f"/{r['skill_overlap']}  (它把 [20]=icon 当成 [3]=icon 位置，取到 owner 字符串)")
        print(f"  gamedata use_desc 实为 power: {r['skill_usdesc_is_power']}"
              f"/{r['skill_overlap']}")
        print(f"  巧合对齐(group/next_id/level 与 item 的 type/sub_type/quality 同位置): "
              f"{r['skill_coincide']}")
        print(f"  伙伴↔unit2 连接键 res_id==body_id : "
              f"命中 {r['res_hit']}/{r['res_total']}，"
              f"其中名字一致 {r['res_namematch']}")
        print("\n  gamedata 缺失的技能样例（前 12）：")
        for sid, nm, ow, ty, lv in r["samples"]:
            print(f"    {sid:<10} {nm:<22} owner={ow} {ty} lv{lv}")
        print("\n  同一条 bid 两边对照（证明字段名含义不同）：")
        for sid, nm, o, n in r["misalign_samples"]:
            print(f"    bid={sid} {nm}")
            print(f"      gamedata : type={o.get('type')} "
                  f"sub_type={o.get('sub_type')} quality={o.get('quality')} "
                  f"icon={o.get('icon')!r} use_desc={o.get('use_desc')!r}")
            print(f"      unitdata : group={n.get('group')} "
                  f"next_id={n.get('next_id')} level={n.get('level')} "
                  f"type={n.get('type')!r} cd={n.get('cd')} "
                  f"icon={n.get('icon')!r} power={n.get('power')}")
        return 0

    if cat in (None, "unit"):
        _show("unit", [unit(k) for k in _UNIT_ORDER[:3]],
              title="單位 (unit1+unit2 合并)")
    if cat in (None, "skill"):
        _show("skill", [skill(k) for k in _SKILL_ORDER[:3]])
    if cat in (None, "effect"):
        _show("effect", [effect(k) for k in _EFFECT_ORDER[:3]])
    if cat in (None, "group"):
        _show("group", list(_GROUP.items())[:3])

    if cat is None:
        print("\n★ 与 gamedata.py 对照（关键结论）")
        r = cross_check()
        print(f"  gamedata 技能 {r['gamedata']['skills']} 条 → 本模块 "
              f"{len(_SKILL)} 条，新增 {r['skill_new']} 条")
        print(f"  重叠 {r['skill_overlap']} 条名字全同；"
              f"其中 icon 丢失 {r['skill_icon_lost']} 条、"
              f"use_desc 实为 power {r['skill_usdesc_is_power']} 条")
        _show_pairs(r["samples"][:3], title="gamedata 没有的技能样例")
    return 0


if __name__ == "__main__":
    sys.exit(main())
