#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""保存账号的大号并发执行器。

账号间并发最多12，同一连接内按顺序执行任务。CLI默认仅列计划，
--execute才登录；使用保存的大号身份，不内置凭据，不在任务前隐藏领取。
默认流程包含掛機獎勵，派遣也保留自己的领取准备，遵守各任务预览和停止设置。

旧turbo辅助API仅为旁支兼容保留；当前CLI不修改全局sleep、超时或SDK退避。
旧耗时记录不是本版本全日常用时或全功能成功证明。
"""
import os
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from copy import deepcopy

sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)

try:
    from paths import APP_DIR as HERE
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)

_LOCK = threading.Lock()
_ORIG = {}


# ======================================================================
# 一、限速切换
# ======================================================================

def turbo(on=True, min_interval=0.05, global_interval=0.05,
          min_gap=0.05, send_secs=2.5, sleep_scale=0.05, log=None):
    """抢速开关：限速 + 包超时 + sleep 缩放 一起改。"""
    log = log or (lambda s: None)
    out = {}
    try:
        import throttle as TH
        if on:
            for attr, val in (("MIN_INTERVAL", min_interval),
                              ("GLOBAL_INTERVAL", global_interval),
                              ("BACKOFF_BASE", 1.0),
                              ("BACKOFF_MAX", 15.0)):
                if attr not in _ORIG:
                    _ORIG[attr] = getattr(TH, attr, None)
                out[attr] = (getattr(TH, attr, None), val)
                setattr(TH, attr, val)
        else:
            for attr in ("MIN_INTERVAL", "GLOBAL_INTERVAL",
                         "BACKOFF_BASE", "BACKOFF_MAX"):
                if attr in _ORIG:
                    setattr(TH, attr, _ORIG[attr])
                    out[attr] = (None, _ORIG[attr])
    except Exception as e:
        log("  throttle 切换失败 " + type(e).__name__)

    try:
        import task_feature as TF
        if on:
            if "MIN_GAP" not in _ORIG:
                _ORIG["MIN_GAP"] = getattr(TF.RShim, "MIN_GAP", 0.6)
            TF.RShim.MIN_GAP = min_gap
            out["MIN_GAP"] = (_ORIG["MIN_GAP"], min_gap)
        elif "MIN_GAP" in _ORIG:
            TF.RShim.MIN_GAP = _ORIG["MIN_GAP"]
            out["MIN_GAP"] = (min_gap, _ORIG["MIN_GAP"])
    except Exception as e:
        log("  RShim.MIN_GAP 切换失败 " + type(e).__name__)

    for k, (a, b) in out.items():
        log("  %s: %s -> %s" % (k, a, b))
    try:
        if on:
            patch_sleep(scale=sleep_scale, log=log)
            patch_timeout(cap=send_secs, log=log)
        else:
            unpatch_sleep(log=log)
            unpatch_timeout(log=log)
    except Exception as e:
        log("  拦截切换失败 " + type(e).__name__)
    return out


# ======================================================================
# 二、全局 sleep 拦截
# ======================================================================
#
# 为什么必须拦（定位到的数据）：
#   task_feature.py      61 处 sleep，合计 33.2 秒
#   guild_race.py         5 处 sleep，合计 19.5 秒   <- 最慢
#   endless_trail2.py     4 处 sleep，合计  6.7 秒
# 一个号 17 个任务，单纯 sleep 就要 60+ 秒。
_SLEEP_ORIG = None
_SLEEP_MODULES = (
    "task_feature", "guild_race", "endless_trail2", "dispatch_pick",
    "gold_touch", "task_runner", "gem_occupy", "daily_sign",
    "cross_ladder", "cross_arena", "festival_claim", "pvp_modes",
    "totem_stargod", "panel_window", "daily_fixes",
)


def patch_sleep(scale=0.02, floor=0.02, ceiling=0.25, log=None):
    """全局缩放 time.sleep（不改任何业务文件）。"""
    global _SLEEP_ORIG
    log = log or (lambda s: None)
    if _SLEEP_ORIG is not None:
        return {"ok": True, "msg": "已在拦截中"}
    _SLEEP_ORIG = time.sleep

    def _fast_sleep(secs):
        try:
            s = float(secs or 0)
        except Exception:
            s = 0.0
        return _SLEEP_ORIG(min(max(s * scale, floor), ceiling))

    time.sleep = _fast_sleep
    n = 0
    for mod in _SLEEP_MODULES:
        m = sys.modules.get(mod)
        if m is None:
            continue
        if hasattr(m, "sleep"):
            try:
                m.sleep = _fast_sleep
                n += 1
            except Exception:
                pass
        mt = getattr(m, "time", None)
        if mt is not None and hasattr(mt, "sleep"):
            try:
                mt.sleep = _fast_sleep
                n += 1
            except Exception:
                pass
    log("  全局 sleep 缩放 x%s（下限 %ss，上限 %ss），覆盖 %d 处"
        % (scale, floor, ceiling, n))
    return {"ok": True, "scale": scale, "modules": n}


def unpatch_sleep(log=None):
    global _SLEEP_ORIG
    log = log or (lambda s: None)
    if _SLEEP_ORIG is None:
        return {"ok": True}
    time.sleep = _SLEEP_ORIG
    for mod in _SLEEP_MODULES:
        m = sys.modules.get(mod)
        if m is None:
            continue
        if hasattr(m, "sleep"):
            try:
                m.sleep = _SLEEP_ORIG
            except Exception:
                pass
    log("  sleep 已还原")
    _SLEEP_ORIG = None
    return {"ok": True}


# ======================================================================
# 三、包超时拦截
# ======================================================================
#
# task_feature._ask(cli, cmd, vals, secs=8.0) 里的 secs 是硬编码默认参数，
# 改不了。=> 把 _ask 整个换成包装器，先把 secs 截断再调原函数。
_ASK_ORIG = None
_TIMEOUT_CAP = [None]


def patch_timeout(cap=3.0, log=None):
    """全局限制每包等待上限。"""
    global _ASK_ORIG
    log = log or (lambda s: None)
    _TIMEOUT_CAP[0] = cap
    if _ASK_ORIG is not None:
        return {"ok": True, "msg": "已在限制中"}
    try:
        import task_feature as TF
    except Exception as e:
        log("  patch_timeout 失败 " + type(e).__name__)
        return {"ok": False}
    _ASK_ORIG = TF._ask

    def _fast_ask(cli, cmd, vals=None, secs=8.0, quiet=0.6):
        c = _TIMEOUT_CAP[0]
        if c and secs > c:
            secs = c
        return _ASK_ORIG(cli, cmd, vals or {}, secs=secs, quiet=quiet)

    TF._ask = _fast_ask
    log("  每包等待上限 -> %s 秒" % cap)
    return {"ok": True, "cap": cap}


def unpatch_timeout(log=None):
    global _ASK_ORIG
    log = log or (lambda s: None)
    if _ASK_ORIG is None:
        return {"ok": True}
    try:
        import task_feature as TF
        TF._ask = _ASK_ORIG
    except Exception:
        pass
    _ASK_ORIG = None
    log("  包超时已还原")
    return {"ok": True}


# ======================================================================
# 四、修复型任务（fx_*）—— 直接调 daily_fixes
# ======================================================================

FX_LABEL = {
    "fx_tower": "通天塔",
    "fx_equip": "裝備合成",
    "fx_dispatch": "派遣任務",
    "fx_fast": "快速作戰",
    "fx_fest": "競技場",
    "fx_guilddonate": "公會捐獻",
}


def _mk_r(bot, log=None):
    """建一個有 send/assets 的 RShim。"""
    try:
        import task_feature as _TF
        return _TF.make_r(bot, log or (lambda s: None))
    except Exception:
        return None


def pre_claim_idle(bot, log=None, dry=False):
    """兼容显式领取调用；批量任务不再自动调用此旁路。"""
    log = log or (lambda s: None)
    try:
        import daily_fixes as DF
        r = _mk_r(bot, log)
        if r is None:
            return {"ok": False, "msg": "no r"}
        return DF.claim_idle(r, log=log, dry=dry)
    except Exception as e:
        try:
            log(f"  掛機獎劵領取異常 {type(e).__name__}: {str(e)[:40]}")
        except Exception:
            pass
        return {"ok": False, "msg": type(e).__name__}


def _run_fx_result(key, bot, params, log=None, stop=None):
    """Run legacy fast aliases through their normal registered task factories."""
    from copy import deepcopy
    from task_registry import TaskResult
    log = log or (lambda s: None)
    aliases = {
        "fx_tower": ("tower", "通天塔"), "fx_fast": ("fastcombat", "快速作戰"),
        "fx_equip": ("equipmake", "裝備合成"), "fx_dispatch": ("dispatch", "派遣任務"),
        "fx_guilddonate": ("donate", "公會捐獻"), "fx_fest": ("arena", "競技場"),
    }
    if key not in aliases:
        return TaskResult(False, 0, "未知快速任务")
    canonical, title = aliases[key]
    if params is None:
        params = {}
    if not isinstance(params, dict) or stop is not None and not callable(stop):
        return TaskResult(False, 0, title + "设置或停止信号无效，未操作")
    ps = {}
    for name in (key, canonical):
        value = params.get(name)
        if value is None:
            continue
        if not isinstance(value, dict):
            return TaskResult(False, 0, title + "参数必须为对象，未操作")
        ps.update(deepcopy(value))
    if key == "fx_dispatch" and "refresh_max" not in ps and "max_refresh" in ps:
        ps["refresh_max"] = ps["max_refresh"]
    try:
        if key in ("fx_fest", "fx_tower", "fx_fast"):
            import task_runner
            task = {"fx_fest": task_runner._mk_arena2,
                    "fx_tower": task_runner._mk_tower2,
                    "fx_fast": task_runner._mk_fastcombat}[key]()
        elif key == "fx_dispatch":
            import dispatch_run
            task = dispatch_run._mk_dispatch2()
        else:
            import task_feature
            task = (task_feature.mk_equipmake if key == "fx_equip" else task_feature.mk_donate)()
        result = task.run(bot, {"params": {canonical: ps}, "log": log, "stop": stop})
        if not isinstance(result, TaskResult):
            return TaskResult(False, 0, title + "未返回明确任务结果")
        return result
    except Exception as e:
        return TaskResult(False, 0, title + "未完成：" + type(e).__name__)


def _run_fx(key, bot, params, log=None, stop=None):
    result = _run_fx_result(key, bot, params, log, stop)
    return result.status_text + " " + result.detail


# ======================================================================
# 五、并发跑单账号
# ======================================================================

def run_account(acc, pwd, ch, srv, keys, params=None, log=None,
                stop_evt=None, retry_login=3, parallel_tasks=False, role_binding=None):
    """单账号跑一组任务（跑在各线程里）。

    Returns:
        {"account":, "name":, "ok":, "parts": [...], "secs":, "err":}
    """
    log = log or (lambda s: None)
    out = {"account": acc, "name": "", "srv": srv, "ok": False,
           "parts": [], "task_results": [], "secs": 0.0, "err": "",
           "cancelled": False}
    t0 = time.monotonic()
    ol = bot = None
    stopped = stop_evt.is_set if stop_evt is not None else lambda: False

    try:
        from offline_login3 import OfflineLogin
        from saved_role_account import select_primary_role
        from task_registry import TaskResult, canonical_task_keys
        import task_runner as TR
        import task_config as TC
        if params is not None and not isinstance(params, dict):
            raise ValueError("批量设置必须为对象，未登录")
        if (not isinstance(keys, (list, tuple))
                or any(not isinstance(key, str) or not key for key in keys)
                or type(retry_login) is not int or not 1 <= retry_login <= 5
                or type(parallel_tasks) is not bool or parallel_tasks):
            raise ValueError("批量任务或登录设置无效，未登录")
        selected = canonical_task_keys(keys)
        if not selected:
            out.update(ok=True, err="")
            return out
        if stopped():
            out.update(cancelled=True, err="已停止")
            return out
        _account_spec((acc, pwd, ch, srv))
        if role_binding is not None:
            _validate_binding(role_binding)
            if role_binding["srv_id"] != srv:
                raise ValueError("绑定大号区服与请求不一致，未登录")
        ts = TR.build_tasks()
        p = deepcopy(TC.load_params() if params is None else params)
        if not isinstance(p, dict):
            raise ValueError("批量设置必须为对象，未登录")
        ol = OfflineLogin(acc, pwd, log=lambda s: None, channel=ch)
        rs = []
        for attempt in range(retry_login):
            if stopped():
                out.update(cancelled=True, err="已停止")
                return out
            try:
                rs = ol.fetch_roles(srv)
                if rs:
                    break
            except Exception as error:
                out["err"] = "登录 " + type(error).__name__
            if attempt + 1 < retry_login:
                if stop_evt is not None:
                    stop_evt.wait(0.3)
                else:
                    time.sleep(0.3)
        if stopped():
            out.update(cancelled=True, err="已停止")
            return out
        if not rs:
            out["err"] = out["err"] or "登录未返回角色"
            return out
        if role_binding is not None:
            pick = select_primary_role(rs, role_binding)
        else:
            matches = [row for row in rs if isinstance(row, dict) and row.get("srv_id") == srv]
            if len(matches) != 1:
                raise ValueError("指定区服角色不唯一或未返回，未进入其它角色")
            pick = matches[0]
        out["name"] = str(pick.get("name") or "")
        if stopped():
            out.update(cancelled=True, err="已停止")
            return out
        bot = ol.connect(pick)
        if bot is None:
            out["err"] = "进服失败"
            return out
        if role_binding is not None and (not isinstance(getattr(bot, "role", None), dict)
                or any(bot.role.get(key) != role_binding[key] for key in ("rid", "srv_id", "name"))):
            raise ValueError("进服角色与绑定大号不一致，未执行任务")
        rn = TR.Runner(bot, log=log, params=p)
        rn.ctx["stop"] = stopped
        # The selected idle task and dispatch preparation own their writes.
        halted = False
        for k in selected:
            started = time.perf_counter()
            if stopped():
                out["cancelled"] = True
                halted = True
            if halted:
                res = TaskResult(False, 0, "已停止" if out["cancelled"] else
                                 "前项未确认，未继续执行", skipped=True)
            else:
                try:
                    if k in FX_LABEL:
                        res = (_run_fx_result(k, bot, p, log=log, stop=stopped) if rn.ensure_alive()
                               else TaskResult(False, 0, "连接不可用；未执行该任务"))
                    elif k in ts:
                        res = rn.run_task(ts[k])
                    else:
                        res = TaskResult(False, 0, "无此任务")
                    if not isinstance(res, TaskResult):
                        res = TaskResult(False, 0, "未返回明确任务结果")
                except Exception as error:
                    res = TaskResult(False, 0, type(error).__name__)
                halted = not res.ok
            out["parts"].append((k, res.status_text[:20]))
            out["task_results"].append({
                "key": k, "ok": bool(res.ok), "done": res.done,
                "skipped": bool(res.skipped), "idle": bool(res.idle),
                "status": res.status_text, "detail": res.detail, "replies": res.replies,
                "seconds": round(time.perf_counter() - started, 3),
            })
        if stopped():
            out["cancelled"] = True
        failures = [x["key"] for x in out["task_results"] if not x["ok"]]
        out["ok"] = not failures and not out["cancelled"]
        out["err"] = "已停止" if out["cancelled"] else (
            "未全部确认：" + "、".join(failures) if failures else "")
    except Exception as error:
        out["err"] = str(error) if isinstance(error, ValueError) else type(error).__name__
    finally:
        try:
            if bot is not None:
                bot.close()
            elif getattr(ol, "_pending_cli", None) is not None:
                ol._pending_cli.close()
        except Exception:
            pass
        out["secs"] = time.monotonic() - t0
    return out


# ======================================================================
# 六、全并发跑
# ======================================================================

def run_all(accounts, keys, params=None, max_workers=None, log=None,
            on_done=None, stop_evt=None, parallel_tasks=False):
    """并发跑全部账号。

    Returns:
        {"results": [...], "secs":, "ok_n":, "fail": [...]}
    """
    log = log or (lambda s: None)
    t0 = time.time()
    if not accounts:
        return {"results": [], "secs": 0.0, "ok_n": 0, "fail": []}
    if max_workers is not None and (type(max_workers) is not int or not 1 <= max_workers <= 12):
        raise ValueError("批量并发数必须为1到12")
    if params is not None and not isinstance(params, dict):
        raise ValueError("批量设置必须为对象，未登录")
    queue, seen = [], {}
    for row in accounts:
        spec = _account_spec(row)
        if spec[0] in seen:
            if seen[spec[0]] != spec:
                raise ValueError("重复账号的渠道、凭据或大号绑定冲突，未登录")
            continue
        seen[spec[0]] = spec
        queue.append(spec)
    if not isinstance(keys, (list, tuple)) or any(not isinstance(key, str) or not key for key in keys):
        raise ValueError("批量任务清单无效，未登录")
    n = max_workers if max_workers is not None else min(len(queue), 12)
    log("  并发 %d 线程 × %d 号 × %d 任务" % (n, len(queue), len(keys)))
    results = []
    with ThreadPoolExecutor(max_workers=n) as ex:
        futs = {}
        for a in queue:
            acc, pwd, ch, srv, binding = a
            futs[ex.submit(run_account, acc, pwd, ch, srv, keys,
                           params, lambda s: None, stop_evt, 3,
                           parallel_tasks, role_binding=binding)] = a
        for f in as_completed(futs):
            try:
                res = f.result()
            except Exception as e:
                a = futs[f]
                res = {"account": a[0], "name": "", "ok": False,
                       "parts": [], "secs": 0.0, "err": type(e).__name__}
            results.append(res)
            if callable(on_done):
                try:
                    on_done(res)
                except Exception:
                    pass
    results.sort(key=lambda x: str(x.get("account")))
    ok_n = sum(1 for x in results if x.get("ok"))
    fail = [x for x in results if not x.get("ok")]
    return {"results": results, "secs": time.time() - t0,
            "ok_n": ok_n, "fail": fail}


# ======================================================================
# 七、账号 & 任务清单
# ======================================================================

def _validate_binding(binding):
    if (not isinstance(binding, dict) or type(binding.get("rid")) is not int or binding["rid"] <= 0
            or any(not isinstance(binding.get(key), str) or not binding[key].strip()
                   for key in ("srv_id", "name"))):
        raise ValueError("保存的大号身份不完整，未登录")


def _account_spec(row):
    from saved_role_account import _known_channel
    if isinstance(row, dict):
        binding = deepcopy(row.get("primary_role"))
        _validate_binding(binding)
        acc, pwd, ch, srv = (row.get("account"), row.get("password"), row.get("channel"),
                             binding["srv_id"])
    elif isinstance(row, (tuple, list)) and len(row) == 4:
        acc, pwd, ch, srv = row
        binding = None
    else:
        raise ValueError("批量账号条目无效，未登录")
    if (any(not isinstance(value, str) or not value.strip() for value in (acc, pwd, ch, srv))
            or acc != acc.strip()):
        raise ValueError("批量账号凭据或区服缺失，未登录")
    canonical = _known_channel(ch)
    if canonical is None:
        raise ValueError("批量账号渠道未知，未登录")
    return acc, pwd, canonical, srv, binding


def load_saved_accounts():
    """Read enabled, explicitly bound saved mains; never import embedded credentials."""
    import account_dialog as AD
    rows = AD.load_accounts()
    if not isinstance(rows, list):
        raise ValueError("保存的账号列表无效")
    result, seen = [], set()
    for row in rows:
        if not isinstance(row, dict) or type(row.get("enabled")) is not bool:
            raise ValueError("保存的账号启用设置无效")
        if not row["enabled"]:
            continue
        acc, _, _, _, _ = _account_spec(row)
        if acc in seen:
            raise ValueError("保存的启用账号重复，未登录")
        seen.add(acc)
        result.append(deepcopy(row))
    if not result:
        raise ValueError("没有启用且已绑定大号的保存账号")
    return result

# Canonical tasks avoid running the same arena twice through a fast alias.
FAST_KEYS = [
    "hangji", "sign", "online", "mail", "friendenergy",
    "tower", "fastcombat", "equipmake", "dispatch", "donate",
    "goldtouch", "endless2", "guildboss", "arena",
    "stonedun", "element", "heavenruins", "labyrinth", "interstellar",
    "date", "recruit", "actdaily",
]


# ======================================================================
# 八、CLI
# ======================================================================

def main():
    import argparse
    ap = argparse.ArgumentParser(description="极速并发日常")
    ap.add_argument("-w", "--workers", type=int, choices=range(1, 13), default=12)
    ap.add_argument("-k", "--keys", default="", help="逗号分隔；空=默认日常清单")
    ap.add_argument("--no-turbo", action="store_true", help=argparse.SUPPRESS)
    ap.add_argument("--preset", default="", help="套用 daily_presets 的 key")
    ap.add_argument("--execute", action="store_true", help="执行保存账号的大号任务；默认仅列计划")
    a = ap.parse_args()
    keys = [x.strip() for x in a.keys.split(",") if x.strip()] or FAST_KEYS
    try:
        import task_config as TC
        import task_runner as TR
        params = deepcopy(TC.load_params())
        if not isinstance(params, dict):
            raise ValueError("批量设置无效")
        if a.preset:
            import daily_presets as DP
            preset = DP.get(a.preset)
            if (not isinstance(preset, dict) or not isinstance(preset.get("params", {}), dict)
                    or not isinstance(preset.get("tasks"), list) or not preset["tasks"]
                    or any(not isinstance(key, str) or not key for key in preset["tasks"])):
                raise ValueError("预设不存在或设置无效")
            keys = preset["tasks"]
            for key, values in preset.get("params", {}).items():
                if not isinstance(values, dict) or not isinstance(params.get(key, {}), dict):
                    raise ValueError("预设任务设置必须为对象")
                params.setdefault(key, {}).update(deepcopy(values))
        accounts = load_saved_accounts()
        tasks = TR.build_tasks()
        from task_registry import canonical_task_keys
        keys = canonical_task_keys(keys)
        if not keys or any(key not in tasks and key not in FX_LABEL for key in keys):
            raise ValueError("任务清单无效，未登录")
    except Exception as error:
        print("批量计划失败：" + (str(error) if isinstance(error, ValueError) else type(error).__name__))
        return 1
    print("  保存大号 %d 个；并发 %d" % (len(accounts), a.workers))
    for account in accounts:
        print("  %s @%s" % (account["primary_role"]["name"], account["primary_role"]["srv_id"]))
    print("  任务：" + "、".join(tasks[key].name if key in tasks else FX_LABEL[key] for key in keys))
    if not a.execute:
        print("  仅列计划，未登录或领取；--execute 才执行")
        return 0

    def _done(x):
        print("  %-12s %5.1fs | %s" % (
            x.get("name") or "未进入角色", x.get("secs") or 0,
            " ".join("%s:%s" % (tasks[k].name if k in tasks else FX_LABEL.get(k, "任务"), v)
                     for k, v in (x.get("parts") or []))[:200]))

    r = run_all(accounts, keys, params=params, max_workers=a.workers, log=print, on_done=_done)
    print()
    print("  => 完成 %d/%d，耗时 %.0f 秒"
          % (r["ok_n"], len(r["results"]), r["secs"]))
    for x in r["fail"]:
        print("    失败 %s" % (x.get("name") or "未进入角色"))
    return 0 if not r["fail"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
