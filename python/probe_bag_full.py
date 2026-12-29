#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""probe_bag_full"""
from __future__ import annotations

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

LAB = os.path.dirname(HERE)                                   # ..
CFG_DIR = os.path.join(LAB, "src_lua", "config")
CACHE = os.path.join(HERE, "bag_itemdb_cache.json")

CDN_BASE = "http://cdn.ybwk.xyz/ns/update/update_android_demo/assets/src/config/"
CDN_FILES = ["item_data1", "item_data3", "item_data6", "item_data9",
             "item_data11", "item_data12"]

# 默认账号（任务指定）
ACCOUNTS = []

# ---------------------------------------------------------------- 命令表
CMD_BAG = {
    10500: ("道具背包", 1),      # BackPackConst.Bag_Code.BACKPACK
    10501: ("装备背包", 3),      # EQUIPS
    10502: ("家园背包", 4),      # HOME
    10503: ("宠物背包", 5),      # PETBACKPACK
}
CMD_EQUIP_RATE = 10528

# 只读白名单：绝不包含 10515 / 10516 / 10520（使用/删除物品）
SAFE_CMDS = tuple(CMD_BAG) + (CMD_EQUIP_RATE,)

# ---------------------------------------------------------------- 分类表
# BackPackConst.item_tab_type（客户端页签）
# 本地 src_lua 版：0,1,2,3,4,5,6,7,8,98,99
# ★ CDN 最新版（_bagdev_cdn/backpack_const_dec.luac 实测）多出 FISH = 10；
#   同版 backpack_window 里该页签标题是 TI18N("星神")（常量名虽叫 FISH，UI 叫「星神」）。
#   页签标题按最新客户端 backpack_window 的 TI18N 原文：
#     裝備/道具/碎片/芯片/僚機/戰體/寶石/星神
TAB_NAME = {
    0: "其他", 1: "装备", 2: "道具", 3: "碎片", 4: "芯片",
    5: "战体", 6: "僚机", 7: "阎浮宝树", 8: "宝石", 10: "星神",
    98: "宠物食物", 99: "宠物道具",
}
# Config.ItemData.data_item_type（细分类型）
# 本地 src_lua 版无 211；★ CDN 最新版 `[211.0] = "星神"`（实测背包里 600001-600115 就是它）
TYPE_NAME = {
    0: "普通", 1: "武器", 2: "手套", 3: "衣服", 4: "头盔", 7: "资产", 9: "材料",
    10: "神器", 11: "星命1", 12: "星命2", 13: "星命3", 14: "星命4",
    15: "宝石", 16: "双属性宝石", 17: "宝石碎片", 18: "宝石4",
    19: "魂灵", 20: "魄灵", 21: "意灵", 22: "念灵",
    23: "神装耳环", 24: "神装戒指", 25: "神装项链", 26: "神装手镯",
    27: "周卡", 28: "皮肤", 29: "英魂", 30: "家具",
    31: "宠物道具", 32: "宠物食物", 33: "宠物特产", 34: "宠物明信片", 35: "宠物日记",
    36: "精灵", 37: "精灵蛋", 38: "孵化道具",
    100: "礼包", 101: "自选礼包", 102: "英雄碎片",
    200: "好感度道具", 201: "好感度次数道具", 202: "视频解锁道具", 203: "阎浮果实碎片",
    211: "星神",
    300: "代金券", 500: "活动道具",
}
QUALITY_NAME = {0: "白", 1: "绿", 2: "蓝", 3: "紫", 4: "橙", 5: "红"}


