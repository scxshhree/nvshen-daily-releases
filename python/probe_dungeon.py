#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""probe_dungeon"""
import argparse
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")
except Exception:
    pass

import gamedata as G   # 物品中文名（只读调用 name_of）

# ------------------------------------------------------------------ 常量
CMD_DRAMA_DATA   = 13000   # 劇情副本數據
CMD_FAST_INFO    = 13006   # 劇情副本常規信息
CMD_HOOK_TIME    = 13017   # 累積掛機時間
CMD_HOOK_NOTIFY  = 13019   # 掛機獎勵通知（推送）
CMD_REWARD_SHOW  = 13008   # 通關獎勵顯示（已领）
CMD_BUFF         = 13011   # buff 信息
CMD_OVER_PERCENT = 13020   # 超過其他玩家百分比
CMD_REPLAY       = 13015   # 通關錄像 {dun_id}

# 只读命令白名单 —— 其余一律不发（防误触写操作）
READ_ONLY = {CMD_DRAMA_DATA, CMD_FAST_INFO, CMD_HOOK_TIME,
             CMD_REWARD_SHOW, CMD_BUFF, CMD_OVER_PERCENT}

STATUS_NAME = {0: "未开放", 1: "冷却中", 2: "可挑战", 3: "已通关"}
CHAPTER_STATUS_NAME = {0: "未全通", 1: "已全通"}

CFG_PATH = os.path.join(os.path.dirname(HERE), "src_lua", "config", "dungeon_data.lua")
if not os.path.isfile(CFG_PATH):
    CFG_PATH = r"..\src_lua\config\dungeon_data.lua"

# data_drama_dungeon_info function 里的字段顺序（Lua 1-based → 0-based 下标）
DUN_FIELDS = ["name", "mode", "chapter_id", "land_id", "id", "next_id",
              "show_items", "is_big", "hook_items", "hook_show_items",
              "hook_lev_add", "pos", "unit_id", "power", "per_hook_items",
              "talk_ids", "energy_max", "quick_show_items", "lev_limit", "floor"]


# ------------------------------------------------------------------ 配置表解析
def _brace_body(text, start):
    """从 text[start]=='{' 开始返回配对完整的 `{...}`。"""
    depth, i, n = 0, start, len(text)
    inq = None
    while i < n:
        c = text[i]
        if inq:
            if c == "\\":
                i += 2
                continue
            if c == inq:
                inq = None
        elif c in "\"'":
            inq = c
        elif c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
            if depth == 0:
                return text[start:i + 1]
        i += 1
    return text[start:]


def _split_top(s):
    """按 depth==0 的逗号切分（先剥最外层花括号 —— 否则切不开）。"""
    s = s.strip()
    if s.startswith("{"):
        s = s[1:]
    if s.endswith("}"):
        s = s[:-1]
    out, buf, depth, inq, i, n = [], [], 0, None, 0, len(s)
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
            out.append("".join(buf).strip())
            buf = []
        else:
            buf.append(c)
        i += 1
    if buf:
        out.append("".join(buf).strip())
    return out


def _val(tok):
    """把 Lua 字面量 token 转 Python（数字 / 字符串 / 嵌套表）。"""
    tok = tok.strip()
    if not tok:
        return None
    if tok[0] in "\"'" and tok[-1] == tok[0]:
        return tok[1:-1].replace("\\n", "\n")
    if tok.startswith("{") and tok.endswith("}"):
        items = []
        for part in _split_top(tok):
            if not part:
                continue
            if "=" in part and not part.lstrip().startswith("{"):
                k, _, v = part.partition("=")
                items.append((k.strip(), _val(v)))
            else:
                items.append(_val(part))
        return items
    try:
        return int(tok)
    except ValueError:
        pass
    try:
        return float(tok)
    except ValueError:
        return tok


