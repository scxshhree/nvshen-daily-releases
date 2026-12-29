#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""date_task"""
from task_registry import _LiveCli   # ★ 动态 cli 代理（重连安全）
import json
import os
import re
import sys
import time

try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录，可写）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
except Exception:
    pass

from offline_login3 import OfflineLogin
from task_registry import Task, TaskResult

try:
    from get_100 import R          # CLI 自测用；发行包可无
except Exception:
    R = None

# ★ open_love=1 的 22 个可约会伙伴（潮汐刺客排第一）
LOVE_BIDS = [10512, 10503, 10507, 10509, 10511,
             20404, 20504, 20505, 20509, 20512, 20514,
             30405, 30503, 30504, 30507, 30510, 30516,
             40504, 40505, 50508, 50509, 50512]

FOUND = os.path.join(HERE, "date_found.json")


def find_src():
    for p in (os.path.join(os.path.dirname(HERE), "src_lua"),
              os.path.join(HERE, "src_lua")):
        if os.path.isdir(p):
            return p
    return None


def _grab(s, i):
    depth, k = 0, i
    while k < len(s):
        if s[k] == "{":
            depth += 1
        elif s[k] == "}":
            depth -= 1
            if depth == 0:
                return s[i:k + 1]
        k += 1
    return s[i:]


def load_plot(plot_id):
    """读 plot 的节点图。发行包可能没有 lua 源码 ⇒ 返回内置路径。"""
    src = find_src()
    if not src:
        return None
    cf = os.path.join(src, "config", "partner_love_data.lua")
    if not os.path.exists(cf):
        return None
    try:
        t = open(cf, encoding="utf-8", errors="replace").read()
    except Exception:
        return None
    i = t.find("data_get_plot = {")
    if i < 0:
        return None
    block = _grab(t, t.find("{", i))
    out = {}
    for m in re.finditer(r'\["(\d+)_(\d+)"\]\s*=\s*', block):
        if int(m.group(1)) != plot_id:
            continue
        body = _grab(block, m.end())
        n = {"id": int(m.group(2))}
        pm = re.search(r"progress\s*=\s*(\d+)", body)
        n["progress"] = int(pm.group(1)) if pm else 0
        rm = re.search(r"rewards\s*=\s*", body)
        n["rewards"] = []
        if rm:
            rw = _grab(body, rm.end())[1:-1].strip()
            if rw:
                for im in re.finditer(r"\{([^{}]*)\}", rw):
                    p = [x.strip() for x in im.group(1).split(",")]
                    if len(p) >= 2:
                        try:
                            n["rewards"].append((int(p[0]), int(p[1])))
                        except ValueError:
                            pass
        jm = re.search(r"jump\s*=\s*", body)
        n["jump"] = {}
        if jm:
            jv = _grab(body, jm.end())
            for im in re.finditer(r"\{(\d+),\s*(\d+)\}", jv):
                n["jump"][int(im.group(1))] = int(im.group(2))
        out[n["progress"]] = n
    return out or None


def best_path(by):
    """DFS 找钻石最多的路径。"""
    if not by:
        return [], 0
    best = {"path": [], "dia": -1}

    def dfs(cur, seen, path, dia):
        n = by.get(cur)
        if n is None or cur in seen:
            if dia > best["dia"]:
                best.update({"path": list(path), "dia": dia})
            return
        seen = seen | {cur}
        path = path + [cur]
        d2 = dia + sum(c for b, c in n["rewards"] if b == 3)
        if n["jump"]:
            for k in sorted(n["jump"]):
                dfs(n["jump"][k], seen, path, d2)
        else:
            later = [p for p in by if p > cur]
            if later:
                dfs(min(later), seen, path, d2)
            else:
                if d2 > best["dia"]:
                    best.update({"path": list(path), "dia": d2})

    dfs(min(by), set(), [], 0)
    return best["path"], best["dia"]


# 内置兜底路径（plot 103，源码不可用时用）
BUILTIN_PATH = {
    103: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19,
          20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 33, 34, 35, 36, 37, 38, 39,
          40],
    104: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19,
          20, 21, 22, 23, 24, 25, 26, 27, 28],
    101: list(range(1, 41)),
    102: list(range(1, 45)),
}


def reward_nodes(plot_id):
    """★ 返回该 plot 的**全部奖励节点**（客户端只对这些发 11024）。

    教训（ROUND32）：我原来的正则只匹配 `{{3,100}}`（纯钻石），
    漏掉了 `{{1,10000}}`（金币）、`{{200100001,1}}`（道具）这类，
    导致「奖励节点」清单不全、协议顺序错。

    正确清单（实测枚举）：
        plot 101: p5, p10, p17, p21, p28, p34, p40
        plot 102: p10, p21, p29, p32, p44
        plot 103: p13, p21, p27, p31, p40
        plot 104: p10, p15, p24, p28
    """
    by = load_plot(plot_id)
    if not by:
        return BUILTIN_REWARD_NODES.get(plot_id, [])
    # ★ 只要 rewards 非空就算奖励节点（不管给的是钻石还是金币）
    nodes = [p for p, n in by.items() if n.get("rewards")]
    return sorted(nodes)