# ================================================================
# 一、物品名数据库
# ================================================================
class _LuaLit:
    """极简 Lua 字面量解析器（数字 / 字符串 / 表 / 布尔 / nil）。

    只用于 `item_data*.lua` 里 `{bid, "名字", ...}` 这种数据表，
    不是通用 Lua 解析器。
    """

    def __init__(self, s: str):
        self.s = s
        self.i = 0

    def _ws(self):
        while self.i < len(self.s) and self.s[self.i] in " \t\r\n":
            self.i += 1

    def parse(self):
        self._ws()
        v = self._value()
        self._ws()
        return v

    def _value(self):
        self._ws()
        if self.i >= len(self.s):
            raise ValueError("eof")
        c = self.s[self.i]
        if c == "{":
            return self._table()
        if c in "\"'":
            return self._string()
        if self.s.startswith("true", self.i):
            self.i += 4
            return True
        if self.s.startswith("false", self.i):
            self.i += 5
            return False
        if self.s.startswith("nil", self.i):
            self.i += 3
            return None
        return self._number()

    def _string(self):
        q = self.s[self.i]
        self.i += 1
        out = []
        while self.i < len(self.s):
            c = self.s[self.i]
            if c == "\\":
                n = self.s[self.i + 1]
                if n == "n":
                    out.append("\n")
                elif n == "t":
                    out.append("\t")
                elif n == "r":
                    out.append("\r")
                elif n == '"':
                    out.append('"')
                elif n == "'":
                    out.append("'")
                elif n == "\\":
                    out.append("\\")
                elif n.isdigit():
                    j = self.i + 1
                    k = j
                    while k < len(self.s) and self.s[k].isdigit() and k - j < 3:
                        k += 1
                    out.append(chr(int(self.s[j:k])))
                    self.i = k - 2
                else:
                    out.append(n)
                self.i += 2
                continue
            if c == q:
                self.i += 1
                return "".join(out)
            out.append(c)
            self.i += 1
        return "".join(out)

    def _number(self):
        j = self.i
        if j < len(self.s) and self.s[j] in "+-":
            j += 1
        while j < len(self.s) and (self.s[j].isdigit() or self.s[j] in ".xXabcdefABCDEF"):
            j += 1
        raw = self.s[self.i:j] or "0"
        self.i = max(j, self.i + 1)
        try:
            return int(raw, 0)
        except ValueError:
            try:
                return float(raw)
            except ValueError:
                return 0

    def _table(self):
        self.i += 1                                   # 吃掉 '{'
        arr, mp = [], {}
        while True:
            self._ws()
            if self.i >= len(self.s):
                raise ValueError("unterminated table")
            if self.s[self.i] == "}":
                self.i += 1
                break
            if self.s[self.i] == "[":
                self.i += 1
                k = self._value()
                self._ws()
                if self.i < len(self.s) and self.s[self.i] == "]":
                    self.i += 1
                self._ws()
                if self.i < len(self.s) and self.s[self.i] == "=":
                    self.i += 1
                mp[k] = self._value()
            else:
                m = re.match(r"[A-Za-z_]\w*\s*=", self.s[self.i:])
                if m:
                    name = m.group(0)[:-1].strip()
                    self.i += len(m.group(0))
                    mp[name] = self._value()
                else:
                    arr.append(self._value())
            self._ws()
            if self.i < len(self.s) and self.s[self.i] in ",;":
                self.i += 1
                continue
            self._ws()
            if self.i < len(self.s) and self.s[self.i] == "}":
                self.i += 1
                break
        return {"__arr": arr, "__map": mp}


def _field_order(text: str):
    """从 `data_unit = function(key) ... base[N] / slot1[N] ... end` 提取字段顺序。"""
    m = re.search(r"data_unit\s*=\s*function\s*\(\s*\w+\s*\)(.*?)\n\s*end", text, re.S)
    if not m:
        m = re.search(r"data_unit\s*\(\s*\w+\s*\)(.*?)\nend", text, re.S)
    if not m:
        return {}
    pairs = re.findall(r"(\w+)\s*=\s*\w+\[(\d+)\]", m.group(1))
    return {int(i): f for f, i in pairs}


def _rec_from_arr(arr, order, bid):
    rec = {"bid": bid}
    for idx, fname in order.items():
        rec[fname] = arr[idx - 1] if idx - 1 < len(arr) else None
    return rec