def _top_level_blocks(body):
    """遍历 `{ ... }` 内**只属于第一层**的 `[key] = { ... }` 条目。

    ★ 必须做深度感知：`data_drama_info` 是 `[1]={ [1]={...}, [2]={...} }`
      这种嵌套结构，直接 finditer 会把里层的 `[1]` 当成外层 mode，
      导致凭空造出上千个假章节。
    返回 [(key, body_text), ...]。
    """
    out = []
    i, n = 0, len(body)
    depth = 0
    inq = None
    while i < n:
        c = body[i]
        if inq:
            if c == "\\":
                i += 2
                continue
            if c == inq:
                inq = None
            i += 1
            continue
        if c in "\"'":
            inq = c
            i += 1
            continue
        if c == "{":
            depth += 1
            i += 1
            continue
        if c == "}":
            depth -= 1
            i += 1
            continue
        # 只在 depth==1（即 body 自身的直接内容）找 [key] =
        if c == "[" and depth == 1:
            m = re.match(r"\[(\d+)\]\s*=\s*\{", body[i:])
            if m:
                key = int(m.group(1))
                start = i + m.end() - 1        # 指向 '{'
                blk = _brace_body(body, start)
                out.append((key, blk))
                i = start + len(blk)
                continue
        i += 1
    return out


def parse_dungeon_cfg(path=None):
    """解析 dungeon_data.lua → {chapters, dungeons, const, rewards}。"""
    path = path or CFG_PATH
    with open(path, "r", encoding="utf-8", errors="replace") as f:
        txt = f.read()

    out = {"path": path, "chapters": {}, "dungeons": {}, "const": {}, "rewards": []}

    # --- ① data_drama_info：mode → chapter_id → [dun_id, ...]（权威关卡清单）
    m = re.search(r"Config\.DungeonData\.data_drama_info\s*=\s*\{", txt)
    if m:
        body = _brace_body(txt, m.end() - 1)
        for mode, mbody in _top_level_blocks(body):
            out["chapters"].setdefault(mode, {})
            for ch, cbody in _top_level_blocks(mbody):
                lst = []
                for e in re.finditer(r"\{id\s*=\s*(\d+)\s*,\s*is_big\s*=\s*(\d+)\}",
                                     cbody):
                    lst.append({"dun_id": int(e.group(1)),
                                "is_big": int(e.group(2))})
                if lst:
                    lst.sort(key=lambda x: x["dun_id"])
                    out["chapters"][mode][ch] = lst

    # --- ② data_drama_dungeon_info_table：dun_id → [[位置数组]]（关卡数值）
    m = re.search(r"Config\.DungeonData\.data_drama_dungeon_info_table\s*=\s*\{", txt)
    if m:
        body = _brace_body(txt, m.end() - 1)
        for e in re.finditer(r"\[(\d+)\]\s*=\s*\[\[(.*?)\]\]", body, re.S):
            dun_id = int(e.group(1))
            parts = _split_top(e.group(2))
            if len(parts) < len(DUN_FIELDS):
                continue
            d = {"dun_id": dun_id}
            for idx, fname in enumerate(DUN_FIELDS):
                d[fname] = _val(parts[idx])
            out["dungeons"][dun_id] = d

    # --- ③ data_drama_const：key → {val, desc}（val 可能含嵌套表，深度感知取体）
    m = re.search(r"Config\.DungeonData\.data_drama_const\s*=\s*\{", txt)
    if m:
        body = _brace_body(txt, m.end() - 1)
        for e in re.finditer(r"\[\"(\w+)\"\]\s*=\s*\{", body):
            key = e.group(1)
            inner = _brace_body(body, e.end() - 1)
            vm = re.search(r"\bval\s*=\s*(.+?)\s*,\s*desc\s*=", inner, re.S)
            dm = re.search(r"\bdesc\s*=\s*\"((?:[^\"\\]|\\.)*)\"", inner)
            out["const"][key] = {
                "val": _val(vm.group(1)) if vm else None,
                "desc": dm.group(1) if dm else "",
            }

    # --- ④ data_drama_reward：通关奖励（limit_id 要求关卡 + items）
    m = re.search(r"Config\.DungeonData\.data_drama_reward\s*=\s*\{", txt)
    if m:
        body = _brace_body(txt, m.end() - 1)
        for e in re.finditer(r"\{id\s*=\s*(\d+)\s*,\s*limit_id\s*=\s*(\d+)\s*,"
                             r"\s*partner_bid\s*=\s*(\d+)\s*,\s*icon\s*=\s*(\d+)\s*,"
                             r"\s*items\s*=\s*(\{.*?\})\s*,", body, re.S):
            out["rewards"].append({
                "id": int(e.group(1)),
                "limit_id": int(e.group(2)),
                "partner_bid": int(e.group(3)),
                "icon": int(e.group(4)),
                "items": _val(e.group(5)),
            })
    return out


