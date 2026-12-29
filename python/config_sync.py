#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★★ 客户端配置自动同步 —— 每次游戏更新后自动捕获最新内容。

## 用户诉求（原话）

> 「那你能做到每次更新都让框架自动捕获更新一波吗」
> 「我之前想要你写的就是这种框架，自动更新适配的」

## 设计

游戏更新会改这些**配置表**（`src_lua/config/*.lua`），框架每次启动时：

```
① 算源文件指纹（大小+行数+关键行 hash）
② 比对上次快照（config_snapshot.json）
③ 有变化 ⇒ 自动重抽「权威名字表」+ 报警告 + 写更新日志
④ 无变化 ⇒ 静默（不打扰）
```

## 抽什么（权威 C 端名字的来源）

| 来源 | 抽什么 | 用途 |
|---|---|---|
| `dailyplay_data.lua` | `data_exerciseactivity`（8 个试炼之门玩法名）| 任务名 |
| `dungeon_stone_data.lua` | `data_type_open`（6 种副本名）| 日常副本子名 |
| `source_data.lua` | `evt_dun_stone` 那 5 条（产出名）| 交叉校验 |
| `city_data.lua` | `data_base`（主城建筑名）| 入口名 |
| `item_data*.lua` | 物品名（按 id 查）| 奖励名 |

## 用法

```python
import config_sync as CS
rep = CS.check()          # 启动时调一次
if rep["changed"]:
    print(rep["report"])  # 有变化才看
CS.names()                # 拿名字表（自动用最新的）
```

