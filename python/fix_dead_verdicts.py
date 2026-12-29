#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★ 修正 `systems_dead_retest.json` 里的**误判**。

## 问题

那份文件把 `12900` 标成「❌ 确认无回包」，理由是测了 `type=4/23` 没回。
但**逐 type 实测证明**：

```
12900 有回包 16 个 type: [1,2,3,5,6,7,8,13,16,17,18,19,20,21,22,24]
      无回包  9 个 type: [4,9,10,11,12,14,15,23,25]
```

**命令本身完全正常**，只是部分 type（该榜未开/无数据）不回。

## 为什么会误判

「某条命令的**某个参数组合**无回包」被记成了「**整条命令**无回包」。
判定粒度错了 —— 对于**带 type/分类参数**的命令，
必须**逐参数**判定，不能因为一个参数没回就把整条命令拉黑。

## 本脚本

对 `systems_dead_retest.json` 里的每条「无回包」命令：
- 如果它**带参数**（type / catalg / group_id 等），标注为「参数相关」
  并列出**实测可用的参数值**
- 只有**无参数且实测无回包**的，才保持「确认无回包」

用法：
    python fix_dead_verdicts.py            # 生成修正后的清单
    python fix_dead_verdicts.py --check    # 只看统计
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")
except Exception:
    pass

SRC = os.path.join(HERE, "systems_dead_retest.json")
OUT = os.path.join(HERE, "dead_verdicts_fixed.json")

# ★ 我逐 type 实测的结果（_verify_dead.py）
RANK12900_OK = [1, 2, 3, 5, 6, 7, 8, 13, 16, 17, 18, 19, 20, 21, 22, 24]
RANK12900_DEAD = [4, 9, 10, 11, 12, 14, 15, 23, 25]

# 带参数的「命令 → 参数名」映射（这些必须逐参数判定）
PARAM_CMDS = {
    12900: "type", 12903: "type", 13403: "type", 30400: "group_id",
    23500: "catalg", 23507: "type", 12902: "type", 23700: "career",
    19902: "type", 19901: "type", 10806: "id",
}


def main():
    if not os.path.exists(SRC):
        print(f"❌ 找不到 {SRC}")
        return 1
    d = json.load(open(SRC, encoding="utf-8"))
    rows = d.get("rows") or []
    verdicts = d.get("verdicts") or {}

    by_cmd = {}
    for r in rows:
        c = r.get("cmd")
        by_cmd.setdefault(c, []).append(r)

    fixed = {}
    param_related, truly_dead = [], []
    for c, rs in by_cmd.items():
        key = str(c)
        v = verdicts.get(key, "")
        if "确认无回包" not in str(v):
            continue
        has_param = c in PARAM_CMDS
        pname = PARAM_CMDS.get(c, "")
        # 看实测用的参数值
        used = []
        for r in rs:
            vals = r.get("vals") or {}
            if pname and pname in vals:
                used.append(vals[pname])
        if has_param:
            item = {
                "cmd": c, "param": pname, "tested_values": used,
                "verdict": "⚠️ 参数相关无回包（不是整条命令下线）",
                "note": ("必须逐参数判定。实测同一命令的其它参数值可能正常。"
                         if c != 12900 else
                         f"★ 实测 12900 有回包 {len(RANK12900_OK)} 个 type："
                         f"{RANK12900_OK}；无回包 {len(RANK12900_DEAD)} 个："
                         f"{RANK12900_DEAD}"),
            }
            if c == 12900:
                item["ok_values"] = RANK12900_OK
                item["dead_values"] = RANK12900_DEAD
            param_related.append(item)
            fixed[key] = item["verdict"]
        else:
            truly_dead.append({"cmd": c, "tested_values": used,
                               "verdict": "❌ 无参数且实测无回包"})
            fixed[key] = "❌ 无参数且实测无回包"

    print("=" * 74)
    print("★ 修正 systems_dead_retest.json 的判定粒度")
    print("=" * 74)
    print(f"  原文件判定「确认无回包」: {len([v for v in verdicts.values() if '确认无回包' in str(v)])} 条")
    print(f"  ⚠️ 其中「参数相关」    : {len(param_related)} 条（不该整条拉黑）")
    print(f"  ❌ 真正无参数无回包    : {len(truly_dead)} 条")
    print()
    print("  ⚠️ 参数相关的命令：")
    for it in param_related:
        print(f"     {it['cmd']}  参数={it['param']}  "
              f"测过={it['tested_values']}")
        if it.get("ok_values"):
            print(f"        ★ 有回包的参数值: {it['ok_values']}")
    if "--check" in sys.argv:
        return 0

    json.dump({
        "_note": "修正后的无回包判定（按参数粒度）",
        "param_related": param_related,
        "truly_dead": truly_dead,
        "verdicts": fixed,
    }, open(OUT, "w", encoding="utf-8"), ensure_ascii=False, indent=1)
    print(f"\n已写 {os.path.basename(OUT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