# ------------------------------------------------------------------ 掉落物品中文名
def _item_name(bid):
    """gamedata.name_of → 中文名；返回 '#数字' 表示未解析。"""
    try:
        return G.name_of(bid)
    except Exception:
        return f"#{bid}"


def _fmt_items(pairs, sep=", "):
    """[[bid, num], ...] → '中文名 xN（bid）'。"""
    if not pairs:
        return ""
    parts = []
    for p in pairs:
        if isinstance(p, (list, tuple)) and len(p) >= 2:
            bid, num = p[0], p[1]
        else:
            continue
        nm = _item_name(bid)
        parts.append(f"{nm}×{num}({bid})")
    return sep.join(parts)


# ------------------------------------------------------------------ 数据组装
def _mode_of(data):
    return data.get("mode") or 1


def _find_chapter(data, chapter_id, mode=None):
    mode = mode if mode is not None else _mode_of(data)
    for ml in data.get("mode_list") or []:
        if mode is not None and ml.get("mode") != mode:
            continue
        for ch in ml.get("chapter_list") or []:
            if ch.get("chapter_id") == chapter_id:
                return ml.get("mode"), ch
    return mode, None


def chapters(r, cfg=None, with_live=True):
    """13000 → 章节列表 + 每章关卡数 + 进度。

    返回 dict：
      mode          当前难度
      chapter_id    当前章节
      dun_id        当前关卡
      max_dun_id    已通关最高关卡
      chapters[]    {mode, chapter_id, status, status_name, total, passed,
                     dun_count_live, progress, is_current, first_dun, last_dun}
    """
    cfg = cfg or parse_dungeon_cfg()
    data = r.send(CMD_DRAMA_DATA, {}) if with_live else None
    if not data:
        return None
    return _chapters_assemble(data, cfg)


def chapter_detail(r, chapter_id, mode=None, cfg=None, data=None, with_live=True):
    """某章的关卡列表（状态 / 星级 / 掉落 / 推荐战力）。

    星级：剧情副本无星级字段（13000 dun_list 只有 dun_id/status/cool_time/auto_num），
          status==3 即已通关；`is_big` 标记 Boss 关。
    掉落：配置表 `show_items`（常规掉落）。
    推荐战力：配置表 `power`。
    """
    cfg = cfg or parse_dungeon_cfg()
    if data is None and with_live:
        data = r.send(CMD_DRAMA_DATA, {})
    if not data:
        return None

    mode_used, ch = _find_chapter(data, chapter_id, mode)
    cfg_list = (cfg["chapters"].get(mode_used) or {}).get(chapter_id) or []

    # 实测状态：dun_id → {status, cool_time, auto_num}
    live = {}
    if ch:
        for d in ch.get("dun_list") or []:
            live[d.get("dun_id")] = d

    rows = []
    ids = [x["dun_id"] for x in cfg_list] or sorted(live.keys())
    for dun_id in ids:
        c = cfg["dungeons"].get(dun_id) or {}
        lv = live.get(dun_id) or {}
        st = lv.get("status")
        rows.append({
            "dun_id": dun_id,
            "name": c.get("name") or f"#{dun_id}",
            "is_big": int(c.get("is_big") or 0),
            "power": c.get("power"),                       # 推荐战力
            "lev_limit": c.get("lev_limit"),
            "unit_id": c.get("unit_id"),
            "floor": c.get("floor"),
            "status": st,
            "status_name": STATUS_NAME.get(st, "未下发" if st is None else "?"),
            "cool_time": lv.get("cool_time"),
            "auto_num": lv.get("auto_num"),
            "drop": _fmt_items(c.get("show_items")),        # 常规掉落（中文名）
            "drop_boss": _fmt_items(c.get("hook_show_items")) if int(c.get("is_big") or 0) else "",
            "energy_max": c.get("energy_max"),
        })

    total = len(rows)
    passed = sum(1 for x in rows if x["status"] == 3)
    return {
        "mode": mode_used,
        "chapter_id": chapter_id,
        "chapter_status": (ch or {}).get("status"),
        "chapter_status_name": CHAPTER_STATUS_NAME.get((ch or {}).get("status"), "未下发"),
        "total": total,
        "passed": passed,
        "progress": f"{passed}/{total}",
        "dungeons": rows,
    }


