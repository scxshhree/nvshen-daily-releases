#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""gamedata"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
except Exception:
    pass

# 配置目录（开发机路径；发行包不带 lua，会走缓存）
CFG_DIRS = [
    os.path.join(os.path.dirname(HERE), "src_lua", "config"),
    os.path.join(HERE, "src_lua", "config"),
    r"..\src_lua\config",
]
CACHE = os.path.join(HERE, "gamedata_cache.json")

# 阵营编号 -> 名字（partner_data 的 camp_type）
CAMP_NAME = {1: "冰海軍", 2: "熔岩團", 3: "暴風隊", 4: "登神者",
             5: "異化魔", 6: "光", 7: "暗"}


def cfg_dir():
    for d in CFG_DIRS:
        if os.path.isdir(d):
            return d
    return None


# ---------------------------------------------------------------- 解析
def _grab(s, i):
    """从 s[i]=='{' 开始，返回配对的完整 {...}。"""
    depth, k = 0, i
    n = len(s)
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


def _field(body, key):
    """取 `key=value` 的 value（字符串去引号，数字转 int）。"""
    m = re.search(r"\b" + re.escape(key) + r"\s*=\s*"
                  r"(\"(?:[^\"\\]|\\.)*\"|'(?:[^'\\]|\\.)*'|-?\d+|true|false)",
                  body)
    if not m:
        return None
    v = m.group(1)
    if v.startswith(('"', "'")):
        return v[1:-1]
    if v == "true":
        return True
    if v == "false":
        return False
    try:
        return int(v)
    except ValueError:
        return v


def _parse_pos_array(inner):
    """解析位置数组 `{10401, "基礎芯核", 10401, 9, 2, 3, ...}`。

    ★ 字段位置来自 Lua 自己的映射（`data_unit = function(key)` 里写的），
      是权威定义。Lua 1-based → Python 0-based：
        base[1]=id   → parts[0]
        base[2]=name → parts[1]
        base[3]=icon → parts[2]
        base[4]=type → parts[3]
        base[5]=sub_type → parts[4]
        base[6]=quality  → parts[5]
        base[7]=overlap  → parts[6]
        base[15]=desc    → parts[14]
        base[16]=lev     → parts[15]
        base[24]=type_desc → parts[23]
        base[25]=use_desc  → parts[24]
    """
    parts = []
    buf = []
    depth = 0
    inq = None
    # ★ 必须剥掉最外层花括号 —— 否则所有逗号都在 depth=1 上，切不开
    s = inner.strip()
    if s.startswith("{"):
        s = s[1:]
    if s.endswith("}"):
        s = s[:-1]
    i = 0
    n = len(s)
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
        elif c in "{(":
            depth += 1
            buf.append(c)
        elif c in "})":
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

    def unq(s):
        s = (s or "").strip()
        if len(s) >= 2 and s[0] in "\"'" and s[-1] == s[0]:
            return s[1:-1].replace("\\n", "\n")
        return s

    def num(s):
        try:
            return int((s or "").strip())
        except ValueError:
            return None

    if len(parts) < 6:
        return None
    name = unq(parts[1]) if len(parts) > 1 else ""
    if not name or name.startswith("{"):
        return None
    d = {"name": name}
    if len(parts) > 0:
        d["id"] = num(parts[0])
    if len(parts) > 2:
        d["icon"] = num(parts[2])
    if len(parts) > 3:
        d["type"] = num(parts[3])
    if len(parts) > 4:
        d["sub_type"] = num(parts[4])
    if len(parts) > 5:
        d["quality"] = num(parts[5])
    if len(parts) > 6:
        d["overlap"] = num(parts[6])
    if len(parts) > 14:
        desc = unq(parts[14])
        if desc and not desc.startswith("{"):
            d["desc"] = desc
    if len(parts) > 23:
        tn = unq(parts[23])
        if tn and not tn.startswith("{"):
            d["type_desc"] = tn
    if len(parts) > 24:
        ud = unq(parts[24])
        if ud and not ud.startswith("{"):
            d["use_desc"] = ud
    return d


def parse_table(path, table_name, key_field=None, fields=()):
    """解析 `Config.X.<table_name> = { ... }` 里的所有 `[k] = {...}` 条目。

    返回 {key: {field: value}}。key 默认取条目里的 `id`/`bid`。
    """
    out = {}
    if not os.path.exists(path):
        return out
    try:
        t = open(path, encoding="utf-8", errors="replace").read()
    except Exception:
        return out
    i = t.find(table_name + " = {")
    if i < 0:
        # 有的表没有 Config. 前缀
        i = t.find(table_name + "={")
    if i < 0:
        return out
    body = _grab(t, t.find("{", i))
    for m in re.finditer(r"\[(\d+)\]\s*=\s*\{", body):
        ent = _grab(body, m.end() - 1)
        d = {}
        for f in fields:
            v = _field(ent, f)
            if v is not None:
                d[f] = v
        if not d:
            continue
        k = d.get(key_field) if key_field else None
        if k is None:
            k = int(m.group(1))
        out[int(k)] = d
    return out