def _unlua(v):
    """把 _LuaLit 的 {__arr,__map} 递归还原成普通 Python 值。"""
    if isinstance(v, dict) and "__arr" in v:
        if v["__map"]:
            out = {k: _unlua(x) for k, x in v["__map"].items()}
            if v["__arr"]:
                out["_arr"] = [_unlua(x) for x in v["__arr"]]
            return out
        return [_unlua(x) for x in v["__arr"]]
    return v


def _parse_local_items():
    """解析 src_lua/config/item_data*.lua（APK 反编译版）。"""
    out = {}
    for n in range(1, 13):
        p = os.path.join(CFG_DIR, "item_data%d.lua" % n)
        if not os.path.exists(p):
            continue
        txt = open(p, encoding="utf-8", errors="replace").read()
        order = _field_order(txt)
        if not order:
            continue
        m = re.search(r"data_unit_table\s*=\s*\{", txt)
        if not m:
            continue
        body = txt[m.end():]
        for line in body.split("\n"):
            mm = re.match(r"\s*\[(\d+)\]\s*=\s*\[\[(.*?)\]\]\s*,?\s*$", line)
            if not mm:
                continue
            bid = int(mm.group(1))
            if bid in out:
                continue
            try:
                t = _LuaLit(mm.group(2)).parse()
            except Exception:
                continue
            arr = t["__arr"] if isinstance(t, dict) else t
            out[bid] = _rec_from_arr(arr, order, bid)
    return out


def _raw_tables_from_luac(buf: bytes):
    """从 LuaJIT 原始字节码里直接扫出 `{<int>, "..."}` 表源串。

    .luac 把数据表的源码以 UTF-8 明文存在常量段里，无需反编译。
    """
    out = {}
    pat = re.compile(rb"\{(\d{1,10}),\s*\"")
    i, n = 0, len(buf)
    while True:
        m = pat.search(buf, i)
        if not m:
            break
        bid = int(m.group(1))
        j, depth, k, instr, esc = m.start(), 0, m.start(), False, False
        while k < n:
            c = buf[k:k + 1]
            if instr:
                if esc:
                    esc = False
                elif c == b"\\":
                    esc = True
                elif c == b'"':
                    instr = False
            else:
                if c == b'"':
                    instr = True
                elif c == b"{":
                    depth += 1
                elif c == b"}":
                    depth -= 1
                    if depth == 0:
                        k += 1
                        break
            k += 1
        if depth == 0 and k > j:
            if bid not in out:
                out[bid] = buf[j:k].decode("utf-8", "replace")
            i = k
        else:
            i = m.end()
    return out


def _parse_cdn_items(timeout=25):
    """从 CDN 最新 item_data*.luac 提取（补齐 APK 里没有的新物品）。"""
    import urllib.request
    out = {}
    # 字段顺序沿用同名本地文件（表结构一致，已核对 item_data1）
    local_orders = {}
    for n in (1, 3, 6, 9, 11, 12):
        p = os.path.join(CFG_DIR, "item_data%d.lua" % n)
        if os.path.exists(p):
            local_orders[n] = _field_order(
                open(p, encoding="utf-8", errors="replace").read())
    for name in CDN_FILES:
        n = int(name.replace("item_data", ""))
        try:
            req = urllib.request.Request(CDN_BASE + name + ".luac", headers={
                "User-Agent": "Dalvik/2.1.0 (Linux; U; Android 12)"})
            buf = urllib.request.urlopen(req, timeout=timeout).read()
        except Exception:
            continue
        order = local_orders.get(n) or {}
        for bid, src in _raw_tables_from_luac(buf).items():
            if bid in out:
                continue
            try:
                t = _LuaLit(src).parse()
            except Exception:
                continue
            arr = t["__arr"] if isinstance(t, dict) else t
            out[bid] = _rec_from_arr(arr, order, bid)
    return out