def fast_combat_info(r, cfg=None):
    """13006 → 快速作战剩余次数 + 连战设置。"""
    cfg = cfg or parse_dungeon_cfg()
    d = r.send(CMD_FAST_INFO, {})
    if not d:
        return None
    free = d.get("fast_combat_free_num") or 0
    left = d.get("fast_combat_num") or 0
    mx = d.get("fast_combat_max") or 0
    return {
        "raw": d,
        "fast_combat_num": left,          # 剩余快速作战次数
        "fast_combat_max": mx,            # 上限
        "fast_combat_free_num": free,     # 其中免费次数
        "is_holiday": d.get("is_holiday"),
        "fast_combat_add_time": d.get("fast_combat_add_time"),   # 永久加成（分钟）
        "fast_combat_w_num": d.get("fast_combat_w_num"),
        "fast_combat_p_num": d.get("fast_combat_p_num"),
        "auto_num": d.get("auto_num"),
        "auto_num_max": d.get("auto_num_max"),
        "is_auto_combat": d.get("is_auto_combat"),
        "per_run_minutes": (cfg["const"].get("quick_swap_reward") or {}).get("val"),
        "free_times_cfg": (cfg["const"].get("quick_swap_free_times") or {}).get("val"),
        "summary": f"快速作战 {left}/{mx}（免费 {free}）",
    }


def afk_info(r, cfg=None, live=True):
    """13017 → 挂机累积时间 + 待领奖励（含中文名）。"""
    cfg = cfg or parse_dungeon_cfg()
    d = r.send(CMD_HOOK_TIME, {}) if live else None
    if not d:
        return None
    cap = (cfg["const"].get("profit_time_max") or {}).get("val") or 43200
    secs = d.get("hook_time") or 0
    items = []
    for it in d.get("list") or []:
        bid = it.get("bid")
        items.append({
            "bid": bid,
            "num": it.get("num"),
            "name": _item_name(bid),
        })
    return {
        "raw": d,
        "hook_time": secs,
        "hook_time_hms": f"{secs // 3600}h{secs % 3600 // 60}m{secs % 60}s",
        "cap_seconds": cap,
        "cap_reached": secs >= cap,
        "percent": round(100.0 * secs / cap, 1) if cap else None,
        "items": items,
        "items_text": _fmt_items([[i["bid"], i["num"]] for i in items]),
    }


def rewards_info(r, cfg=None):
    """13008 → 通关奖励：已领 id 列表 + 配置表全量（含中文名）。"""
    cfg = cfg or parse_dungeon_cfg()
    d = r.send(CMD_REWARD_SHOW, {})
    if not d:
        return None
    got = {x.get("id") for x in (d.get("list") or [])}
    rows = []
    for rw in cfg["rewards"]:
        rows.append({
            "id": rw["id"],
            "limit_id": rw["limit_id"],
            "claimed": rw["id"] in got,
            "items": _fmt_items(rw["items"]),
        })
    return {"claimed_ids": sorted(x for x in got if x is not None),
            "claimed_count": len(got), "total": len(rows), "rewards": rows}


# ------------------------------------------------------------------ 打印
def _hr(t=""):
    print("\n" + "=" * 78)
    if t:
        print(t)
        print("=" * 78)