# ---------------------------------------------------------------- 数据
_ITEMS = {}
_PARTNERS = {}
_SKILLS = {}
_AVATARS = {}
_LOADED = False


def _fingerprint(cd):
    """源文件指纹（名字+大小+mtime），用于判断缓存是否过期。"""
    fp = {}
    if not cd:
        return fp
    for fn in sorted(os.listdir(cd)):
        if fn.endswith(".lua") and fn.split("_")[0] in (
                "item", "partner", "skill", "avatar"):
            try:
                st = os.stat(os.path.join(cd, fn))
                fp[fn] = [st.st_size, int(st.st_mtime)]
            except Exception:
                pass
    return fp


def _merge_extra_sources():
    """合并更全的名字库（可选）。

    ★ `probe_bag_full.py` 会从 CDN 拉**线上最新**的 `item_data*.luac`
      （本地 src_lua 是 APK 反编译版，较旧：本地 1772 条 vs 线上 2245 条），
      并缓存到 `bag_itemdb_cache.json`（实测 4056 条）。
      这里把它并进来，补齐本地缺的 bid。
    """
    global _ITEMS
    p = os.path.join(HERE, "bag_itemdb_cache.json")
    if not os.path.exists(p):
        return
    try:
        d = json.load(open(p, encoding="utf-8"))
    except Exception:
        return
    # 结构可能是 {bid: {...}} 或 {"items": {...}}
    tbl = d.get("items") if isinstance(d, dict) else None
    if not isinstance(tbl, dict):
        tbl = d if isinstance(d, dict) else {}
    n = 0
    for k, v in tbl.items():
        try:
            bid = int(k)
        except (ValueError, TypeError):
            continue
        if bid in _ITEMS:
            continue
        if isinstance(v, str):
            _ITEMS[bid] = {"name": v}
            n += 1
        elif isinstance(v, dict) and v.get("name"):
            _ITEMS[bid] = dict(v)
            n += 1
    return n