def _load_meta():
    """读 item_data.lua 的权威类型表（type/sub_type/品质中文名）。

    ★ 本地 `src_lua` 是 APK 反编译版，**比线上旧**：
      实测 CDN 的 item_data.luac 多出 `[211] = "星神"`，
      backpack_const 多出 `FISH = 10`。二者已写进上面的常量表；
      这里再用本地表做一次合并（本地有而常量表没有的键会被补上）。
    """
    p = os.path.join(CFG_DIR, "item_data.lua")
    meta = {"type": dict(TYPE_NAME), "tab": dict(TAB_NAME), "quality": dict(QUALITY_NAME)}
    if not os.path.exists(p):
        return meta
    txt = open(p, encoding="utf-8", errors="replace").read()

    def grab(tbl):
        m = re.search(r"Config\.ItemData\.%s\s*=\s*\{(.*?)\n\}" % tbl, txt, re.S)
        if not m:
            return {}
        d = {}
        for mm in re.finditer(r"\[(\d+)\]\s*=\s*\"([^\"]*)\"", m.group(1)):
            d[int(mm.group(1))] = mm.group(2)
        return d

    for k, v in (grab("data_item_type") or {}).items():
        meta["type"].setdefault(k, v)
    meta["effect"] = grab("data_item_effect_type")
    m = re.search(r"Config\.ItemData\.data_assets_id2label\s*=\s*\{(.*?)\n\}", txt, re.S)
    if m:
        meta["assets"] = {int(a): b for a, b in
                          re.findall(r"\[(\d+)\]\s*=\s*'([^']*)'", m.group(1))}
    return meta


class ItemDB:
    """物品配置库：bid -> {name, type, sub_type, quality, desc, type_desc, ...}"""

    def __init__(self, rebuild=False, use_cdn=True, log=print):
        self.log = log
        self.meta = _load_meta()
        self.items = {}
        self.source = {}
        self._gamedata = None
        try:
            import gamedata as _gd            # 主 agent 若已生成则优先用
            _gd.load()
            ok = False
            try:
                ok = (_gd.stats() or {}).get("items", 0) > 0
            except Exception:
                ok = _gd.item_of(10401) is not None and _gd.name_of(10401) != "#10401"
            if ok:
                self._gamedata = _gd
                log("  [物品名] 检测到可用的 gamedata.py，名字优先走它")
            else:
                log("  [物品名] gamedata.py 存在但物品表为空（items=0），改用内置解析")
        except Exception:
            pass

        if not rebuild and os.path.exists(CACHE):
            try:
                blob = json.load(open(CACHE, encoding="utf-8"))
                self.items = {int(k): v for k, v in blob["items"].items()}
                self.source = blob.get("source", {})
                log("  [物品名] 缓存命中 %d 条（%s）" % (len(self.items), CACHE))
                return
            except Exception as e:
                log("  [物品名] 缓存损坏，重建：%s" % e)

        local = _parse_local_items()
        log("  [物品名] 本地 item_data*.lua 解析 %d 条" % len(local))
        self.items.update(local)
        for b in local:
            self.source[b] = "local"
        if use_cdn:
            cdn = _parse_cdn_items()
            new = {b: v for b, v in cdn.items() if b not in self.items}
            for b, v in cdn.items():
                if b not in self.items:
                    self.items[b] = v
                    self.source[b] = "cdn"
            log("  [物品名] CDN 最新配置 +%d 条（补本地缺失）" % len(new))
        try:
            json.dump({"items": {str(k): v for k, v in self.items.items()},
                       "source": {str(k): v for k, v in self.source.items()}},
                      open(CACHE, "w", encoding="utf-8"), ensure_ascii=False)
            log("  [物品名] 缓存已写 %s" % CACHE)
        except Exception as e:
            log("  [物品名] 写缓存失败：%s" % e)

    # ---------------- 查询 ----------------
    def get(self, bid):
        return self.items.get(int(bid))

    def name(self, bid):
        """bid -> 中文名。

        ★ 实测坑（2026-10-12）：`gamedata.py` 存在但 `stats()['items']==0`
        （它的物品表解析失败），`name_of()` 会返回 `"#10401"` 这种占位串。
        占位串是 truthy，直接采信会把所有名字变成 `#bid`。
        故这里显式识别 `#数字` / 空串为「未解析」，回退到本模块自己的表。
        """
        bid = int(bid)
        if self._gamedata is not None:
            try:
                n = self._gamedata.name_of(bid)
                if n and not re.fullmatch(r"#\d+", str(n).strip()):
                    return n
            except Exception:
                pass
        c = self.items.get(bid)
        return (c or {}).get("name") or ("[未收录 bid=%d]" % bid)

    def type_name(self, cfg):
        if not cfg:
            return "未知"
        t = cfg.get("type")
        return self.meta["type"].get(t, "类型%s" % t)

    def tab_name(self, cfg):
        if not cfg:
            return "未知"
        s = cfg.get("sub_type")
        return self.meta["tab"].get(s, "页签%s" % s)