def print_cfg_samples(cfg):
    """★ 打印前 3 条样例证明配置表解析正确。"""
    _hr("配置表解析样例（证明正确）")
    print(f"文件: {cfg['path']}")
    print(f"章节数: {sum(len(v) for v in cfg['chapters'].values())}  "
          f"关卡数: {len(cfg['dungeons'])}  "
          f"const: {len(cfg['const'])}  通关奖励: {len(cfg['rewards'])}")

    print("\n[表1 data_drama_info] 前 3 章（mode=1）:")
    for ch in sorted(cfg["chapters"].get(1, {}))[:3]:
        lst = cfg["chapters"][1][ch]
        boss = [x["dun_id"] for x in lst if x["is_big"]]
        print(f"  第{ch}章: {len(lst)} 关  {lst[0]['dun_id']}..{lst[-1]['dun_id']}  "
              f"Boss关({len(boss)}): {boss[:6]}{'...' if len(boss) > 6 else ''}")

    print("\n[表2 data_drama_dungeon_info_table] 前 3 关:")
    for dun_id in sorted(cfg["dungeons"])[:3]:
        d = cfg["dungeons"][dun_id]
        print(f"  {dun_id}  name={d['name']!r} mode={d['mode']} ch={d['chapter_id']} "
              f"land={d['land_id']} next={d['next_id']} is_big={d['is_big']} "
              f"power={d['power']} lev_limit={d['lev_limit']} pos={d['pos']}")
        print(f"         show_items={_fmt_items(d['show_items'])}")

    print("\n[表3 data_drama_const] 前 3 条:")
    for k in list(cfg["const"])[:3]:
        v = cfg["const"][k]
        print(f"  {k} = {v['val']}   # {v['desc']}")

    print("\n[表4 data_drama_reward] 前 3 条:")
    for rw in cfg["rewards"][:3]:
        print(f"  id={rw['id']} limit_id={rw['limit_id']} items={_fmt_items(rw['items'])}")


def print_chapters(ch, cfg=None):
    _hr(f"章节概览（13000）—— mode={ch['mode']}  当前 {ch['chapter_id']} 章 "
        f"关卡 {ch['dun_id']}  已通关最高 {ch['max_dun_id']}")
    print(f"{'章':>4} {'状态':<8} {'进度':>9} {'关卡数':>6} {'实测下发':>8} "
          f"{'首关':>8} {'末关':>8}  当前")
    print("-" * 78)
    for c in ch["chapters"]:
        print(f"{c['chapter_id']:>4} {c['status_name']:<8} {c['progress']:>9} "
              f"{c['total']:>6} {c['dun_count_live']:>8} "
              f"{str(c['first_dun']):>8} {str(c['last_dun']):>8}  "
              f"{'←' if c['is_current'] else ''}")
    tot = sum(c["total"] for c in ch["chapters"])
    pas = sum(c["passed"] for c in ch["chapters"])
    print("-" * 78)
    print(f"合计: {len(ch['chapters'])} 章 / {tot} 关，已通 {pas} 关 "
          f"({round(100.0 * pas / tot, 1) if tot else 0}%)")
    cfg_ch = sum(len(v) for v in (cfg or {}).get("chapters", {}).values())
    cfg_dun = len((cfg or {}).get("dungeons", {}))
    if cfg_ch and cfg_ch != len(ch["chapters"]):
        print(f"注: 服务端只下发**已开启**章节；配置表共 {cfg_ch} 章 / {cfg_dun} 关"
              f"（未开启 {cfg_ch - len(ch['chapters'])} 章）")


def print_chapter_detail(det, limit=None):
    _hr(f"第 {det['chapter_id']} 章详情（mode={det['mode']}，"
        f"{det['progress']}，{det['chapter_status_name']}）")
    rows = det["dungeons"] if limit is None else det["dungeons"][:limit]
    for d in rows:
        boss = " [BOSS]" if d["is_big"] else ""
        print(f"  {d['name']:<7} id={d['dun_id']:<8} {d['status_name']:<7} "
              f"战力={d['power']:<9} 等级限={d['lev_limit']}{boss}")
        if d["drop"]:
            print(f"          掉落: {d['drop']}")