def load(force=False):
    """加载数据（优先缓存）。返回 True 表示成功。"""
    global _ITEMS, _PARTNERS, _SKILLS, _AVATARS, _LOADED
    if _LOADED and not force:
        return True
    cd = cfg_dir()
    fp = _fingerprint(cd)

    if not force and os.path.exists(CACHE):
        try:
            c = json.load(open(CACHE, encoding="utf-8"))
            if c.get("_fingerprint") == fp and c.get("items"):
                _ITEMS = {int(k): v for k, v in c["items"].items()}
                _PARTNERS = {int(k): v for k, v in c["partners"].items()}
                _SKILLS = {int(k): v for k, v in c.get("skills", {}).items()}
                _AVATARS = {int(k): v for k, v in c.get("avatars", {}).items()}
                _LOADED = True
                return True
        except Exception:
            pass

    if not cd:
        # 没有 lua 源 —— 尽量读缓存（不管指纹）
        if os.path.exists(CACHE):
            try:
                c = json.load(open(CACHE, encoding="utf-8"))
                _ITEMS = {int(k): v for k, v in c.get("items", {}).items()}
                _PARTNERS = {int(k): v for k, v in c.get("partners", {}).items()}
                _SKILLS = {int(k): v for k, v in c.get("skills", {}).items()}
                _AVATARS = {int(k): v for k, v in c.get("avatars", {}).items()}
                _LOADED = bool(_ITEMS or _PARTNERS)
                return _LOADED
            except Exception:
                pass
        return False

    # ---- 物品 ----
    # ★ 真实结构（实测 item_data1.lua）：
    #     Config.ItemData1.data_unit_table = {
    #         [10401] = [[{10401, "基礎芯核", 10401, 9, 2, 3, 9999, 1, 1, 0,
    #                      {}, {}, {}, {{3,0}}, "描述…", 1, 0, 2, {},
    #                      0, 0, 0, {1,9}, "招募道具", "作用：夥伴招募", 1, 0}]],
    #     }
    #   是**位置数组**（无字段名），双层 [[ ]] 包一条。
    #   位置含义（比对多个已知 bid 得出）：
    #     [0]=bid  [1]=名字  [2]=图标  [5]=品质  [6]=堆叠上限
    #     [13]=使用效果  [14]=描述  [23]=类型名  [24]=作用说明
    for fn in ["item_data.lua"] + [f"item_data{i}.lua" for i in range(1, 13)]:
        p = os.path.join(cd, fn)
        if not os.path.exists(p):
            continue
        try:
            t = open(p, encoding="utf-8", errors="replace").read()
        except Exception:
            continue
        # ★ 必须找 "data_unit_table = {"（带等号）——
        #   首次出现的 "data_unit_table" 是 function 里的引用，不是表定义
        i = t.find("data_unit_table = {")
        if i < 0:
            i = t.find("data_unit_table={")
        if i < 0:
            continue
        body = _grab(t, t.find("{", i))
        for m in re.finditer(r"\[(\d+)\]\s*=\s*\[\[", body):
            key = int(m.group(1))
            j = body.find("]]", m.end())
            if j < 0:
                continue
            inner = body[m.end():j].strip()
            if not inner.startswith("{"):
                continue
            d = _parse_pos_array(inner)
            if d:
                _ITEMS[key] = d
    # 兜底：老式 [k] = {name="..."} 结构
    if not _ITEMS:
        for fn in ["item_data.lua"] + [f"item_data{i}.lua"
                                       for i in range(1, 13)]:
            p = os.path.join(cd, fn)
            if not os.path.exists(p):
                continue
            t = open(p, encoding="utf-8", errors="replace").read()
            for m in re.finditer(r"\[(\d+)\]\s*=\s*\{", t):
                ent = _grab(t, m.end() - 1)
                nm = _field(ent, "name")
                if nm:
                    _ITEMS[int(m.group(1))] = {
                        "name": nm,
                        "quality": _field(ent, "quality"),
                        "type": _field(ent, "type"),
                    }

    # ---- 伙伴 ----
    pp = os.path.join(cd, "partner_data.lua")
    pfields = ("bid", "name", "type", "pos_type", "camp_type", "init_star",
               "bustid", "head_icon", "res_id", "item_id", "piece_id",
               "draw_res", "rare_flag", "introduce_str", "hero_pos")
    _PARTNERS = parse_table(pp, "data_partner_base",
                            key_field="bid", fields=pfields)
    if not _PARTNERS:
        t = open(pp, encoding="utf-8", errors="replace").read()
        for m in re.finditer(r"\[(\d+)\]\s*=\s*\{", t):
            ent = _grab(t, m.end() - 1)
            nm = _field(ent, "name")
            if nm:
                _PARTNERS[int(m.group(1))] = {
                    "name": nm,
                    "init_star": _field(ent, "init_star"),
                    "camp_type": _field(ent, "camp_type"),
                    "bustid": _field(ent, "bustid"),
                }

    # ---- 技能 ----
    # ★ 表名是 data_get_skill（不是 data_skill）—— 实测确认
    sfields = ("id", "name", "desc", "type", "quality", "icon", "txt")
    for fn in ["skill_data.lua"] + [f"skill_data{i}.lua" for i in range(1, 7)]:
        p = os.path.join(cd, fn)
        if not os.path.exists(p):
            continue
        for tbl in ("data_get_skill", "data_skill", "data_skill_data"):
            d = parse_table(p, tbl, key_field=None, fields=sfields)
            if d:
                _SKILLS.update(d)
        # 位置数组兜底（同 item_data 的结构）
        if not _SKILLS:
            try:
                t = open(p, encoding="utf-8", errors="replace").read()
            except Exception:
                continue
            for marker in ("data_get_skill_table = {", "data_get_skill = {"):
                i = t.find(marker)
                if i < 0:
                    continue
                body = _grab(t, t.find("{", i))
                for m in re.finditer(r"\[(\d+)\]\s*=\s*\[\[", body):
                    j = body.find("]]", m.end())
                    if j < 0:
                        continue
                    d = _parse_pos_array(body[m.end():j].strip())
                    if d:
                        _SKILLS[int(m.group(1))] = d
                break

    # ---- 头像 ----
    ap = os.path.join(cd, "avatar_data.lua")
    _AVATARS = parse_table(ap, "data_avatar", key_field=None,
                           fields=("id", "name", "icon", "res_id", "head"))

    _LOADED = True
    _merge_extra_sources()
    try:
        json.dump({
            "_fingerprint": fp,
            "_generated": __import__("time").strftime("%Y-%m-%d %H:%M:%S"),
            "items": {str(k): v for k, v in _ITEMS.items()},
            "partners": {str(k): v for k, v in _PARTNERS.items()},
            "skills": {str(k): v for k, v in _SKILLS.items()},
            "avatars": {str(k): v for k, v in _AVATARS.items()},
        }, open(CACHE, "w", encoding="utf-8"), ensure_ascii=False)
    except Exception:
        pass
    return bool(_ITEMS or _PARTNERS)