# ================================================================
# 二、分类
# ================================================================
def categorize(items, db=None):
    """给每条 item 打上 cat（大类）/ tab（客户端页签）/ type_name（细分）/ quality_name。

    分类优先级（全部来自源码权威表，不靠猜）：
      1. 背包来源（10503 宠物背包 → 宠物）
      2. sub_type  → 客户端页签
      3. type      → 细分类型（材料/礼包/宝石碎片/好感度…）
      4. 名字含「碎片」兜底
    """
    for it in items:
        cfg = it.get("cfg")
        t = cfg.get("type") if cfg else None
        s = cfg.get("sub_type") if cfg else None
        name = it.get("name") or ""
        bag = it.get("bag") or ""

        # --- tab（客户端页签） ---
        it["tab"] = (db.meta["tab"].get(s, "页签%s" % s) if cfg else "未知")
        it["type_name"] = (db.meta["type"].get(t, "类型%s" % t) if cfg else "未知")
        it["quality_name"] = (db.meta["quality"].get(cfg.get("quality"), "")
                              if cfg else "")
        it["type_desc"] = (cfg or {}).get("type_desc") or ""

        # --- cat（用户可读大类） ---
        # 判定顺序有讲究：先「明确属于某系统」的，再「按名字/页签兜底」的。
        if t == 211:
            cat = "星神"
        elif s == 10:
            cat = "星神"
        elif t in (31, 32, 33, 34, 35) or s in (98, 99) or "宠物" in bag:
            cat = "宠物"
        elif s == 6 or t in (36, 37, 38):
            cat = "僚机"
        elif s == 1 or t in (1, 2, 3, 4):
            cat = "装备"
        elif s == 5 or t in (23, 24, 25, 26):
            cat = "神装"
        elif s == 8 or t in (15, 16, 17, 18):
            cat = "宝石"
        elif s == 3 or t in (102, 203) or "碎片" in name:
            cat = "碎片"
        elif s == 4 or t == 10:
            cat = "芯片"
        elif s == 7:
            cat = "阎浮宝树"
        elif t == 9:
            cat = "材料"
        elif t in (100, 101):
            cat = "礼包"
        elif t == 30:
            cat = "家具"
        elif t == 28:
            cat = "皮肤"
        elif t in (200, 201, 202):
            cat = "好感度道具"
        elif t == 500:
            cat = "活动道具"
        elif t == 7:
            cat = "资产"
        elif t == 29:
            cat = "英魂"
        elif t == 27:
            cat = "周卡"
        elif t == 300:
            cat = "代金券"
        elif cfg is None:
            cat = "未知(无配置)"
        else:
            cat = "道具"
        it["cat"] = cat
        # subcat：配置表自带的中文小类（比 type 数字更细，且是官方叫法）
        it["subcat"] = (cfg.get("type_desc") or "").strip() if cfg else ""
    return items


