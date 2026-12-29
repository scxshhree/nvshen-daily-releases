#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★ 分包验证器 —— 逐包做 4 项真实检查，输出实测证据。

1. 文件清单差异（证明「真的拆开了」）
2. 关键 import（用户指定的循环）
3. 包内 `nvshen_gui.py --exe-selfcheck`（真实运行，不是只 import）
4. 大文件策略核对（每个大文件进了哪些包）
"""
import hashlib
import json
import os
import subprocess
import sys

sys.stdout.reconfigure(encoding="utf-8")

SUB = os.path.join("dist", "_分包")
FULL = os.path.join("dist", "女神转生脱机日常")
BIG = ["unitdata_cache.json", "codex_cache.json", "bag_itemdb_cache.json",
       "gamedata_cache.json", "systems_probe.json", "bag_full_result.json"]


def walk(pkg):
    """只统计**交付文件** —— 排除运行/验证产生的 logs/ 与 __pycache__。

    否则多跑几次验证，logs/exe_selfcheck.txt 会让体积一直变大，
    体积对比就不准了。
    """
    out = {}
    for root, dirs, files in os.walk(pkg):
        dirs[:] = [d for d in dirs if d not in ("logs", "__pycache__")]
        for fn in files:
            p = os.path.join(root, fn)
            rel = os.path.relpath(p, pkg).replace("\\", "/")
            out[rel] = os.path.getsize(p)
    return out


def main():
    pkgs = sorted(d for d in os.listdir(SUB)
                  if os.path.isdir(os.path.join(SUB, d)))
    info = {}
    for k in pkgs:
        p = os.path.join(SUB, k)
        f = walk(p)
        info[k] = f
        print(f"{k:<14} {len(f):>3} 文件  {sum(f.values()):>12,} B")

    # ---- ① 清单差异 ----
    print("\n" + "=" * 74)
    print("① 各包文件清单是否**真的不同**（逐包 vs 00_核心）")
    print("=" * 74)
    base = set(info[pkgs[0]])
    for k in pkgs:
        s = set(info[k])
        print(f"  {k:<14} 独有 {len(s - base):>2} 个，"
              f"缺 {len(base - s):>2} 个"
              f"{'  ← 与核心完全一致（未拆分！）' if s == base else ''}")

    # ---- ② 关键 import ----
    print("\n" + "=" * 74)
    print("② 关键 import（包内执行 import nvshen_gui, task_runner, task_feature）")
    print("=" * 74)
    for k in pkgs:
        p = os.path.abspath(os.path.join(SUB, k))
        r = subprocess.run(
            [sys.executable, "-X", "utf8", "-c",
             "import nvshen_gui, task_runner, task_feature; "
             "print('import OK; 任务', len(task_runner.build_tasks()))"],
            cwd=p, capture_output=True, text=True,
            encoding="utf-8", errors="replace", timeout=180)
        out = (r.stdout or "").strip() or (r.stderr or "").strip()[-200:]
        print(f"  {k:<14} rc={r.returncode}  {out}")

    # ---- ③ 真实运行自检 ----
    print("\n" + "=" * 74)
    print("③ 包内真实运行：python nvshen_gui.py --exe-selfcheck")
    print("=" * 74)
    for k in pkgs:
        p = os.path.abspath(os.path.join(SUB, k))
        rep = os.path.join(p, "logs", "exe_selfcheck.txt")
        try:
            if os.path.exists(rep):
                os.remove(rep)
        except Exception:
            pass
        r = subprocess.run(
            [sys.executable, "-X", "utf8", "nvshen_gui.py", "--exe-selfcheck"],
            cwd=p, capture_output=True, text=True,
            encoding="utf-8", errors="replace", timeout=300)
        txt = ""
        if os.path.exists(rep):
            txt = open(rep, encoding="utf-8").read()
        if not txt:
            txt = (r.stdout or "") + (r.stderr or "")
        verdict = "SELFCHECK PASS" in txt
        ng = [ln for ln in txt.split("\n") if "[NG]" in ln]
        print(f"  {k:<14} rc={r.returncode}  "
              f"{'✅ PASS' if verdict else '❌ FAIL'}  NG={ng}")

    # ---- ④ 大文件策略 ----
    print("\n" + "=" * 74)
    print("④ 大文件策略核对（哪些包带了哪个大文件）")
    print("=" * 74)
    allpkgs = dict(info)
    allpkgs["女神转生脱机日常"] = walk(FULL)
    for b in BIG:
        where = [k for k, f in allpkgs.items() if b in f]
        src = os.path.join(".", b)
        sz = os.path.getsize(src) if os.path.exists(src) else 0
        print(f"  {b:<26} {sz:>12,} B  在 {len(where)} 个包："
              f"{where if where else '（一个包都没带）'}")

    # ---- 汇总表 ----
    print("\n" + "=" * 74)
    print("⑤ 体积对比（解压后）")
    print("=" * 74)
    fb = sum(allpkgs["女神转生脱机日常"].values())
    print(f"  完整版（女神转生脱机日常）  {fb:>12,} B  = 100%")
    for k in pkgs:
        s = sum(info[k].values())
        print(f"  {k:<26} {s:>12,} B  ({s/fb*100:5.1f}% · 省 {fb-s:>11,} B)")


if __name__ == "__main__":
    main()
