#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★ 约会档位表 —— GUI 多选用的数据源。


> gui里面不能分支选项吗，默认两档，
> 1档单次100跑5次，1档单次200跑5次，整个多选

## 档位（从 enum_paths.py 枚举）

| 档位 | 单次 | 路径 | 关键选择 |
|---|---|---|---|
| plot 103 · 200 | 200 | 37 步 | p5选「當然」+ p29选「欣然同意」 |
| plot 104 · 200 | 200 | 15 步 | p3选「還沒有」+ p13选「道謝」 |
| plot 103 · 100 | 100 | 21 步 | p5选「偶爾休閒」+ p29选「欣然同意」 |
| plot 104 · 100 | 100 | 13 步 | p3选「還沒有」+ p13选「詢問」 |
| plot 101 · 100 | 100 | 13 步 | p1选「野餐」+ p12选「向前走」 |
| plot 102 · 100 | 100 | 22 步 | p5选「看風景」+ p8选「一起散步」+ p36选「沉默不語」 |

默认勾选**两个 200 档**（用户说「默认两档」）。

用法：
    from date_tiers import TIERS, load_tiers
    for t in TIERS: ...
"""
import json
import os
import sys

try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录，可写）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)

TIERS_FILE = os.path.join(HERE, "plot_tiers.json")

# 兜底档位表（发行包无 lua 源码时用；来自 enum_paths.py 实测）
BUILTIN_TIERS = [
    {"id": "103_200", "plot": 103, "dia": 200, "steps": 37,
     "path": list(range(1, 30)) + [33, 34, 35, 36, 37, 38, 39, 40],
     "choices": ["p5选「當然」", "p29选「欣然同意」"],
     "label": "plot 103 · 200钻档（推荐）", "default": True},
    {"id": "104_200", "plot": 104, "dia": 200, "steps": 15,
     "path": [1, 2, 3, 8, 9, 10, 11, 12, 13, 23, 24, 25, 26, 27, 28],
     "choices": ["p3选「還沒有」", "p13选「道謝」"],
     "label": "plot 104 · 200钻档（推荐）", "default": True},
    {"id": "103_100", "plot": 103, "dia": 100, "steps": 21,
     "path": [1, 2, 3, 4, 5, 22, 23, 24, 25, 26, 27, 28, 29, 33, 34, 35, 36,
              37, 38, 39, 40],
     "choices": ["p5选「偶爾休閒」", "p29选「欣然同意」"],
     "label": "plot 103 · 100钻档", "default": False},
    {"id": "104_100", "plot": 104, "dia": 100, "steps": 13,
     "path": [1, 2, 3, 8, 9, 10, 11, 12, 13, 25, 26, 27, 28],
     "choices": ["p3选「還沒有」", "p13选「詢問」"],
     "label": "plot 104 · 100钻档", "default": False},
    {"id": "101_100", "plot": 101, "dia": 100, "steps": 13,
     "path": [1, 7, 8, 9, 10, 11, 12, 35, 36, 37, 38, 39, 40],
     "choices": ["p1选「野餐」", "p12选「向前走」"],
     "label": "plot 101 · 100钻档", "default": False},
    {"id": "102_100", "plot": 102, "dia": 100, "steps": 22,
     "path": [1, 2, 3, 4, 5, 6, 7, 8, 29, 30, 31, 32, 33, 34, 35, 36, 39, 40,
              41, 42, 43, 44],
     "choices": ["p5选「看風景」", "p8选「一起散步」", "p36选「沉默不語」"],
     "label": "plot 102 · 100钻档", "default": False},
]

TIERS = BUILTIN_TIERS


def load_tiers():
    """优先用 plot_tiers.json（枚举结果），否则用内置表。"""
    global TIERS
    if not os.path.exists(TIERS_FILE):
        return BUILTIN_TIERS
    try:
        with open(TIERS_FILE, encoding="utf-8") as stream:
            d = json.load(stream)
    except Exception:
        return BUILTIN_TIERS
    out = []
    # 每个 plot 取两个档（最高 + 最低）
    for pid, tiers in d.items():
        if not tiers:
            continue
        # 最高档
        top = tiers[0]
        out.append({
            "id": f"{pid}_{top['dia']}", "plot": int(pid),
            "dia": top["dia"], "steps": len(top["path"]),
            "path": top["path"], "choices": [
                f"p{c['at']}选「{c['label']}」" for c in top.get("choices", [])],
            "label": f"plot {pid} · {top['dia']}钻档"
                     + ("（推荐）" if top["dia"] >= 200 else ""),
            "default": top["dia"] >= 200,
        })
        # 最低档（若与最高不同）
        if len(tiers) > 1:
            low = tiers[-1]
            if low["dia"] != top["dia"]:
                out.append({
                    "id": f"{pid}_{low['dia']}", "plot": int(pid),
                    "dia": low["dia"], "steps": len(low["path"]),
                    "path": low["path"], "choices": [
                        f"p{c['at']}选「{c['label']}」"
                        for c in low.get("choices", [])],
                    "label": f"plot {pid} · {low['dia']}钻档",
                    "default": False,
                })
    if not out:
        return BUILTIN_TIERS
    out.sort(key=lambda x: (-x["dia"], x["plot"]))
    # ★ 默认：按用户要求勾「一个 200 档 + 一个 100 档」
    #   （次数默认 5；节点可重复，全走 200 档则 1000 钻/天）
    for x in out:
        x["default"] = False
    if out:
        out[0]["default"] = True          # 200 档
        for x in out:
            if x["dia"] < 200:
                x["default"] = True       # 第一个 100 档
                break
    TIERS = out
    return out


if __name__ == "__main__":
    try:
        sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
    except Exception:
        pass
    ts = load_tiers()
    print(f"{len(ts)} 个档位\n")
    for t in ts:
        mk = "☑" if t["default"] else "☐"
        print(f"{mk} {t['label']:<28} 单次 {t['dia']:>3} 钻  "
              f"{t['steps']:>2} 步  {'; '.join(t['choices'])}")
        if t["steps"] <= 25:
            print(f"     {t['path']}")