# ================================================================
# 三、拉取
# ================================================================
def fetch_all(r, log=print):
    """拉 10500/10501/10502/10503 全部背包，返回扁平 item 列表。

    每个元素：
      {cmd, bag, bag_code, volume, open_times,
       id, bid, quantity, pos, bind, expire_type, expire_time,
       score, all_score, main_attr, attr, extra_attr, extra,
       gemstones, holy_eqm_attr, raw}
    """
    out = []
    stats = []
    for cmd, (bag, bag_code) in CMD_BAG.items():
        try:
            d = r.send(cmd, {}, secs=8)
        except Exception as e:
            log("  [%s %s] 发送异常 %s" % (cmd, bag, type(e).__name__))
            stats.append((cmd, bag, None, 0))
            continue
        if not d:
            log("  [%s %s] 无回包" % (cmd, bag))
            stats.append((cmd, bag, None, 0))
            continue
        lst = d.get("item_list") or []
        stats.append((cmd, bag, d.get("volume"), len(lst)))
        for it in lst:
            rec = dict(it)
            rec["cmd"] = cmd
            rec["bag"] = bag
            rec["bag_code"] = bag_code
            rec["volume"] = d.get("volume")
            rec["open_times"] = d.get("open_times")
            rec["bid"] = int(it.get("base_id") or 0)
            rec["raw"] = it
            out.append(rec)
        log("  [%s %-6s] volume=%s open_times=%s item_list=%d"
            % (cmd, bag, d.get("volume"), d.get("open_times"), len(lst)))
    out.sort(key=lambda x: (x["cmd"], -(x.get("quantity") or 0)))
    return out, stats


def fetch_equip_rate(r):
    """10528 裝備產出效率（附带信息，失败不影响主流程）。"""
    try:
        d = r.send(CMD_EQUIP_RATE, {}, secs=6)
        return d or None
    except Exception:
        return None


# ================================================================
# 四、补名字
# ================================================================
def enrich(items, db=None):
    """给每条 item 补中文名 / 分类 / 配置详情。原地修改并返回。"""
    if db is None:
        db = ItemDB(log=lambda *a: None)
    for it in items:
        cfg = db.get(it["bid"])
        it["cfg"] = cfg
        it["name"] = db.name(it["bid"])
        it["known"] = cfg is not None
        if cfg:
            it["quality"] = cfg.get("quality")
            it["desc"] = cfg.get("desc") or ""
            it["use_desc"] = cfg.get("use_desc") or ""
            it["icon"] = cfg.get("icon")
            it["use_type"] = cfg.get("use_type")
            it["overlap"] = cfg.get("overlap")
        else:
            it["quality"] = None
            it["desc"] = ""
            it["use_desc"] = ""
            it["icon"] = None
    return categorize(items, db)


# ================================================================
# 五、统计
# ================================================================
def summary(items, top=8):
    """统计：每类多少种、总共多少件。"""
    by_cat, by_bag, by_tab, by_sub = {}, {}, {}, {}
    for it in items:
        q = int(it.get("quantity") or 0)
        for key, store in (("cat", by_cat), ("bag", by_bag),
                           ("tab", by_tab), ("subcat", by_sub)):
            name = it.get(key) or "未知"
            d = store.setdefault(name, {"kinds": 0, "count": 0})
            d["kinds"] += 1
            d["count"] += q
    res = {
        "total_kinds": len(items),
        "total_count": sum(int(i.get("quantity") or 0) for i in items),
        "unknown_kinds": sum(1 for i in items if not i.get("known")),
        "by_cat": dict(sorted(by_cat.items(), key=lambda kv: -kv[1]["count"])),
        "by_bag": dict(sorted(by_bag.items(), key=lambda kv: -kv[1]["count"])),
        "by_tab": dict(sorted(by_tab.items(), key=lambda kv: -kv[1]["count"])),
        "by_subcat": dict(sorted(by_sub.items(), key=lambda kv: -kv[1]["count"])),
        "top": sorted(items, key=lambda x: -(x.get("quantity") or 0))[:top],
    }
    return res