# ---------------------------------------------------------------- 查询
def name_of(bid, default=None):
    """物品/资产 bid -> 中文名。"""
    load()
    it = _ITEMS.get(int(bid)) if bid is not None else None
    if it and it.get("name"):
        return it["name"]
    return default if default is not None else f"#{bid}"


def item_of(bid):
    load()
    return _ITEMS.get(int(bid)) if bid is not None else None


def partner_of(bid):
    """伙伴 bid -> 信息 dict（含 camp 名字）。"""
    load()
    p = _PARTNERS.get(int(bid)) if bid is not None else None
    if not p:
        return None
    d = dict(p)
    ct = d.get("camp_type")
    if isinstance(ct, int):
        d["camp"] = CAMP_NAME.get(ct, str(ct))
    d["star"] = d.get("init_star")
    return d


def partner_name(bid):
    p = partner_of(bid)
    return p.get("name") if p else f"#{bid}"


def skill_of(sid):
    """技能 id -> 名字。

    ★ 两级回退（`unitdata` 技能表更全：4176 条 vs 本模块 1673 条）：
        gamedata._SKILLS  →  unitdata.skill_name()
    实测 `1001101` 在本模块没有，但 `unitdata` 能给出「致命一擊」。
    """
    load()
    s = _SKILLS.get(int(sid)) if sid is not None else None
    nm = (s or {}).get("name")
    if nm:
        return nm
    # 回退到 unitdata（解密后的 skill_data1 含更多）
    try:
        import unitdata as U
        v = U.skill_name(sid)
        if v and not str(v).startswith("#"):
            return v
    except Exception:
        pass
    return f"#{sid}"


def avatar_of(aid):
    load()
    return _AVATARS.get(int(aid)) if aid is not None else None


def all_partners():
    load()
    return dict(_PARTNERS)


def all_items():
    load()
    return dict(_ITEMS)


def find(kw, limit=30):
    """按名字搜（伙伴 + 物品）。"""
    load()
    out = []
    kw = str(kw)
    for k, v in _PARTNERS.items():
        if kw in str(v.get("name") or ""):
            out.append(("伙伴", k, v.get("name"), v.get("init_star")))
    for k, v in _ITEMS.items():
        if kw in str(v.get("name") or ""):
            out.append(("物品", k, v.get("name"), v.get("quality")))
    return out[:limit]


def stats():
    load()
    return {
        "items": len(_ITEMS),
        "partners": len(_PARTNERS),
        "skills": len(_SKILLS),
        "avatars": len(_AVATARS),
        "cfg_dir": cfg_dir(),
        "cache": os.path.exists(CACHE),
    }


# ---------------------------------------------------------------- CLI
def main():
    force = "--force" in sys.argv
    ok = load(force=force)
    s = stats()
    print("=" * 74)
    print("游戏数据中文名表")
    print("=" * 74)
    print(f"  配置目录: {s['cfg_dir']}")
    print(f"  解析结果: 物品 {s['items']} / 伙伴 {s['partners']} / "
          f"技能 {s['skills']} / 头像 {s['avatars']}")
    print(f"  缓存文件: {'有' if s['cache'] else '无'}")
    if not ok:
        print("\n⚠️ 解析失败（找不到 lua 源，也没缓存）")
        return

    if "--find" in sys.argv:
        i = sys.argv.index("--find")
        kw = sys.argv[i + 1] if i + 1 < len(sys.argv) else ""
        print(f"\n搜索「{kw}」：")
        for kind, k, nm, extra in find(kw):
            print(f"  [{kind}] {k:<10} {nm}  ({extra})")
        return

    print("\n★ 样例（用于自检）")
    print("  物品：")
    for bid in (10401, 14001, 10450, 7, 3, 1, 22, 37001, 29904,
                202100100, 10403, 72001):
        print(f"    {bid:<10} -> {name_of(bid)}")
    print("  伙伴：")
    for bid in (10512, 10503, 20404, 30503, 50509, 40504, 12201):
        p = partner_of(bid) or {}
        print(f"    {bid:<10} -> {p.get('name')}  {p.get('star')}星 "
              f"camp={p.get('camp')}")
    print(f"  技能 2 -> {skill_of(2)}")


if __name__ == "__main__":
    main()