def print_fast(f):
    _hr("快速作战信息（13006）")
    print(f"  {f['summary']}")
    print(f"  上限={f['fast_combat_max']} 剩余={f['fast_combat_num']} "
          f"免费={f['fast_combat_free_num']} 节日={f['is_holiday']}")
    print(f"  永久加成={f['fast_combat_add_time']}分钟  连战 {f['auto_num']}/{f['auto_num_max']} "
          f"自动={f['is_auto_combat']}")
    print(f"  每次收益={f['per_run_minutes']}分钟（配置 quick_swap_reward）")
    print(f"  raw: {json.dumps(f['raw'], ensure_ascii=False)}")


def print_afk(a):
    _hr("挂机信息（13017）")
    print(f"  累积挂机: {a['hook_time']} 秒 = {a['hook_time_hms']}")
    print(f"  收益上限: {a['cap_seconds']} 秒（profit_time_max）  进度 "
          f"{a['percent']}%{'  ★已满' if a['cap_reached'] else ''}")
    print(f"  待领奖励（{len(a['items'])} 项）:")
    for it in a["items"]:
        print(f"    {it['name']:<14} ×{it['num']:<10} (bid={it['bid']})")
    print(f"  raw: {json.dumps(a['raw'], ensure_ascii=False)}")


def print_rewards(rw):
    _hr("通关奖励（13008）")
    print(f"  已领 {rw['claimed_count']}/{rw['total']}")
    for x in rw["rewards"]:
        if not x["claimed"]:
            print(f"    [未领] id={x['id']} 需通关 {x['limit_id']}  {x['items']}")


# ------------------------------------------------------------------ 自检
def self_test():
    """离线验证配置表解析（不登录）。"""
    cfg = parse_dungeon_cfg()
    print_cfg_samples(cfg)
    _hr("自检结论")
    ok = True
    ch1 = cfg["chapters"].get(1, {}).get(1, [])
    print(f"  第1章关卡数 = {len(ch1)}（期望 40）-> {'OK' if len(ch1) == 40 else 'FAIL'}")
    ok &= len(ch1) == 40
    d = cfg["dungeons"].get(10010)
    print(f"  10010 配置 = {json.dumps(d, ensure_ascii=False)[:200]}")
    print(f"  10010.power = {d and d.get('power')} -> "
          f"{'OK' if d and d.get('power') else 'FAIL'}")
    ok &= bool(d and d.get("power"))
    print(f"  profit_time_max = {(cfg['const'].get('profit_time_max') or {}).get('val')}")
    print(f"  通关奖励条数 = {len(cfg['rewards'])}（期望 72）")
    ok &= len(cfg["rewards"]) == 72
    print(f"\n  自检: {'✅ 通过' if ok else '❌ 失败'}")
    return ok