# ================================================================
# 六、搜索
# ================================================================
def search(items, kw):
    """按名字（子串）/ 配置 ID / 实例 ID 搜索。"""
    kw = str(kw).strip()
    if not kw:
        return []
    hit = []
    for it in items:
        if (kw in (it.get("name") or "")
                or kw == str(it.get("bid"))
                or kw == str(it.get("id"))
                or kw in (it.get("cat") or "")
                or kw in (it.get("tab") or "")
                or kw in (it.get("subcat") or "")
                or kw in (it.get("type_name") or "")
                or kw in (it.get("type_desc") or "")):
            hit.append(it)
    return hit


# ================================================================
# 七、打印
# ================================================================
def _fmt(it):
    return ("  bid=%-10s id=%-6s %-16s x%-7s %-7s %-9s %-11s %s"
            % (it.get("bid"), it.get("id"), (it.get("name") or "")[:16],
               it.get("quantity"), it.get("cat"), it.get("tab"),
               (it.get("subcat") or "")[:11],
               ("q%s" % it.get("quality") if it.get("quality") is not None else "")))


def print_samples(items, n=20, title="样例"):
    print("\n" + "=" * 104)
    print("%s（%d 条）" % (title, min(n, len(items))))
    print("=" * 104)
    print("  %-11s %-7s %-16s %-8s %-7s %-9s %-11s %s"
          % ("bid", "实例id", "中文名", "数量", "分类", "页签", "小类", "品质"))
    print("  " + "-" * 100)
    for it in items[:n]:
        print(_fmt(it))


def print_summary(res, items, db):
    print("\n" + "=" * 100)
    print("分类统计")
    print("=" * 100)
    print("  共 %d 种，%d 件；未识别配置 %d 种"
          % (res["total_kinds"], res["total_count"], res["unknown_kinds"]))
    print("\n  【按大类】")
    for cat, d in res["by_cat"].items():
        print("    %-12s %4d 种 / %8d 件" % (cat, d["kinds"], d["count"]))
    print("\n  【按背包来源】")
    for bag, d in res["by_bag"].items():
        print("    %-12s %4d 种 / %8d 件" % (bag, d["kinds"], d["count"]))
    print("\n  【按客户端页签 sub_type】")
    for tab, d in res["by_tab"].items():
        print("    %-12s %4d 种 / %8d 件" % (tab, d["kinds"], d["count"]))
    if res.get("by_subcat"):
        print("\n  【按配置表小类 type_desc】（前 15）")
        for sc, d in list(res["by_subcat"].items())[:15]:
            print("    %-14s %4d 种 / %8d 件" % (sc, d["kinds"], d["count"]))
    print("\n  【数量最多】")
    for it in res["top"]:
        print(_fmt(it))


# ================================================================
# 八、CLI
# ================================================================
def _connect(log=print):
    from offline_login3 import OfflineLogin
    from get_100 import R
    for acc, pw in ACCOUNTS:
        log("\n[登录] %s ..." % acc)
        try:
            ol = OfflineLogin(acc, pw, log=log)
            roles = ol.fetch_roles()
        except Exception as e:
            log("  失败 %s: %s" % (type(e).__name__, e))
            time.sleep(2)
            continue
        if not roles:
            log("  无角色（可能被占用），换下一个账号")
            continue
        top = max(roles, key=lambda x: x.get("lev") or 0)
        bot = ol.connect(top)
        if not bot:
            log("  进服失败，换下一个账号")
            continue
        log("  ✅ %s lev=%s rid=%s srv=%s"
            % (top.get("name"), top.get("lev"), top.get("rid"), top.get("srv_id")))
        return bot, R(bot, log=log), acc
    return None, None, None


