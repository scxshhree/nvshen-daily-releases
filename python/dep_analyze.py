#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★ 依赖分析器 —— 给分包用，不靠手工白名单。

## 为什么

本项目已踩 3 次「白名单漏文件」的坑（activity_hub.py / activity_cadence.json /
reset_cycles.json）。手工列清单必漏 ⇒ 依赖必须**算**出来。

## 做什么

1. 扫全目录 .py，AST 取**所有** import（含函数内的惰性 import）
2. **剔除** `if __name__ == "__main__":` 块里的 import
   —— 那是 CLI 自测用的（`from get_100 import R` 之类），
      发行包不需要 get_100.py
3. 剔除 try/except ImportError 包住的（可选依赖）
4. 算传递闭包 → 每个功能包该带哪些 .py

## 用法

    python dep_analyze.py                 # 打印依赖图
    python dep_analyze.py --json          # 输出 JSON
    python dep_analyze.py --closure task_feature.py   # 算闭包
"""
import ast
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
try:
    sys.stdout.reconfigure(encoding="utf-8")
except Exception:
    pass


def _is_main_guard(node):
    """node 是不是 `if __name__ == "__main__":`。"""
    if not isinstance(node, ast.If):
        return False
    t = node.test
    if isinstance(t, ast.Compare) and isinstance(t.left, ast.Name) \
            and t.left.id == "__name__":
        for c in t.comparators:
            if isinstance(c, ast.Constant) and c.value == "__main__":
                return True
    return False


def _collect_imports(tree, skip_main=True):
    """收集模块里所有 import 的顶层模块名。

    返回 {模块名: [行号...]}；skip_main=True 时跳过 `__main__` 块。
    """
    found = {}

    def visit(node):
        for child in ast.iter_child_nodes(node):
            if skip_main and _is_main_guard(child):
                continue
            if isinstance(child, ast.Import):
                for a in child.names:
                    found.setdefault(a.name.split(".")[0], []).append(child.lineno)
            elif isinstance(child, ast.ImportFrom):
                if child.module and child.level == 0:
                    found.setdefault(child.module.split(".")[0], []).append(
                        child.lineno)
                elif child.level:
                    # 相对 import（from . import x）—— 本项目没有，记下来
                    for a in child.names:
                        found.setdefault("." + a.name, []).append(child.lineno)
            visit(child)

    visit(tree)
    return found


def _str_imports(tree, mods):
    """★ 字符串式惰性 import：`_try_import("probe_grow")` / `__import__("x")`
    / `importlib.import_module("x")`。

    为什么必须抓：`content_view.py` 全靠 `_try_import("probe_bag_full")`
    这类调用加载功能模块 —— 纯 AST Import 节点扫不到，会误判成「没人用」。
    返回 {模块名: [行号...]}。
    """
    found = {}
    for n in ast.walk(tree):
        if not isinstance(n, ast.Call):
            continue
        f = n.func
        name = f.id if isinstance(f, ast.Name) else (
            f.attr if isinstance(f, ast.Attribute) else None)
        if name not in ("_try_import", "__import__", "import_module",
                        "find_spec", "load_module"):
            continue
        for a in n.args:
            if isinstance(a, ast.Constant) and isinstance(a.value, str):
                t = a.value.split(".")[0]
                if t in mods:
                    found.setdefault(t, []).append(n.lineno)
    return found


def local_modules(path=None):
    """目录里所有可作为本地模块导入的 .py 名（不含 __init__）。"""
    path = path or HERE
    out = {}
    for fn in sorted(os.listdir(path)):
        if fn.endswith(".py") and fn != "__init__.py":
            out[fn[:-3]] = fn
    return out


def analyze(path=None, skip_main=True):
    """返回 {模块名: [本地依赖模块名...]}（硬依赖 + 软依赖）。"""
    path = path or HERE
    mods = local_modules(path)
    graph = {}
    for name in mods:
        p = os.path.join(path, mods[name])
        try:
            tree = ast.parse(open(p, encoding="utf-8", errors="ignore").read())
        except Exception:
            graph[name] = []
            continue
        imps = _collect_imports(tree, skip_main=skip_main)
        for k in _str_imports(tree, mods):
            imps.setdefault(k, [])
        graph[name] = sorted(i for i in imps if i in mods and i != name)
    return graph


# ----------------------------------------------------------------------
# ★ 硬/软依赖分类
# ----------------------------------------------------------------------
# 「硬依赖」= 模块顶层、且不在 try 块里的 import。
#   缺了 → `import 这个模块` 直接炸。
# 「软依赖」= 函数体内、或 try/except 包住的 import。
#   缺了 → 只是那个功能用不了，模块本身能 import。
def _classify(path, mods, skip_main=True):
    """返回 (hard, soft)：两个 {模块名: [依赖...]} 字典。"""
    hard, soft = {}, {}
    for name in mods:
        p = os.path.join(path, mods[name])
        try:
            tree = ast.parse(open(p, encoding="utf-8", errors="ignore").read())
        except Exception:
            hard[name], soft[name] = [], []
            continue
        h, s = set(), set()

        def visit(node, in_try, in_func):
            for child in ast.iter_child_nodes(node):
                if skip_main and _is_main_guard(child):
                    continue
                if isinstance(child, (ast.FunctionDef, ast.AsyncFunctionDef)):
                    visit(child, in_try, True)
                    continue
                if isinstance(child, ast.Try):
                    for sub in child.body:
                        visit_block(sub, True, in_func)
                    for sub in child.handlers + child.orelse + child.finalbody:
                        visit(sub, in_try, in_func)
                    continue
                if isinstance(child, ast.Import):
                    for a in child.names:
                        t = a.name.split(".")[0]
                        if t in mods and t != name:
                            (s if (in_try or in_func) else h).add(t)
                elif isinstance(child, ast.ImportFrom) and child.module \
                        and child.level == 0:
                    t = child.module.split(".")[0]
                    if t in mods and t != name:
                        (s if (in_try or in_func) else h).add(t)
                visit(child, in_try, in_func)

        def visit_block(node, in_try, in_func):
            if isinstance(node, ast.Import):
                for a in node.names:
                    t = a.name.split(".")[0]
                    if t in mods and t != name:
                        (s if (in_try or in_func) else h).add(t)
            elif isinstance(node, ast.ImportFrom) and node.module \
                    and node.level == 0:
                t = node.module.split(".")[0]
                if t in mods and t != name:
                    (s if (in_try or in_func) else h).add(t)
            visit(node, in_try, in_func)

        visit(tree, False, False)
        # ★ 字符串式惰性 import 一律算软依赖（它们本来就是 try/可选语义）
        for k in _str_imports(tree, mods):
            s.add(k)
        hard[name], soft[name] = sorted(h), sorted(s)
    return hard, soft


def analyze_split(path=None, skip_main=True):
    """给分包用：返回 (hard_graph, soft_graph)。"""
    path = path or HERE
    mods = local_modules(path)
    return _classify(path, mods, skip_main=skip_main)


def closure(graph, seeds, extra=()):
    """传递闭包：seeds 及其所有本地依赖（含 extra 强制加入的）。"""
    seen, stack = set(), list(seeds)
    while stack:
        m = stack.pop()
        if m in seen:
            continue
        seen.add(m)
        for d in graph.get(m, []):
            if d not in seen:
                stack.append(d)
    seen |= set(extra)
    return sorted(seen)


def hard_closure(hard, seeds, extra=()):
    """★ 分包用：只沿**硬依赖**走的传递闭包。

    软依赖（try/except 或函数体内的 import）不自动带入 ——
    这正是「能拆包」的原因：缺了它只是那个功能降级，不是 import 失败。
    """
    return closure(hard, seeds, extra)


def soft_deps_of(soft, mods):
    """列出这些模块的软依赖（供人工/工具决定归到哪个包）。"""
    out = {}
    for m in mods:
        if soft.get(m):
            out[m] = soft[m]
    return out


def main():
    graph = analyze()
    if "--json" in sys.argv:
        print(json.dumps(graph, ensure_ascii=False, indent=1))
        return
    if "--closure" in sys.argv:
        i = sys.argv.index("--closure")
        seeds = [x[:-3] if x.endswith(".py") else x for x in sys.argv[i + 1:]
                 if not x.startswith("--")]
        cl = closure(graph, seeds)
        print(f"种子 {seeds} 的传递闭包（{len(cl)} 个）：")
        for m in cl:
            print(f"  {m}.py")
        return

    # 默认：打印依赖图
    if "--hard" in sys.argv:
        hard, soft = analyze_split()
        print(f"# 硬依赖（{len(hard)} 个 .py，顶层且不在 try 里）\n")
        for m in sorted(hard):
            if hard[m]:
                print(f"{m}: {', '.join(hard[m])}")
        print(f"\n# 软依赖（函数体内 / try 包住 —— 缺了只降级）\n")
        for m in sorted(soft):
            if soft[m]:
                print(f"{m}: {', '.join(soft[m])}")
        return

    print(f"# 依赖图（{len(graph)} 个 .py，已剔除 __main__ 块）\n")
    for m in sorted(graph):
        d = graph[m]
        if d:
            print(f"{m}: {', '.join(d)}")


if __name__ == "__main__":
    main()