# 内置奖励节点（发行包无 lua 源码时用）
BUILTIN_REWARD_NODES = {
    101: [5, 10, 17, 21, 28, 34, 40],
    102: [10, 21, 29, 32, 44],
    103: [13, 21, 27, 31, 40],
    104: [10, 15, 24, 28],
}


def _legacy_run_date(bot, ctx):
    """酒吧约会（★ 支持多档位多选）。

    ctx["params"]["date"] 支持两种形态：

    A. 新（多选档位）：
       {"tiers": [{"id": "103_200", "plot": 103, "dia": 200,
                   "path": [...], "times": 5}, ...],
        "partner": 10512, "skip": False, "dry_run": False}

    B. 旧（单档，兼容）：
       {"plot": 103, "times": 5, "partner": 10512}
    """
    log = ctx.get("log", print)
    ps = (ctx.get("params") or {}).get("date") or {}
    skip = 1 if ps.get("skip") else 0
    dry = bool(ps.get("dry_run", False))
    pin = int(ps.get("partner", 0) or 0)
    cli = _LiveCli(bot)      # ★ 动态代理（重连安全）
    # ---- 构造档位清单 ----
    tiers = ps.get("tiers")
    if not tiers:
        # 兼容旧的单档参数
        plot = int(ps.get("plot", 103) or 103)
        times = int(ps.get("times", 5) or 5)
        by = load_plot(plot)
        if by:
            path, dia = best_path(by)
        else:
            path = BUILTIN_PATH.get(plot, BUILTIN_PATH[103])
            dia = 200 if plot in (103, 104) else 100
        tiers = [{"id": f"{plot}_{dia}", "plot": plot, "dia": dia,
                  "path": path, "times": times}]
    tiers = [t for t in tiers if int(t.get("times", 0) or 0) > 0]
    if not tiers:
        return TaskResult(True, 0, "未选择任何档位", skipped=True)

    # ★★★ 纠正（用户指出，我搞错了）：
    #   酒吧约会**不花钻石**，它是「花次数、**拿**钻石」！
    #
    #   我原来在这里加了「钻石预算」守卫，把 `dia` 当成**花费** ——
    #   其实 `dia` 是**每次能拿到多少钻**（`rewards=[{3,100}]` 里的 3 = 鑽石）。
    #   原始实测记录（date_task.py 开头）：
    #       11024 {progress:21} -> rewards=[{item_id:3, item_num:100}]  ★ 100 钻
    #       11024 {progress:40} -> rewards=[{item_id:3, item_num:100}]  ★ 又 100 钻
    #   ⇒ 一档 200 钻是**收入**，`times=5` 就是**能拿 1000 钻**。
    #
    #   ⇒ 那个守卫是**反的**，会把用户本来能拿的钻石挡掉。已删除。
    #

    #                一直都不需要花钻石的」
    income = sum(int(t.get("dia") or 0) * int(t.get("times") or 0)
                 for t in tiers)
    if income > 0:
        log(f"  ★ 预计可拿约 {income} 钻（花的是次数，不花钻石）")

    # ---- 1. 拿伙伴列表，交叉 open_love 清单 ----
    d = None
    try:
        cli.send(11000, {})
    except Exception:
        pass
    t0 = time.time()
    while time.time() - t0 < 8:
        for c, dd in cli.pump(seconds=1.2, until=lambda cmd: cmd == 11000):
            if c == 11000 and isinstance(dd, dict):
                d = dd
        if d is not None:
            break
    partners = (d or {}).get("partners") or []
    if not partners:
        return TaskResult(False, 0, "拿不到伙伴列表")
    owned = {p.get("bid"): p.get("partner_id") for p in partners}
    cands = [b for b in LOVE_BIDS if b in owned]
    log(f"  伙伴 {len(partners)} 个，其中可约会 {len(cands)} 个")
    if not cands:
        return TaskResult(True, 0, "该角色无可约会伙伴（open_love=1）",
                          skipped=True)

    if pin and pin in cands:
        use = pin
    elif 10512 in cands:
        use = 10512
    else:
        use = cands[0]
    log(f"  使用伙伴 bid={use}（partner_id={owned.get(use)}）")

    # ---- 档位概览 ----
    total_want = sum(int(t.get("times") or 0) for t in tiers)
    log(f"  选中 {len(tiers)} 个档位，共 {total_want} 次：")
    for t in tiers:
        log(f"    {t.get('id', '?')}：单次 {t.get('dia', '?')} 钻 × "
            f"{t.get('times')} 次")

    if dry:
        theory = sum(int(t.get("dia") or 0) * int(t.get("times") or 0)
                     for t in tiers)
        return TaskResult(True, 0,
                          f"只查询：{len(tiers)} 档 / {total_want} 次 / "
                          f"理论 {theory} 钻", skipped=True)

    # ---- 2. 逐档位执行 ----
    total, runs, details = 0, 0, []
    for t in tiers:
        plot = int(t.get("plot") or 103)
        times = int(t.get("times") or 0)
        # ★ 只发奖励节点（对齐客户端行为）
        nodes = reward_nodes(plot)
        path = t.get("path")
        if not path:
            graph = load_plot(plot)
            path = best_path(graph)[0] if graph else BUILTIN_PATH.get(plot)
        if path:
            nodes = [p for p in nodes if p in path]
        if not nodes:
            log(f"    档位 {t.get('id')} 无奖励节点，跳过")
            continue
        log(f"  ── 档位 {t.get('id', plot)}（单次 {t.get('dia')} 钻 × "
            f"{times} 次，奖励节点 {nodes}）──")
        for i in range(times):
            try:
                cli.send(11023, {"partner_bid": use, "plot_id": plot,
                                 "skip": skip})
            except Exception:
                break
            st = None
            t1 = time.time()
            # ★★★★ 2026-10-24 性能修：**拿到就 break**
            #   舊：無條件跑滿 5 秒 ⇒ 5 次 × 5s = 25s 浪費
            while time.time() - t1 < 5:
                _got1 = False
                for c, dd in cli.pump(seconds=0.5, until=lambda cmd: cmd == 11023):
                    if c == 11023 and isinstance(dd, dict):
                        st = dd
                        _got1 = True
                if _got1:
                    break
            if not st or st.get("code") != 1:
                msg = (st or {}).get("msg") or "无回包"
                log(f"    第{i+1}次开始失败: {msg}")
                if "次數" in str(msg):
                    return TaskResult(True, runs,
                                      f"约会 {runs} 次（今日次数已满）",
                                      details, idle=(runs == 0))
                return TaskResult(False, runs, f"约会开始未确认：{msg}；未自动重发", details)
            got = 0
            for prog in nodes:
                try:
                    cli.send(11024, {"partner_bid": use, "plot_id": plot,
                                     "progress": prog})
                except Exception:
                    break
                r24 = None
                t2 = time.time()
                # ★★★★ 同上：拿到就 break（舊版跑滿 4 秒）
                while time.time() - t2 < 4:
                    _got2 = False
                    for c, dd in cli.pump(seconds=0.5, until=lambda cmd: cmd == 11024):
                        if c == 11024 and isinstance(dd, dict):
                            r24 = dd
                            _got2 = True
                    if _got2:
                        break
                if not r24 or r24.get("code") != 1:
                    message = (r24 or {}).get("msg") or "无有效回包"
                    return TaskResult(False, runs,
                                      f"约会节点 {prog} 未确认：{message}；未自动重发",
                                      details)
                rw = r24.get("rewards") or []
                if rw:
                    d2 = sum((x.get("item_num") or 0) for x in rw
                             if (x.get("item_id") or x.get("bid")) == 3)
                    got += d2
                    details.append({"run": runs + 1, "tier": t.get("id"),
                                    "plot": plot, "prog": prog,
                                    "rewards": rw})
                    log(f"      p{prog} ★ 奖励 {rw}（鑽石 {d2}）")
            total += got
            runs += 1
            log(f"    第{i+1}/{times} 次完成：{got} 钻（累计 {total}）")
            time.sleep(1.0)      # ★ 2.6 -> 1.0

    return TaskResult(True, runs,
                      f"约会 {runs} 次，共 {total} 钻（{len(tiers)} 个档位）",
                      details, idle=(runs == 0))


def run_date(bot, ctx):
    import date_runtime
    from task_feature import make_r
    log = ctx.get("log", print)
    return date_runtime.run_date(make_r(bot, log),
                                 (ctx.get("params") or {}).get("date"), log, ctx.get("stop"))


def _mk_date():
    return Task("date", "酒店約會", "日常", run_date,
                desc="11023/11024 拿钻石；须 open_love=1 伙伴（潮汐刺客）",
                need_team=False, default=False)


if __name__ == "__main__":
    acc = "demo_user"
    pw = "demo_user"
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    if len(args) >= 1:
        acc = args[0]
    if len(args) >= 2:
        pw = args[1]

    ol = OfflineLogin(acc, pw, log=print)
    roles = ol.fetch_roles()
    if not roles:
        sys.exit(1)
    role = max(roles, key=lambda r: r.get("lev") or 0)
    bot = ol.connect(role)
    if not bot:
        sys.exit(1)
    res = run_date(bot, {"log": print, "params": {}})
    print(f"\n结果: {res}")
    try:
        bot.close()
    except Exception:
        pass