def main():
    ap = argparse.ArgumentParser(description="完整背包系统（只读）")
    ap.add_argument("--search", help="按名字/ID/分类搜索")
    ap.add_argument("--cat", help="只看某大类（如 装备/道具/碎片/宝石/宠物/材料）")
    ap.add_argument("--top", type=int, help="数量最多的 N 个")
    ap.add_argument("--samples", type=int, default=20, help="样例条数（默认 20）")
    ap.add_argument("--json", help="把完整结果写到 JSON")
    ap.add_argument("--rebuild", action="store_true", help="强制重建物品名缓存")
    ap.add_argument("--no-cdn", action="store_true", help="不联网补 CDN 新物品")
    ap.add_argument("--offline", help="不登录，直接用已有 JSON 结果渲染")
    a = ap.parse_args()

    print("=" * 100)
    print("完整背包系统 —— 10500/10501/10502/10503（只读，不调用 10515/10516/10520）")
    print("=" * 100)

    if a.offline:
        blob = json.load(open(a.offline, encoding="utf-8"))
        items = blob["items"]
        meta = blob.get("meta") or {}
        db = ItemDB(rebuild=False, use_cdn=not a.no_cdn)
        for it in items:
            it["cfg"] = db.get(it["bid"])
        categorize(items, db)
    else:
        print("\n[1/4] 加载物品配置表")
        db = ItemDB(rebuild=a.rebuild, use_cdn=not a.no_cdn)
        print("      物品名库 %d 条（本地 %d / CDN 补 %d）"
              % (len(db.items),
                 sum(1 for v in db.source.values() if v == "local"),
                 sum(1 for v in db.source.values() if v == "cdn")))

        print("\n[2/4] 登录")
        bot, r, acc = _connect()
        if not r:
            print("\n❌ 两个账号都登录失败（可能 SDK 限流，等 30s 再试）")
            return 2
        role = getattr(bot, "role", {}) or {}
        meta = {"account": acc, "channel": "gjx",
                "role_name": role.get("name"), "role_lev": role.get("lev"),
                "rid": role.get("rid"), "srv_id": role.get("srv_id"),
                "ts": time.strftime("%Y-%m-%d %H:%M:%S")}
        print("\n[3/4] 拉背包")
        items, stats = fetch_all(r, log=print)
        meta["cmds"] = [{"cmd": c, "bag": b, "volume": v, "n": n}
                        for c, b, v, n in stats]
        rate = fetch_equip_rate(r)
        if rate:
            meta["equip_rate_10528"] = rate
            print("  [10528 装备产出效率] %s" % json.dumps(rate, ensure_ascii=False))
        print("\n[4/4] 补名字 + 分类")
        enrich(items, db)
        try:
            bot.close()
        except Exception:
            pass

    res = summary(items)
    print_summary(res, items, db)

    if a.cat:
        sub = [i for i in items if a.cat in (i.get("cat") or "")
               or a.cat in (i.get("tab") or "")
               or a.cat in (i.get("subcat") or "")
               or a.cat in (i.get("type_name") or "")
               or a.cat in (i.get("type_desc") or "")]
        print_samples(sub, a.samples, "分类「%s」" % a.cat)
    elif a.search:
        hit = search(items, a.search)
        print_samples(hit, a.samples, "搜索「%s」" % a.search)
    elif a.top:
        sub = sorted(items, key=lambda x: -(x.get("quantity") or 0))[:a.top]
        print_samples(sub, a.top, "数量最多 %d 个" % a.top)
    else:
        # 默认：每个背包各打印样例，保证 >= 20 条
        print_samples(items, max(a.samples, 20), "全量样例")

    if a.json:
        json.dump({"meta": meta, "items": items, "summary": res},
                  open(a.json, "w", encoding="utf-8"),
                  ensure_ascii=False, default=str)
        print("\n已写 %s" % a.json)

    print("\n当前:背包 / 结果:%d 种 %d 件 / 下一步:%s"
          % (res["total_kinds"], res["total_count"],
             "按需 --cat / --search / --top 过滤"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