CLI：
```
python config_sync.py --check     # 检查有无更新
python config_sync.py --snapshot  # 重建快照
python config_sync.py --names     # 列出权威名字
python config_sync.py --watch     # 每次游戏更新后跑（配合 --check）
```
"""
import hashlib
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

# ★ 游戏配置目录（相对 bot/ 的上层）
CFG_DIR = os.path.join(os.path.dirname(HERE), "src_lua", "config")
SNAP = os.path.join(HERE, "config_snapshot.json")
NAMES_OUT = os.path.join(HERE, "config_names.json")

# ★ 要跟踪的关键配置表（游戏更新会改这些）
WATCHED = [
    "dailyplay_data.lua",       # 试炼之门 8 玩法名 ← 最重要
    "dungeon_stone_data.lua",   # 日常副本 6 种名
    "source_data.lua",          # 产出表（交叉校验）
    "city_data.lua",            # 主城建筑
    "esecsice_const.lua",       # 试炼之门常量
    # ★★★ 活动配置（用户要求「活动配置之类的也要自动更新」）
    "holiday_quest_data.lua",       # 活动任务
    "holiday_convert_data.lua",     # 活动兑换
    "holiday_secret_treasure_data.lua",   # 活动秘宝
    "action_data.lua",              # 活动主表
    "welfare_data.lua",             # 福利/活动页签
    # ★★★ 盛典/元宵冒險任务表（264 条钻石任务的来源）
    "holiday_lanterm_adventure_data.lua",
    "holiday_return_data.lua",       # 回歸特權
    "holiday_theme_pool_data.lua",   # 主题卡池
]

# ★ 活动相关的**源码**（在 game/ 下，不在 config/ 下）
WATCHED_GAME = [
    "action/action_constants.lua",   # panel_type → 视图类（映射表来源）
    "action/action_controller.lua",  # 活动通用链协议注册
]


def _sha(text):
    return hashlib.sha256(text.encode("utf-8", "replace")).hexdigest()[:16]


def fingerprint(path):
    """★ 源文件指纹（大小 + 行数 + 内容 hash）。"""
    try:
        t = open(path, encoding="utf-8", errors="replace").read()
    except Exception:
        return None
    return {"size": len(t), "lines": t.count("\n"),
            "sha": _sha(t)}


def _game_dir():
    """★ `src_lua/game/`（活动源码在这）。"""
    return os.path.join(os.path.dirname(HERE), "src_lua", "game")


# ================================================================
# 抽取器（从 Lua 里抽权威名字）
# ================================================================
def _lua_table(text, key):
    """从 Lua 文本里抠出 `key = { ... }` 这一段（括号配平）。"""
    i = text.find(key)
    if i < 0:
        return ""
    j = text.find("{", i)
    if j < 0:
        return ""
    depth = 0
    for k in range(j, min(len(text), j + 200000)):
        c = text[k]
        if c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
            if depth == 0:
                return text[j:k + 1]
    return text[j:j + 20000]



def _iter_lua_entries(seg):
    """★ 括号配平扫描 `[id] = { ... }`（能正确处理嵌套 {{}}）。

    比正则可靠：`activate={{'lev',15}}` 这种嵌套不会提前收住。

    Yields:
        `(id:int, body:str)` —— body 是 `{` 和 `}` **之间**的内容
    """
    i = 0
    n = len(seg)
    while i < n:
        m = re.compile(r"\[(\d+)\]\s*=\s*\{").search(seg, i)
        if not m:
            return
        eid = int(m.group(1))
        j = m.end() - 1          # 指向 `{`
        depth = 0
        k = j
        while k < n:
            c = seg[k]
            if c == "{":
                depth += 1
            elif c == "}":
                depth -= 1
                if depth == 0:
                    break
            k += 1
        yield eid, seg[j + 1:k]
        i = k + 1


def extract_exercise_names(cfg_dir=None):
    """★ 试炼之门 8 个玩法名（`dailyplay_data.data_exerciseactivity`）。"""
    cfg_dir = cfg_dir or CFG_DIR
    p = os.path.join(cfg_dir, "dailyplay_data.lua")
    try:
        t = open(p, encoding="utf-8", errors="replace").read()
    except Exception:
        return {}
    seg = _lua_table(t, "data_exerciseactivity =")
    out = {}
    for eid, body in _iter_lua_entries(seg):
        nm = re.search(r'name\s*=\s*"([^"]+)"', body)
        lev = re.search(r"'lev'\s*,\s*(\d+)", body)
        desc = re.search(r'desc\s*=\s*"([^"]*)"', body)
        if nm:
            out[eid] = {"name": nm.group(1),
                        "lev": int(lev.group(1)) if lev else 0,
                        "desc": desc.group(1) if desc else ""}
    return out


def extract_dungeon_types(cfg_dir=None):
    """★ 日常副本 6 种（`dungeon_stone_data.data_type_open`）。"""
    cfg_dir = cfg_dir or CFG_DIR
    p = os.path.join(cfg_dir, "dungeon_stone_data.lua")
    try:
        t = open(p, encoding="utf-8", errors="replace").read()
    except Exception:
        return {}
    seg = _lua_table(t, "data_type_open =")
    out = {}
    # ★ 用括号配平扫描器（`activate={{'lev',15}}` 有嵌套，正则不可靠）
    for tid, body in _iter_lua_entries(seg):
        nm = re.search(r'name\s*=\s*"([^"]+)"', body)
        lev = re.search(r"'lev'\s*,\s*(\d+)", body)
        if nm:
            out[tid] = {"name": nm.group(1),
                        "lev": int(lev.group(1)) if lev else 0}
    return out


def extract_city_base(cfg_dir=None):
    """★ 主城建筑名（`city_data.data_base`）。"""
    cfg_dir = cfg_dir or CFG_DIR
    p = os.path.join(cfg_dir, "city_data.lua")
    try:
        t = open(p, encoding="utf-8", errors="replace").read()
    except Exception:
        return {}
    seg = _lua_table(t, "data_base =")
    out = {}
    for cid, body in _iter_lua_entries(seg):
        nm = re.search(r'name\s*=\s*"([^"]+)"', body)
        if nm:
            out[cid] = nm.group(1)
    return out


def extract_source_names(cfg_dir=None):
    """★ 产出表里 `evt_dun_stone` 的名字（交叉校验用）。"""
    cfg_dir = cfg_dir or CFG_DIR
    p = os.path.join(cfg_dir, "source_data.lua")
    try:
        t = open(p, encoding="utf-8", errors="replace").read()
    except Exception:
        return {}
    out = {}
    for line in t.splitlines():
        if "evt_dun_stone" not in line:
            continue
        m = re.match(r'\s*\[(\d+)\]\s*=\s*\{.*?name\s*=\s*"([^"]+)"', line)
        lev = re.search(r"'lev'\s*,\s*(\d+)", line)
        if m:
            out[int(m.group(1))] = {"name": m.group(2),
                                    "lev": int(lev.group(1)) if lev else 0}
    return out


# ================================================================
# 快照 & 比对
# ================================================================
def make_snapshot(cfg_dir=None):
    """★ 重建快照（指纹 + 抽出来的名字）。"""
    cfg_dir = cfg_dir or CFG_DIR
    snap = {"_note": "游戏配置快照 —— 每次更新跑 --check 比对",
            "_cfg_dir": cfg_dir, "files": {}, "names": {}}
    for fn in WATCHED:
        p = os.path.join(cfg_dir, fn)
        fp = fingerprint(p)
        if fp:
            snap["files"][fn] = fp
    # ★ 活动源码（game/ 下）
    gd = _game_dir()
    for fn in WATCHED_GAME:
        p = os.path.join(gd, fn.replace("/", os.sep))
        fp = fingerprint(p)
        if fp:
            snap["files"]["game/" + fn] = fp
    snap["names"] = {
        "exercise": extract_exercise_names(cfg_dir),
        "dungeon_types": extract_dungeon_types(cfg_dir),
        "city_base": extract_city_base(cfg_dir),
        "source_dun_stone": extract_source_names(cfg_dir),
    }
    return snap


def load_snapshot():
    try:
        return json.load(open(SNAP, encoding="utf-8"))
    except Exception:
        return None


def save_snapshot(snap):
    json.dump(snap, open(SNAP, "w", encoding="utf-8"),
              ensure_ascii=False, indent=1)


def check(cfg_dir=None, verbose=True):
    """★★★ 检查游戏配置有没有更新（每次启动调一次）。

    Returns:
        `{"changed": bool, "report": str, "diff": {...}, "snap": {...}}`
    """
    cfg_dir = cfg_dir or CFG_DIR
    old = load_snapshot()
    new = make_snapshot(cfg_dir)
    if old is None or not (old.get("files") or old.get("names")):
        save_snapshot(new)
        json.dump(new.get("names") or {},
                  open(NAMES_OUT, "w", encoding="utf-8"),
                  ensure_ascii=False, indent=1)
        _msg = "★ 首次运行：已建立配置快照（下次起可检测更新）"
        if verbose:
            print(_msg)
        return {"changed": False, "report": _msg,
                "diff": {"first_run": True}, "snap": new}

    diff = {"files": [], "names": {}}
    # ① 文件指纹变了？
    for fn, fp in (new.get("files") or {}).items():
        ofp = (old.get("files") or {}).get(fn)
        if ofp != fp:
            diff["files"].append({
                "file": fn,
                "old": ofp, "new": fp,
                "delta_lines": (fp or {}).get("lines", 0)
                - (ofp or {}).get("lines", 0) if ofp else None,
            })
    # ② 抽出来的名字变了？（更精确）
    #   ★ JSON 存过之后键会变字符串 ⇒ 两边键都归一成 str 再比
    for section, table in (new.get("names") or {}).items():
        ot = (old.get("names") or {}).get(section) or {}
        table = {str(k): v for k, v in (table or {}).items()}
        ot = {str(k): v for k, v in (ot or {}).items()}
        ch = []
        for k, v in table.items():
            ov = ot.get(k)
            if ov is None:
                ch.append({"id": k, "change": "新增", "new": v})
            elif isinstance(v, dict) and ov != v:
                if ov.get("name") != v.get("name"):
                    ch.append({"id": k, "change": "改名",
                               "old": ov.get("name"), "new": v.get("name")})
                elif ov.get("lev") != v.get("lev"):
                    ch.append({"id": k, "change": "等级门",
                               "old": ov.get("lev"), "new": v.get("lev")})
        for k in ot:
            if k not in table:
                ch.append({"id": k, "change": "删除", "old": ot[k]})
        if ch:
            diff["names"][section] = ch

    changed = bool(diff["files"] or diff["names"])
    lines = []
    if changed:
        lines.append("★★★ 检测到游戏配置更新！")
        if diff["files"]:
            lines.append("  ① 文件变化:")
            for f in diff["files"]:
                d = f.get("delta_lines")
                dt = f"（行数 {d:+d}）" if isinstance(d, int) else ""
                lines.append(f"     {f['file']}  {dt}")
        if diff["names"]:
            lines.append("  ② 名字/等级变化（★ 这些要更新到代码里）:")
            for sec, chs in diff["names"].items():
                lines.append(f"     [{sec}]")
                for c in chs[:20]:
                    if c["change"] == "改名":
                        lines.append(f"       id={c['id']}  "
                                     f"{c['old']} → **{c['new']}**")
                    elif c["change"] == "新增":
                        nm = (c['new'] or {}).get('name') \
                            if isinstance(c['new'], dict) else c['new']
                        lines.append(f"       id={c['id']}  新增: {nm}")
                    elif c["change"] == "删除":
                        nm = (c['old'] or {}).get('name') \
                            if isinstance(c['old'], dict) else c['old']
                        lines.append(f"       id={c['id']}  删除: {nm}")
                    elif c["change"] == "等级门":
                        lines.append(f"       id={c['id']}  等级门 "
                                     f"{c['old']} → {c['new']}")
        # ★★★ 活动映射表要不要重建？（用户要求「活动配置自动更新」）
        _act_changed = any(
            (f.get("file") or "").startswith("game/action/")
            for f in diff.get("files") or [])
        if _act_changed:
            lines.append("  ③ ★ 活动源码变了 ⇒ 建议重建面板映射表:")
            lines.append("     `python activity_hub.py --map` 或 "
                         "`config_sync.accept()` 会自动重建")
        lines.append("  ⇒ 跑 `python config_sync.py --snapshot` 接受更新")
    else:
        lines.append("配置无变化（静默）")

    report = "\n".join(lines)
    if verbose:
        print(report)
    return {"changed": changed, "report": report,
            "diff": diff, "snap": new}


def accept(cfg_dir=None):
    """★ 接受更新（重建快照 + 导出名字表 + 重建活动映射）。"""
    snap = make_snapshot(cfg_dir)
    save_snapshot(snap)
    json.dump(snap.get("names") or {}, open(NAMES_OUT, "w", encoding="utf-8"),
              ensure_ascii=False, indent=1)
    print("★ 已接受更新：config_snapshot.json + config_names.json 已刷新")
    # ★★★ 活动源码变了 ⇒ 顺手重建面板映射表（用户要求）
    try:
        import activity_hub as AH
        if hasattr(AH, "refresh_map"):
            m = AH.refresh_map()
            n = len((m or {}).get("panel_types") or {})
            print(f"★ 活动面板映射表已重建（{n} 个 panel_type）")
    except Exception as e:
        print(f"（活动映射重建跳过：{type(e).__name__}: {e}）")
    return snap


def names():
    """★ 拿权威名字表（优先用导出的，没有就现抽）。"""
    try:
        return json.load(open(NAMES_OUT, encoding="utf-8"))
    except Exception:
        return make_snapshot().get("names") or {}


def exercise_names():
    """★ 试炼之门 8 个玩法名 {id: name}。"""
    d = (names() or {}).get("exercise") or {}
    return {int(k): (v.get("name") if isinstance(v, dict) else v)
            for k, v in d.items()}


def dungeon_type_names():
    """★ 日常副本 6 种名 {type: name}。"""
    d = (names() or {}).get("dungeon_types") or {}
    return {int(k): (v.get("name") if isinstance(v, dict) else v)
            for k, v in d.items()}


# ================================================================
def main():
    args = sys.argv[1:]
    if "--snapshot" in args or "--accept" in args:
        accept()
    elif "--names" in args:
        nm = names()
        print("★ 试炼之门（dailyplay_data.data_exerciseactivity）:")
        for k, v in sorted((nm.get("exercise") or {}).items(),
                           key=lambda x: int(x[0])):
            vv = v if isinstance(v, dict) else {"name": v}
            print(f"    [{k}] {vv.get('name')}  （{vv.get('lev')} 级）"
                  f"  {vv.get('desc') or ''}")
        print()
        print("★ 日常副本 6 种（dungeon_stone_data.data_type_open）:")
        for k, v in sorted((nm.get("dungeon_types") or {}).items(),
                           key=lambda x: int(x[0])):
            vv = v if isinstance(v, dict) else {"name": v}
            print(f"    type={k}  {vv.get('name')}  （{vv.get('lev')} 级）")
        print()
        print("★ 产出表交叉校验（source_data evt_dun_stone）:")
        for k, v in sorted((nm.get("source_dun_stone") or {}).items()):
            vv = v if isinstance(v, dict) else {"name": v}
            print(f"    [{k}] {vv.get('name')}  （{vv.get('lev')} 级）")
    elif "--watch" in args or "--check" in args:
        r = check()
        sys.exit(0 if not r["changed"] else 2)
    else:
        print(__doc__)


if __name__ == "__main__":
    main()
