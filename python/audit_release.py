#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""发行前审计 —— 找出「可发行版本」的硬性缺口。

## 检查项

1. 第三方依赖（生成 requirements.txt）
2. 硬编码绝对路径（发行版必须相对化）
3. 缺失的运行时文件
4. 未处理的裸 except / 静默失败
5. 中文编码声明
6. 版本号

用法：
    python audit_release.py
"""
import os
import re
import sys

try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录，可写）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
try:
    sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
except Exception:
    pass

# 参与发行的模块（排除一次性实验脚本）
CORE = [
    "nvshen_gui.py", "gui_bridge.py", "task_config.py", "config_dialog.py",
    "account_dialog.py", "task_runner.py", "task_registry.py",
    "offline_login3.py", "battle_modes.py", "modes_new.py", "sdk_api.py",
    "nvshen_bot.py", "login_explicit.py",
]


def read(f):
    try:
        return open(os.path.join(HERE, f), encoding="utf-8").read()
    except Exception:
        return ""


def main():
    print("=" * 76)
    print("发行前审计")
    print("=" * 76)

    # 1 依赖
    print("\n[1] 第三方依赖")
    std = set(sys.stdlib_module_names) if hasattr(sys, "stdlib_module_names") else set()
    deps = set()
    for f in CORE:
        t = read(f)
        for m in re.finditer(r"^\s*(?:import|from)\s+([a-zA-Z_]\w*)", t, re.M):
            deps.add(m.group(1))
    third = sorted(d for d in deps
                   if d not in std and d not in ("__future__",)
                   and not d.startswith("_"))
    local = {os.path.splitext(f)[0] for f in CORE}
    third = [d for d in third if d not in local]
    print(f"  {third}")

    # 2 硬编码路径
    print("\n[2] 硬编码绝对路径")
    pat = re.compile(r'["\']([A-Za-z]:\\[^"\']{2,})["\']')
    hits = []
    for f in CORE:
        t = read(f)
        for m in pat.finditer(t):
            ln = t[:m.start()].count("\n") + 1
            hits.append((f, ln, m.group(1)[:60]))
    if hits:
        for f, ln, p in hits[:25]:
            print(f"  {f}:{ln}  {p}")
    print(f"  合计 {len(hits)} 处")

    # 3 运行时文件
    print("\n[3] 运行时文件")
    need = ["config.json", "protos.json"]
    optional = ["task_params.json", "accounts_saved.json", "gui_state.json",
                "server_list.json"]
    for f in need:
        print(f"  {'✅' if os.path.exists(os.path.join(HERE, f)) else '❌'} "
              f"{f}（必需）")
    for f in optional:
        print(f"  {'有' if os.path.exists(os.path.join(HERE, f)) else '缺'} "
              f"{f}（自动生成）")

    # 4 裸 except
    print("\n[4] 代码健壮性")
    bare = 0
    silent = 0
    for f in CORE:
        t = read(f)
        bare += len(re.findall(r"except\s*:", t))
        silent += len(re.findall(r"except[^\n]*:\s*\n\s*pass", t))
    print(f"  裸 except: {bare} 处")
    print(f"  except+pass（静默）: {silent} 处")

    # 5 编码声明
    print("\n[5] 文件头")
    for f in CORE:
        t = read(f)
        head = "\n".join(t.split("\n")[:3])
        enc = "coding" in head
        print(f"  {'✅' if enc else '⚠️'} {f}")

    # 6 版本号
    print("\n[6] 版本标识")
    for f in CORE:
        t = read(f)
        m = re.search(r"(VERSION|__version__)\s*=\s*['\"]([^'\"]+)", t)
        if m:
            print(f"  {f}: {m.group(2)}")

    print("\n" + "=" * 76)
    print("结论")
    print("=" * 76)
    print(f"  第三方依赖 {len(third)} 个 -> 需要 requirements.txt")
    print(f"  硬编码路径 {len(hits)} 处 -> 需相对化")
    print(f"  缺必需文件 {sum(1 for f in need if not os.path.exists(os.path.join(HERE,f)))} 个")


if __name__ == "__main__":
    main()