# ------------------------------------------------------------------ 主流程
def main():
    ap = argparse.ArgumentParser(description="剧情副本 / 关卡浏览（只读）")
    ap.add_argument("--ch", type=int, default=None, help="章节详情（如 --ch 1）")
    ap.add_argument("--mode", type=int, default=None, help="难度 mode（默认服务端返回）")
    ap.add_argument("--afk", action="store_true", help="只看挂机信息（13017）")
    ap.add_argument("--fast", action="store_true", help="只看快速作战（13006）")
    ap.add_argument("--rewards", action="store_true", help="通关奖励（13008）")
    ap.add_argument("--limit", type=int, default=None, help="章节详情打印条数上限")
    ap.add_argument("--acc", default="demo_user")
    ap.add_argument("--pwd", default="demo_user")
    ap.add_argument("--channel", default="gjx")
    ap.add_argument("--self-test", action="store_true", help="只跑配置表解析，不登录")
    args = ap.parse_args()

    if args.self_test:
        sys.exit(0 if self_test() else 1)

    cfg = parse_dungeon_cfg()
    print_cfg_samples(cfg)

    from offline_login3 import OfflineLogin
    from get_100 import R

    ol = OfflineLogin(args.acc, args.pwd, log=print, channel=args.channel)
    roles = ol.fetch_roles()
    if not roles:
        print("❌ 无角色")
        sys.exit(1)
    role = max(roles, key=lambda x: x.get("lev") or 0)
    print(f"\n角色: {role.get('name')} lev={role.get('lev')} srv={role.get('srv_id')}")
    bot = ol.connect(role)
    r = R(bot, log=print)

    try:
        # 一次性拉 13000，后面复用（省协议往返）
        data = r.send(CMD_DRAMA_DATA, {})

        if args.afk:
            a = afk_info(r, cfg)
            print_afk(a) if a else print("❌ 13017 无回包")
            return

        if args.fast:
            f = fast_combat_info(r, cfg)
            print_fast(f) if f else print("❌ 13006 无回包")
            return

        if args.rewards:
            rw = rewards_info(r, cfg)
            print_rewards(rw) if rw else print("❌ 13008 无回包")
            return

        if args.ch is not None:
            det = chapter_detail(r, args.ch, mode=args.mode, cfg=cfg, data=data)
            if not det:
                print("❌ 13000 无回包")
                return
            print_chapter_detail(det, limit=args.limit)
            return

        # 默认：章节概览 + 快速作战 + 挂机（复用已取到的 13000 回包，不重复发包）
        ch = None
        if data:
            ch = _chapters_assemble(data, cfg)
            print_chapters(ch, cfg)
        else:
            print("❌ 13000 无回包")

        f = fast_combat_info(r, cfg)
        if f:
            print_fast(f)
        a = afk_info(r, cfg)
        if a:
            print_afk(a)

        # 章节详情样例：前 2 章 + 当前章
        sample_chs = []
        if ch:
            cur = [c["chapter_id"] for c in ch["chapters"] if c["is_current"]]
            sample_chs = sorted(set([1, 2] + cur))
        for cid in sample_chs:
            det = chapter_detail(r, cid, mode=ch["mode"] if ch else None, cfg=cfg, data=data)
            if det:
                print_chapter_detail(det, limit=5)
    finally:
        try:
            bot.close()
        except Exception:
            pass


def _chapters_assemble(data, cfg):
    mode = data.get("mode") or 1
    out = {
        "mode": mode,
        "chapter_id": data.get("chapter_id"),
        "dun_id": data.get("dun_id"),
        "status": data.get("status"),
        "status_name": STATUS_NAME.get(data.get("status"), "?"),
        "max_dun_id": data.get("max_dun_id"),
        "is_first": data.get("is_first"),
        "cool_time": data.get("cool_time"),
        "auto_num": data.get("auto_num"),
        "auto_num_max": data.get("auto_num_max"),
        "chapters": [],
    }
    for ml in data.get("mode_list") or []:
        m = ml.get("mode")
        for ch in ml.get("chapter_list") or []:
            cid = ch.get("chapter_id")
            dun_list = ch.get("dun_list") or []
            passed = sum(1 for d in dun_list if d.get("status") == 3)
            cfg_list = (cfg["chapters"].get(m) or {}).get(cid) or []
            total = len(cfg_list) if cfg_list else len(dun_list)
            out["chapters"].append({
                "mode": m,
                "chapter_id": cid,
                "status": ch.get("status"),
                "status_name": CHAPTER_STATUS_NAME.get(ch.get("status"), "?"),
                "total": total,
                "dun_count_live": len(dun_list),
                "passed": passed,
                "progress": f"{passed}/{total}",
                "is_current": (m == data.get("mode") and cid == data.get("chapter_id")),
                "first_dun": cfg_list[0]["dun_id"] if cfg_list else (min((d.get("dun_id") for d in dun_list), default=None)),
                "last_dun": cfg_list[-1]["dun_id"] if cfg_list else (max((d.get("dun_id") for d in dun_list), default=None)),
            })
    out["chapters"].sort(key=lambda x: (x["mode"], x["chapter_id"]))
    return out


if __name__ == "__main__":
    main()
